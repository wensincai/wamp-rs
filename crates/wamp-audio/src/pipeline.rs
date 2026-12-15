//! Device-independent gapless segment pipeline.
//!
//! Rust counterpart of `AVAudioPlayerNode.scheduleSegment` + `pendingChain`
//! in `AudioEngine.swift`. It owns a queue of bounded segments (time slices
//! of one file), and produces interleaved f32 frames at the engine's output
//! sample rate. No audio-device dependency means CUE album boundaries can be
//! validated offline (see the tests in `engine.rs` / `offline` module).
//!
//! Gapless guarantee: at a segment boundary the next segment's first frame
//! lands in the very next output slot — no zero-fill, no engine restart.

use crate::error::AudioError;
use crate::resample::LinearResampler;
use crate::source::Decoder;
use std::collections::VecDeque;
use std::path::PathBuf;

/// Frames buffered ahead before the follow-up decoder is prepared
/// (~0.5 s at 44.1 kHz, per MIGRATION.md §3.3).
pub const PREFETCH_FRAMES: usize = 22_050;
const DECODE_CHUNK_FRAMES: usize = 4096;

/// A bounded playback slice of one audio file.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub path: PathBuf,
    pub start: f64,
    pub end: Option<f64>,
}

impl Segment {
    pub fn new(path: impl Into<PathBuf>, start: f64, end: Option<f64>) -> Self {
        Self {
            path: path.into(),
            start,
            end,
        }
    }

    pub fn whole(path: impl Into<PathBuf>) -> Self {
        Self::new(path, 0.0, None)
    }

    /// Output frames this segment should produce at `output_rate`.
    fn output_frames(&self, decoder: &Decoder, output_rate: u32) -> u64 {
        let src_rate = decoder.sample_rate() as f64;
        let end_frame = match self.end {
            Some(end) => (end * src_rate) as u64,
            None => decoder.n_frames().unwrap_or(u64::MAX),
        };
        let start_frame = (self.start * src_rate) as u64;
        end_frame
            .saturating_sub(start_frame)
            .min(u64::MAX / output_rate as u64)
            .saturating_mul(output_rate as u64)
            / src_rate.max(1.0) as u64
    }
}

/// Emitted when a segment finishes. `gapless_chained` is true when a
/// prepared follow-up was already queued and audio continues seamlessly; the
/// playlist should only promote its index.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackFinished {
    pub gapless_chained: bool,
    pub queue_index: usize,
}

/// A decoder opened and seeked to a segment's start, ready to be promoted.
struct Prepared {
    decoder: Decoder,
    src_channels: usize,
    frames_left: u64,
}

/// The segment currently producing samples.
struct Active {
    prepared: Prepared,
    resampler: LinearResampler,
    /// Already-resampled output frames, interleaved at `src_channels`.
    ready: Vec<f32>,
    eos: bool,
}

impl Active {
    fn src_channels(&self) -> usize {
        self.prepared.src_channels
    }
    fn ready_frames(&self) -> usize {
        self.ready.len() / self.prepared.src_channels.max(1)
    }
}

/// Produces a continuous frame stream from a queue of segments.
pub struct GaplessPipeline {
    output_rate: u32,
    channels: usize,
    queue: VecDeque<Segment>,
    active: Option<Active>,
    prepared_next: Option<Prepared>,
    events: VecDeque<TrackFinished>,
    queue_index: usize,
    first_segment: bool,
    playing: bool,
}

impl GaplessPipeline {
    pub fn new(output_rate: u32, channels: usize) -> Self {
        Self {
            output_rate,
            channels: channels.max(1),
            queue: VecDeque::new(),
            active: None,
            prepared_next: None,
            events: VecDeque::new(),
            queue_index: 0,
            first_segment: true,
            playing: false,
        }
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    pub fn channels(&self) -> usize {
        self.channels
    }

    pub fn output_rate(&self) -> u32 {
        self.output_rate
    }

    pub fn queue_len(&self) -> usize {
        self.queue.len() + usize::from(self.active.is_some())
    }

    /// Replace the queue and start from the first segment.
    pub fn start(&mut self, segments: Vec<Segment>) -> Result<(), AudioError> {
        self.stop();
        self.queue.extend(segments);
        self.playing = true;
        self.first_segment = true;
        if self.prepare_front()? {
            self.promote(false)?;
        } else {
            self.playing = false;
        }
        Ok(())
    }

    /// Append a follow-up segment (the `chain_next_segment` path).
    pub fn chain_next(&mut self, segment: Segment) -> bool {
        if !self.playing || self.active.is_none() {
            return false;
        }
        self.queue.push_back(segment);
        true
    }

    pub fn stop(&mut self) {
        self.playing = false;
        self.queue.clear();
        self.active = None;
        self.prepared_next = None;
        self.events.clear();
        self.queue_index = 0;
        self.first_segment = true;
    }

    pub fn take_events(&mut self) -> Vec<TrackFinished> {
        self.events.drain(..).collect()
    }

    /// Fill up to `out.len()/channels` frames. Returns frames written
    /// (fewer means all segments are exhausted). The caller should zero any
    /// tail we don't fill.
    pub fn render(&mut self, out: &mut [f32]) -> Result<usize, AudioError> {
        if !self.playing {
            return Ok(0);
        }
        let wanted = out.len() / self.channels;
        let mut written = 0usize;

        while written < wanted {
            if self.active.is_none() && !self.promote(true)? {
                break;
            }
            // Prepare the follow-up early so the boundary costs no IO.
            if self.active.as_ref().unwrap().prepared.frames_left as usize <= PREFETCH_FRAMES {
                self.prepare_front()?;
            }

            let need = wanted - written;
            self.ensure_ready(need)?;

            let (take, src_ch, frames_left) = {
                let a = self.active.as_ref().unwrap();
                (
                    need.min(a.ready_frames())
                        .min(a.prepared.frames_left as usize),
                    a.src_channels(),
                    a.prepared.frames_left,
                )
            };
            if take == 0 {
                self.active = None;
                continue;
            }

            let frames: Vec<f32> = {
                let a = self.active.as_mut().unwrap();
                a.ready.drain(..take * src_ch).collect()
            };
            remap_channels(
                &frames,
                src_ch,
                self.channels,
                &mut out[written * self.channels..(written + take) * self.channels],
            );
            written += take;
            self.active.as_mut().unwrap().prepared.frames_left = frames_left - take as u64;
            if self.active.as_ref().unwrap().prepared.frames_left == 0 {
                self.active = None;
            }
        }
        Ok(written)
    }

    /// Decode and resample until `ready` holds at least `need` frames.
    fn ensure_ready(&mut self, need: usize) -> Result<(), AudioError> {
        while self.active.as_ref().unwrap().ready_frames() < need
            && !self.active.as_ref().unwrap().eos
        {
            let missing = need - self.active.as_ref().unwrap().ready_frames();
            let src_ch = self.active.as_ref().unwrap().src_channels();
            let factor = (self.active.as_ref().unwrap().prepared.decoder.sample_rate() as f64
                / self.output_rate as f64)
                .ceil()
                .max(1.0) as usize;
            // Read in bounded chunks to avoid huge allocations.
            let src_frames = (missing * factor).clamp(1, DECODE_CHUNK_FRAMES);
            let mut chunk = vec![0.0f32; src_frames * src_ch];
            let got = self
                .active
                .as_mut()
                .unwrap()
                .prepared
                .decoder
                .read(&mut chunk)?;
            if got == 0 {
                self.active.as_mut().unwrap().eos = true;
                break;
            }
            chunk.truncate(got * src_ch);
            let a = self.active.as_mut().unwrap();
            for frame in chunk.chunks_exact(src_ch) {
                a.resampler.push_frame(frame, &mut a.ready);
            }
        }
        Ok(())
    }

    /// Open/seek the front of the queue into `prepared_next`.
    fn prepare_front(&mut self) -> Result<bool, AudioError> {
        if self.prepared_next.is_some() || self.queue.is_empty() {
            return Ok(self.prepared_next.is_some() || !self.queue.is_empty());
        }
        let spec = self.queue.front().cloned().unwrap();
        let prepared = open_prepared(spec, self.output_rate)?;
        self.prepared_next = Some(prepared);
        Ok(true)
    }

    /// Promote `prepared_next` into the active slot.
    fn promote(&mut self, emit_event: bool) -> Result<bool, AudioError> {
        if emit_event && !self.first_segment {
            let chained = self.prepared_next.is_some() || !self.queue.is_empty();
            self.events.push_back(TrackFinished {
                gapless_chained: chained,
                queue_index: self.queue_index,
            });
        }
        self.first_segment = false;

        let prepared = if let Some(p) = self.prepared_next.take() {
            self.queue.pop_front();
            p
        } else if self.prepare_front()? {
            self.queue.pop_front();
            self.prepared_next.take().unwrap()
        } else {
            self.active = None;
            self.playing = false;
            return Ok(false);
        };

        self.queue_index += 1;
        let resampler = LinearResampler::new(
            prepared.decoder.sample_rate(),
            self.output_rate,
            prepared.src_channels,
        );
        self.active = Some(Active {
            prepared,
            resampler,
            ready: Vec::new(),
            eos: false,
        });
        Ok(true)
    }
}

fn open_prepared(spec: Segment, output_rate: u32) -> Result<Prepared, AudioError> {
    let mut decoder = Decoder::open(&spec.path)?;
    if spec.start > 0.0 {
        decoder.seek(spec.start)?;
    }
    let src_channels = decoder.channels() as usize;
    let frames_left = spec.output_frames(&decoder, output_rate);
    Ok(Prepared {
        decoder,
        src_channels,
        frames_left,
    })
}

/// Remap interleaved channels: 1→N duplicates mono, N→1 mixes down,
/// otherwise truncate/pad with silence.
fn remap_channels(src: &[f32], src_ch: usize, dst_ch: usize, out: &mut [f32]) {
    let frames = src.len() / src_ch.max(1);
    for (i, slot) in out.iter_mut().take(frames * dst_ch).enumerate() {
        let frame = i / dst_ch;
        let ch = i % dst_ch;
        let value = if src_ch == 1 {
            src[frame]
        } else if dst_ch == 1 {
            let mut sum = 0.0;
            for c in 0..src_ch {
                sum += src[frame * src_ch + c];
            }
            sum / src_ch as f32
        } else if ch < src_ch {
            src[frame * src_ch + ch]
        } else {
            0.0
        };
        *slot = value;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segment_helpers() {
        let s = Segment::whole("/tmp/a.flac");
        assert_eq!(s.start, 0.0);
        assert_eq!(s.end, None);
        let s2 = Segment::new("/tmp/a.flac", 10.0, Some(20.0));
        assert_eq!(s2.end, Some(20.0));
    }

    #[test]
    fn remap_mono_to_stereo_duplicates() {
        let src = [1.0, 2.0];
        let mut out = [0.0; 4];
        remap_channels(&src, 1, 2, &mut out);
        assert_eq!(out, [1.0, 1.0, 2.0, 2.0]);
    }

    #[test]
    fn remap_stereo_to_mono_mixes() {
        let src = [1.0, 3.0];
        let mut out = [0.0; 1];
        remap_channels(&src, 2, 1, &mut out);
        assert_eq!(out, [2.0]);
    }
}
