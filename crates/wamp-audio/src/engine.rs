//! cpal-based audio output engine implementing the playlist's
//! [`PlaybackBackend`] trait.
//!
//! Bridge from the Swift `AVAudioEngine`: the playlist drives this engine
//! through `load_and_play` / `chain_next_segment` / transport calls; a cpal
//! output callback pulls frames from [`GaplessPipeline`], runs them through
//! the EQ + gain DSP chain and hands them to the device.
//!
//! All mutable playback state lives behind one `Mutex` shared with the
//! callback. The critical section only does bounded buffer filling + DSP,
//! keeping the callback predictable.

use crate::dsp::{EqState, Equalizer, SpectrumAnalyzer, StereoGain};
use crate::error::AudioError;
use crate::pipeline::{GaplessPipeline, Segment, TrackFinished};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, Sample, SampleFormat, Stream, StreamConfig};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use wamp_playlist::manager::{PlayState, PlaybackBackend, RepeatMode};

/// Default spectrum bars (the skin's 19-bar analyzer).
pub const DEFAULT_SPECTRUM_BARS: usize = 19;
const FFT_SIZE: usize = 1024;
/// Samples kept in the oscilloscope ring buffer exposed to the UI.
pub const WAVEFORM_SAMPLES: usize = 1024;

/// State shared between the control thread and the cpal callback.
struct Shared {
    pipeline: GaplessPipeline,
    eq: Equalizer,
    eq_state: Option<EqState>,
    gain: StereoGain,
    spectrum: Option<SpectrumAnalyzer>,
    spectrum_data: Vec<f32>,
    /// Most recent decoded PCM (mono tap), oldest → newest after rotation.
    waveform: Vec<f32>,
    waveform_pos: usize,
    /// FFT accumulation across audio callbacks (a callback is often shorter
    /// than FFT_SIZE, so a single block is not enough to analyze).
    fft_ring: Vec<f32>,
    fft_pos: usize,
    repeat_mode: RepeatMode,
    play_state: PlayState,
    current_time: f64,
    frames_played: u64,
    segment_start: f64,
    segment_length: f64,
    /// Path of the loaded file, used for seek / repeat-one restarts.
    saved_path: PathBuf,
    finished: Vec<TrackFinished>,
}

impl Shared {
    fn new(sample_rate: u32, channels: usize) -> Self {
        let eq = Equalizer::new(sample_rate as f64);
        let eq_state = eq.make_state(channels);
        Self {
            pipeline: GaplessPipeline::new(sample_rate, channels),
            eq,
            eq_state: Some(eq_state),
            gain: StereoGain::default(),
            spectrum: Some(SpectrumAnalyzer::new(
                FFT_SIZE,
                DEFAULT_SPECTRUM_BARS,
                sample_rate as f64,
            )),
            spectrum_data: vec![0.0; DEFAULT_SPECTRUM_BARS],
            waveform: vec![0.0; WAVEFORM_SAMPLES],
            waveform_pos: 0,
            fft_ring: vec![0.0; FFT_SIZE],
            fft_pos: 0,
            repeat_mode: RepeatMode::Off,
            play_state: PlayState::Stopped,
            current_time: 0.0,
            frames_played: 0,
            segment_start: 0.0,
            segment_length: 0.0,
            saved_path: PathBuf::new(),
            finished: Vec::new(),
        }
    }

    fn render_into(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        if self.play_state != PlayState::Playing {
            return;
        }
        let channels = self.pipeline.channels();
        let frames = match self.pipeline.render(out) {
            Ok(n) => n,
            Err(e) => {
                log::warn!("pipeline render failed: {}", e);
                return;
            }
        };
        if frames == 0 {
            self.handle_all_drained();
            return;
        }

        let used = &mut out[..frames * channels];
        if let Some(state) = self.eq_state.as_mut() {
            state.process(used);
        }
        self.gain.process(used, channels);

        self.frames_played += frames as u64;
        self.current_time =
            self.segment_start + self.frames_played as f64 / self.pipeline.output_rate() as f64;

        if let Some(analyzer) = self.spectrum.as_mut() {
            let available = (frames * channels).min(FFT_SIZE * channels);
            let mono: Vec<f32> = (0..available / channels)
                .map(|i| used[i * channels])
                .collect();
            // Feed the oscilloscope tap even when the block is too short for
            // an FFT: a small visualization area only needs a few hundred
            // recent samples, and the audio callback often renders <1024.
            push_waveform(&mut self.waveform, &mut self.waveform_pos, &mono);
            // Accumulate across callbacks: cpal commonly delivers 480
            // frames at a time, so requiring one full 1024-frame block
            // would leave the analyzer permanently silent.
            for &sample in &mono {
                self.fft_ring[self.fft_pos] = sample;
                self.fft_pos += 1;
                if self.fft_pos == self.fft_ring.len() {
                    self.spectrum_data = analyzer.analyze(&self.fft_ring);
                    self.fft_pos = 0;
                }
            }
        }

        for event in self.pipeline.take_events() {
            self.finished.push(event);
        }
    }

    fn handle_all_drained(&mut self) {
        if self.play_state != PlayState::Playing {
            return;
        }
        if self.repeat_mode == RepeatMode::Track && self.saved_path.exists() {
            let end = if self.segment_length > 0.0 {
                Some(self.segment_start + self.segment_length)
            } else {
                None
            };
            let segments = vec![Segment::new(&self.saved_path, self.segment_start, end)];
            if self.pipeline.start(segments).is_ok() {
                self.frames_played = 0;
                self.current_time = self.segment_start;
                return;
            }
        }
        self.finished.push(TrackFinished {
            gapless_chained: false,
            queue_index: 0,
        });
        self.play_state = PlayState::Stopped;
    }
}

/// Public handle to the audio engine.
pub struct AudioEngine {
    shared: Arc<Mutex<Shared>>,
    stream: Option<Stream>,
    sample_rate: u32,
    channels: usize,
}

impl AudioEngine {
    /// Connect to the default output device. Returns `NoOutputDevice` when
    /// the system has none (e.g. headless CI).
    pub fn connect() -> Result<Self, AudioError> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or(AudioError::NoOutputDevice)?;
        Self::from_device(&device)
    }

    pub fn from_device(device: &Device) -> Result<Self, AudioError> {
        let config = device
            .default_output_config()
            .map_err(|e| AudioError::Stream(e.to_string()))?;
        let sample_rate = config.sample_rate().0;
        let channels = config.channels() as usize;
        let format = config.sample_format();
        let config: StreamConfig = config.into();

        let shared = Arc::new(Mutex::new(Shared::new(sample_rate, channels)));
        let stream = build_stream(device, &config, format, Arc::clone(&shared))?;

        Ok(Self {
            shared,
            stream: Some(stream),
            sample_rate,
            channels,
        })
    }

    /// Construct a device-less engine for headless rendering tests. The
    /// transport methods still drive the pipeline; `render_block` pulls
    /// processed samples directly.
    pub fn headless(sample_rate: u32, channels: usize) -> Self {
        Self {
            shared: Arc::new(Mutex::new(Shared::new(sample_rate, channels))),
            stream: None,
            sample_rate,
            channels,
        }
    }

    /// Render one block of processed interleaved f32 samples (headless).
    pub fn render_block(&self, frames: usize) -> Vec<f32> {
        let mut buf = vec![0.0f32; frames * self.channels];
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .render_into(&mut buf);
        buf
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    fn start_stream(&self) -> Result<(), AudioError> {
        if let Some(stream) = &self.stream {
            stream
                .play()
                .map_err(|e| AudioError::Stream(e.to_string()))?;
        }
        Ok(())
    }

    pub fn take_finished(&self) -> Vec<TrackFinished> {
        let mut s = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = std::mem::take(&mut s.finished);
        out.extend(s.pipeline.take_events());
        out
    }

    pub fn spectrum_data(&self) -> Vec<f32> {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .spectrum_data
            .clone()
    }

    /// Most recent decoded mono samples, ordered oldest → newest.
    ///
    /// The UI treats this as an oscilloscope snapshot: it draws the trace
    /// across the small visualization area (or a fullscreen window) while
    /// playback continues to append new samples to the ring buffer.
    pub fn waveform_data(&self) -> Vec<f32> {
        let s = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        let n = s.waveform.len();
        let mut out = Vec::with_capacity(n);
        out.extend_from_slice(&s.waveform[s.waveform_pos..]);
        out.extend_from_slice(&s.waveform[..s.waveform_pos]);
        out
    }

    pub fn set_spectrum_bars(&self, bars: usize) {
        let bars = bars.clamp(1, FFT_SIZE / 2);
        let mut s = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        s.spectrum = Some(SpectrumAnalyzer::new(
            FFT_SIZE,
            bars,
            s.pipeline.output_rate() as f64,
        ));
        s.spectrum_data = vec![0.0; bars];
        s.fft_pos = 0;
    }

    fn refresh_eq_state(&self) {
        let mut s = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        s.eq_state = Some(s.eq.make_state(s.pipeline.channels()));
    }

    pub fn set_eq_band(&self, band: usize, gain: f32) {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .eq
            .set_band(band, gain);
        self.refresh_eq_state();
    }

    pub fn set_all_eq_bands(&self, gains: &[f32]) {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .eq
            .set_all_bands(gains);
        self.refresh_eq_state();
    }

    pub fn set_preamp(&self, gain: f32) {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .eq
            .set_preamp(gain);
        self.refresh_eq_state();
    }

    pub fn set_eq_enabled(&self, enabled: bool) {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .eq
            .enabled = enabled;
        self.refresh_eq_state();
    }

    pub fn set_volume(&self, volume: f32) {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .gain
            .volume = volume;
    }

    pub fn set_balance(&self, balance: f32) {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .gain
            .balance = balance.clamp(-1.0, 1.0);
    }

    pub fn set_muted(&self, muted: bool) {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .gain
            .muted = muted;
    }

    pub fn set_repeat_mode(&self, mode: RepeatMode) {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .repeat_mode = mode;
    }
}

impl PlaybackBackend for AudioEngine {
    fn play_state(&self) -> PlayState {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .play_state
    }

    fn is_playing(&self) -> bool {
        self.play_state() == PlayState::Playing
    }

    fn repeat_mode(&self) -> RepeatMode {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .repeat_mode
    }

    fn set_repeat_mode(&mut self, mode: RepeatMode) {
        AudioEngine::set_repeat_mode(self, mode);
    }

    fn current_time(&self) -> f64 {
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .current_time
    }

    fn stop(&mut self) {
        if let Some(stream) = &self.stream {
            let _ = stream.pause();
        }
        let mut s = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        s.pipeline.stop();
        s.play_state = PlayState::Stopped;
        s.current_time = 0.0;
        s.frames_played = 0;
    }

    fn pause(&mut self) {
        if self.play_state() != PlayState::Playing {
            return;
        }
        if let Some(stream) = &self.stream {
            let _ = stream.pause();
        }
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .play_state = PlayState::Paused;
    }

    fn resume(&mut self) {
        if self.play_state() != PlayState::Paused {
            return;
        }
        self.shared
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .play_state = PlayState::Playing;
        let _ = self.start_stream();
    }

    fn seek(&mut self, position: f64) {
        let mut s = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        if s.pipeline.is_playing() && s.saved_path.exists() {
            let start = position.max(0.0);
            let end = if s.segment_length > 0.0 {
                Some(s.segment_start + s.segment_length)
            } else {
                None
            };
            let saved = s.saved_path.clone();
            if s.pipeline
                .start(vec![Segment::new(saved, start, end)])
                .is_ok()
            {
                s.segment_start = start;
                s.frames_played = 0;
                s.current_time = start;
            }
        } else {
            s.current_time = position.max(0.0);
        }
    }

    fn load_and_play(&mut self, url: &Path, start: Option<f64>, end: Option<f64>) {
        let start = start.unwrap_or(0.0);
        let length = end.map(|e| (e - start).max(0.0)).unwrap_or(0.0);
        {
            let mut s = self.shared.lock().unwrap_or_else(|e| e.into_inner());
            let _ = s.pipeline.start(vec![Segment::new(url, start, end)]);
            s.saved_path = url.to_path_buf();
            s.segment_start = start;
            s.segment_length = length;
            s.frames_played = 0;
            s.current_time = start;
            s.play_state = PlayState::Playing;
            s.finished.clear();
        }
        let _ = self.start_stream();
    }

    fn chain_next_segment(&mut self, url: &Path, start: f64, end: Option<f64>) -> bool {
        let mut s = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        if !s.pipeline.is_playing() {
            return false;
        }
        s.pipeline.chain_next(Segment::new(url, start, end))
    }

    fn set_volume(&mut self, volume: f32) {
        AudioEngine::set_volume(self, volume);
    }

    fn set_balance(&mut self, balance: f32) {
        AudioEngine::set_balance(self, balance);
    }

    fn set_muted(&mut self, muted: bool) {
        AudioEngine::set_muted(self, muted);
    }

    fn set_eq_enabled(&mut self, enabled: bool) {
        AudioEngine::set_eq_enabled(self, enabled);
    }

    fn set_eq_band(&mut self, band: usize, gain: f32) {
        AudioEngine::set_eq_band(self, band, gain);
    }

    fn set_preamp(&mut self, gain: f32) {
        AudioEngine::set_preamp(self, gain);
    }
}

/// Append mono samples to a fixed-size oscilloscope ring buffer.
fn push_waveform(ring: &mut [f32], pos: &mut usize, samples: &[f32]) {
    if ring.is_empty() {
        return;
    }
    for &sample in samples {
        ring[*pos] = sample;
        *pos = (*pos + 1) % ring.len();
    }
}

fn build_stream(
    device: &Device,
    config: &StreamConfig,
    format: SampleFormat,
    shared: Arc<Mutex<Shared>>,
) -> Result<Stream, AudioError> {
    let error_cb = |e| log::error!("cpal stream error: {}", e);
    match format {
        SampleFormat::F32 => device
            .build_output_stream(config, make_callback::<f32>(shared), error_cb, None)
            .map_err(|e| AudioError::Stream(e.to_string())),
        SampleFormat::I16 => device
            .build_output_stream(config, make_callback::<i16>(shared), error_cb, None)
            .map_err(|e| AudioError::Stream(e.to_string())),
        SampleFormat::U16 => device
            .build_output_stream(config, make_callback::<u16>(shared), error_cb, None)
            .map_err(|e| AudioError::Stream(e.to_string())),
        other => Err(AudioError::Stream(format!(
            "unsupported sample format: {:?}",
            other
        ))),
    }
}

fn make_callback<S>(
    shared: Arc<Mutex<Shared>>,
) -> impl FnMut(&mut [S], &cpal::OutputCallbackInfo) + Send + 'static
where
    S: Sample + cpal::FromSample<f32>,
{
    let mut f32_buf: Vec<f32> = Vec::new();
    move |data: &mut [S], _info: &cpal::OutputCallbackInfo| {
        f32_buf.resize(data.len(), 0.0);
        if let Ok(mut guard) = shared.lock() {
            guard.render_into(&mut f32_buf);
        }
        for (dst, src) in data.iter_mut().zip(f32_buf.iter()) {
            *dst = S::from_sample(*src);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waveform_ring_wraps_and_keeps_most_recent_samples() {
        let mut ring = vec![0.0f32; 8];
        let mut pos = 0;
        push_waveform(&mut ring, &mut pos, &[1.0, 2.0, 3.0]);
        push_waveform(&mut ring, &mut pos, &[4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0]);
        assert_eq!(pos, 2);
        // Oldest → newest after rotation: the last 8 samples pushed.
        let mut ordered = Vec::new();
        ordered.extend_from_slice(&ring[pos..]);
        ordered.extend_from_slice(&ring[..pos]);
        assert_eq!(ordered, vec![3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0]);
    }

    #[test]
    fn waveform_rotation_matches_headless_engine_snapshot() {
        let engine = AudioEngine::headless(44_100, 2);
        // The buffer is zero-filled until the callback renders real audio.
        assert_eq!(engine.waveform_data().len(), WAVEFORM_SAMPLES);
        assert!(engine.waveform_data().iter().all(|&v| v == 0.0));
    }
}
