//! Audio decoding and metadata probing.
//!
//! Implements the two traits the rest of the workspace expects:
//! - [`wamp_cue::DurationSource`] — total duration for CUE virtual-track
//!   resolution,
//! - [`wamp_playlist::MediaSource`] — probe a file into a [`Track`].
//!
//! Most containers/codecs are handled by symphonia 0.5 (MP3, AAC/M4A, FLAC,
//! WAV, AIFF, Ogg Vorbis); Monkey's Audio (`.ape`) is decoded by the pure-Rust
//! `ape-decoder` crate. Supported extensions match `SUPPORTED_EXTENSIONS` in
//! `wamp-playlist`.

use crate::error::AudioError;
use ape_decoder::ApeDecoder;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use symphonia::core::audio::{SampleBuffer, SignalSpec};
use symphonia::core::codecs::{Decoder as SymphoniaDecoder, DecoderOptions};
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::{MetadataOptions, MetadataRevision};
use symphonia::core::probe::Hint;
use wamp_cue::{DurationSource, ResolveError};
use wamp_playlist::track::Track;
use wamp_playlist::MediaSource;

fn has_extension(path: &Path, ext: &str) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case(ext))
        .unwrap_or(false)
}

/// Zero-sized handle implementing the metadata traits. All work is done per
/// call; no shared decoder state, so it is `Send + Sync` and cheap to clone.
#[derive(Debug, Clone, Copy, Default)]
pub struct SymphoniaSource;

impl DurationSource for SymphoniaSource {
    fn duration_secs(&self, path: &Path) -> Result<f64, ResolveError> {
        Probe::open(path)
            .map(|p| p.duration_secs())
            .map_err(|_| ResolveError::AudioFileUnreadable(path.to_path_buf()))
    }
}

impl MediaSource for SymphoniaSource {
    fn load_track(&self, url: &Path) -> Track {
        match Probe::open(url) {
            Ok(probe) => probe.to_track(url),
            Err(_) => Track::from_path(url),
        }
    }
}

/// Lightweight metadata/format probe — no samples are read.
pub struct Probe {
    duration: f64,
    sample_rate: u32,
    channels: u16,
    bitrate: u32,
    title: String,
    artist: String,
    album: String,
    genre: String,
}

impl Probe {
    pub fn open(path: &Path) -> Result<Self, AudioError> {
        if has_extension(path, "ape") {
            return Self::open_ape(path);
        }
        let file = File::open(path).map_err(|e| AudioError::Io(path.to_path_buf(), e))?;
        let mss = MediaSourceStream::new(Box::new(file), Default::default());

        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }

        let probed = symphonia::default::get_probe()
            .format(
                &hint,
                mss,
                &FormatOptions::default(),
                &MetadataOptions::default(),
            )
            .map_err(|e| AudioError::Probe(e.to_string()))?;

        let mut format = probed.format;
        let track = format
            .default_track()
            .ok_or_else(|| AudioError::NoAudioTrack(path.to_path_buf()))?
            .clone();
        let params = &track.codec_params;

        let sample_rate = params.sample_rate.unwrap_or(44_100);
        let channels = params.channels.map(|c| c.count() as u16).unwrap_or(2);
        let bitrate = 0u32;

        let metadata = format.metadata();
        let meta = metadata.current();
        let duration = match params.n_frames {
            Some(frames) => frames as f64 / sample_rate as f64,
            None => probe_duration_from_metadata(meta, sample_rate),
        };
        let title = tag(meta, &["TITLE", "TIT2", "©nam"]).unwrap_or_default();
        let artist = tag(meta, &["ARTIST", "TPE1", "©ART"]).unwrap_or_default();
        let album = tag(meta, &["ALBUM", "TALB", "©alb"]).unwrap_or_default();
        let genre = tag(meta, &["GENRE", "TCON", "©gen"]).unwrap_or_default();

        Ok(Self {
            duration,
            sample_rate,
            channels,
            bitrate,
            title,
            artist,
            album,
            genre,
        })
    }

    /// Monkey's Audio: header gives the exact sample count; APEv2 tags carry
    /// title/artist/album/genre, with ID3v2 as a fallback.
    fn open_ape(path: &Path) -> Result<Self, AudioError> {
        let file = File::open(path).map_err(|e| AudioError::Io(path.to_path_buf(), e))?;
        let mut decoder =
            ApeDecoder::new(BufReader::new(file)).map_err(|e| AudioError::Probe(e.to_string()))?;
        let info = decoder.info().clone();
        let sample_rate = info.sample_rate.max(1);
        let duration = info.total_samples as f64 / sample_rate as f64;

        let mut title = String::new();
        let mut artist = String::new();
        let mut album = String::new();
        let mut genre = String::new();
        if let Ok(Some(tag)) = decoder.read_tag() {
            title = tag.get("Title").unwrap_or_default().to_string();
            artist = tag.get("Artist").unwrap_or_default().to_string();
            album = tag.get("Album").unwrap_or_default().to_string();
            genre = tag.get("Genre").unwrap_or_default().to_string();
        }
        if title.is_empty() || artist.is_empty() || album.is_empty() {
            if let Ok(Some(id3)) = decoder.read_id3v2_tag() {
                if title.is_empty() {
                    title = id3.title().unwrap_or_default();
                }
                if artist.is_empty() {
                    artist = id3.artist().unwrap_or_default();
                }
                if album.is_empty() {
                    album = id3.album().unwrap_or_default();
                }
            }
        }

        Ok(Self {
            duration,
            sample_rate,
            channels: info.channels.max(1),
            bitrate: info.average_bitrate_kbps,
            title,
            artist,
            album,
            genre,
        })
    }

    pub fn duration_secs(&self) -> f64 {
        self.duration
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn channels(&self) -> u16 {
        self.channels
    }

    pub fn bitrate(&self) -> u32 {
        self.bitrate
    }

    fn to_track(&self, url: &Path) -> Track {
        let mut track = Track::from_path(url);
        if !self.title.is_empty() {
            track.title = self.title.clone();
        }
        if !self.artist.is_empty() {
            track.artist = self.artist.clone();
        }
        if !self.album.is_empty() {
            track.album = self.album.clone();
        }
        if !self.genre.is_empty() {
            track.genre = self.genre.clone();
        }
        track.duration = self.duration;
        track.bitrate = self.bitrate;
        track.sample_rate = self.sample_rate;
        track.channels = self.channels as u32;
        track
    }
}

fn tag(meta: Option<&MetadataRevision>, keys: &[&str]) -> Option<String> {
    let meta = meta?;
    for t in meta.tags() {
        for key in keys {
            if t.key.eq_ignore_ascii_case(key) {
                let value = t.value.to_string();
                if !value.is_empty() {
                    return Some(value);
                }
            }
        }
    }
    None
}

fn probe_duration_from_metadata(meta: Option<&MetadataRevision>, sample_rate: u32) -> f64 {
    let Some(meta) = meta else { return 0.0 };
    for t in meta.tags() {
        if t.key.eq_ignore_ascii_case("DURATION") || t.key.eq_ignore_ascii_case("LENGTH") {
            let value = t.value.to_string();
            if let Ok(v) = value.parse::<f64>() {
                return v;
            }
            let parts: Vec<&str> = value.split(':').collect();
            if parts.len() == 2 {
                if let (Ok(m), Ok(s)) = (parts[0].parse::<f64>(), parts[1].parse::<f64>()) {
                    return m * 60.0 + s;
                }
            }
        }
    }
    let _ = sample_rate;
    0.0
}

/// Streaming decoder of one audio file into interleaved f32 samples at its
/// native sample rate, used by the gapless engine to pre-decode segments.
pub struct Decoder {
    inner: DecoderInner,
    sample_rate: u32,
    channels: u16,
    n_frames: Option<u64>,
}

enum DecoderInner {
    Symphonia(Box<SymphoniaState>),
    Ape(Box<ApeState>),
}

struct SymphoniaState {
    format: Box<dyn FormatReader>,
    codec: Box<dyn SymphoniaDecoder>,
    track_id: u32,
    spec: SignalSpec,
    sample_buf: Option<SampleBuffer<f32>>,
    pending: Vec<f32>,
    pending_pos: usize,
    eos: bool,
}

struct ApeState {
    decoder: ApeDecoder<BufReader<File>>,
    total_frames: u32,
    blocks_per_frame: u32,
    final_frame_blocks: u32,
    /// Next frame index to decode sequentially.
    next_frame: u32,
    /// Samples to drop at the start of the next decoded frame (after a seek).
    skip_samples: u32,
    channels: usize,
    bytes_per_sample: usize,
    bits: u16,
    big_endian: bool,
    signed_8: bool,
    pending: Vec<f32>,
    pending_pos: usize,
    eos: bool,
}

impl Decoder {
    pub fn open(path: &Path) -> Result<Self, AudioError> {
        if has_extension(path, "ape") {
            let state = ApeState::open(path)?;
            let sample_rate = state.decoder.info().sample_rate;
            let channels = state.channels as u16;
            let n_frames = Some(state.decoder.info().total_samples);
            return Ok(Self {
                inner: DecoderInner::Ape(Box::new(state)),
                sample_rate,
                channels,
                n_frames,
            });
        }
        let state = SymphoniaState::open(path)?;
        let mut sample_rate = 44_100;
        let mut channels = 2u16;
        let mut n_frames = None;
        if let Some(track) = state.format.default_track() {
            sample_rate = track.codec_params.sample_rate.unwrap_or(44_100);
            channels = track
                .codec_params
                .channels
                .map(|c| c.count() as u16)
                .unwrap_or(2);
            n_frames = track.codec_params.n_frames;
        }
        Ok(Self {
            inner: DecoderInner::Symphonia(Box::new(state)),
            sample_rate,
            channels,
            n_frames,
        })
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn channels(&self) -> u16 {
        self.channels
    }

    pub fn n_frames(&self) -> Option<u64> {
        self.n_frames
    }

    /// Seek to a time position (seconds), resetting decoder state.
    pub fn seek(&mut self, seconds: f64) -> Result<(), AudioError> {
        match &mut self.inner {
            DecoderInner::Symphonia(s) => s.seek(seconds, self.sample_rate),
            DecoderInner::Ape(s) => s.seek(seconds, self.sample_rate),
        }
    }

    /// Read up to `frames` interleaved frames into `out`; returns frames
    /// written (fewer at EOF).
    pub fn read(&mut self, out: &mut [f32]) -> Result<usize, AudioError> {
        let channels = self.channels.max(1) as usize;
        match &mut self.inner {
            DecoderInner::Symphonia(s) => s.read(out, channels),
            DecoderInner::Ape(s) => s.read(out, channels),
        }
    }
}

impl SymphoniaState {
    fn open(path: &Path) -> Result<Self, AudioError> {
        let file = File::open(path).map_err(|e| AudioError::Io(path.to_path_buf(), e))?;
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let probed = symphonia::default::get_probe()
            .format(
                &hint,
                mss,
                &FormatOptions::default(),
                &MetadataOptions::default(),
            )
            .map_err(|e| AudioError::Probe(e.to_string()))?;
        let format = probed.format;
        let track = format
            .default_track()
            .ok_or_else(|| AudioError::NoAudioTrack(path.to_path_buf()))?
            .clone();
        let params = &track.codec_params;
        let sample_rate = params.sample_rate.unwrap_or(44_100);
        let spec = SignalSpec::new(sample_rate, params.channels.unwrap_or_default());
        let track_id = track.id;
        let codec = symphonia::default::get_codecs()
            .make(params, &DecoderOptions::default())
            .map_err(|e| AudioError::Decode(e.to_string()))?;

        Ok(Self {
            format,
            codec,
            track_id,
            spec,
            sample_buf: None,
            pending: Vec::new(),
            pending_pos: 0,
            eos: false,
        })
    }

    fn seek(&mut self, seconds: f64, sample_rate: u32) -> Result<(), AudioError> {
        let ts = (seconds.max(0.0) * sample_rate as f64) as u64;
        self.format
            .seek(
                SeekMode::Accurate,
                SeekTo::TimeStamp {
                    ts,
                    track_id: self.track_id,
                },
            )
            .map_err(|e| AudioError::Decode(e.to_string()))?;
        self.codec.reset();
        self.pending.clear();
        self.pending_pos = 0;
        self.eos = false;
        Ok(())
    }

    fn read(&mut self, out: &mut [f32], channels: usize) -> Result<usize, AudioError> {
        let wanted = out.len() / channels;
        let mut written = 0usize;

        while written < wanted {
            if self.pending_pos < self.pending.len() {
                // `pending` holds interleaved samples, so the copy length must
                // be computed in frames, not samples.
                let remaining_frames = (self.pending.len() - self.pending_pos) / channels;
                if remaining_frames == 0 {
                    self.pending.clear();
                    self.pending_pos = 0;
                    continue;
                }
                let need = (wanted - written).min(remaining_frames);
                out[written * channels..(written + need) * channels].copy_from_slice(
                    &self.pending[self.pending_pos..self.pending_pos + need * channels],
                );
                self.pending_pos += need * channels;
                written += need;
                if self.pending_pos >= self.pending.len() {
                    self.pending.clear();
                    self.pending_pos = 0;
                }
                continue;
            }
            if self.eos {
                break;
            }
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(_) => {
                    self.eos = true;
                    break;
                }
            };
            if packet.track_id() != self.track_id {
                continue;
            }
            let decoded = match self.codec.decode(&packet) {
                Ok(d) => d,
                Err(_) => continue,
            };
            if self.sample_buf.is_none() {
                let capacity = decoded.capacity() as u64;
                self.sample_buf = Some(SampleBuffer::new(capacity.max(1), self.spec));
            }
            let buf = self.sample_buf.as_mut().unwrap();
            buf.copy_interleaved_ref(decoded);
            self.pending.clear();
            self.pending.extend_from_slice(buf.samples());
            self.pending_pos = 0;
        }
        Ok(written)
    }
}

impl ApeState {
    fn open(path: &Path) -> Result<Self, AudioError> {
        let file = File::open(path).map_err(|e| AudioError::Io(path.to_path_buf(), e))?;
        let decoder =
            ApeDecoder::new(BufReader::new(file)).map_err(|e| AudioError::Probe(e.to_string()))?;
        let info = decoder.info().clone();
        let bits = info.bits_per_sample;
        let bytes_per_sample = (bits / 8).max(1) as usize;
        Ok(Self {
            total_frames: info.total_frames,
            blocks_per_frame: info.blocks_per_frame.max(1),
            final_frame_blocks: info.final_frame_blocks,
            next_frame: 0,
            skip_samples: 0,
            channels: info.channels.max(1) as usize,
            bytes_per_sample,
            bits,
            big_endian: info.is_big_endian,
            signed_8: info.is_signed_8bit,
            decoder,
            pending: Vec::new(),
            pending_pos: 0,
            eos: false,
        })
    }

    fn seek(&mut self, seconds: f64, sample_rate: u32) -> Result<(), AudioError> {
        let sample = (seconds.max(0.0) * sample_rate as f64) as u64;
        let pos = self
            .decoder
            .seek(sample)
            .map_err(|e| AudioError::Decode(e.to_string()))?;
        self.next_frame = pos.frame_index;
        self.skip_samples = pos.skip_samples;
        self.pending.clear();
        self.pending_pos = 0;
        self.eos = false;
        Ok(())
    }

    fn frame_blocks(&self, frame_idx: u32) -> u32 {
        if frame_idx + 1 == self.total_frames {
            self.final_frame_blocks
        } else {
            self.blocks_per_frame
        }
    }

    fn read(&mut self, out: &mut [f32], channels: usize) -> Result<usize, AudioError> {
        let wanted = out.len() / channels;
        let mut written = 0usize;

        while written < wanted {
            if self.pending_pos < self.pending.len() {
                let remaining_frames = (self.pending.len() - self.pending_pos) / channels;
                if remaining_frames == 0 {
                    self.pending.clear();
                    self.pending_pos = 0;
                    continue;
                }
                let need = (wanted - written).min(remaining_frames);
                out[written * channels..(written + need) * channels].copy_from_slice(
                    &self.pending[self.pending_pos..self.pending_pos + need * channels],
                );
                self.pending_pos += need * channels;
                written += need;
                if self.pending_pos >= self.pending.len() {
                    self.pending.clear();
                    self.pending_pos = 0;
                }
                continue;
            }
            if self.eos || self.next_frame >= self.total_frames {
                self.eos = true;
                break;
            }
            let frame_idx = self.next_frame;
            let pcm = self
                .decoder
                .decode_frame(frame_idx)
                .map_err(|e| AudioError::Decode(e.to_string()))?;
            self.next_frame += 1;
            let blocks = self.frame_blocks(frame_idx);
            let skip = self.skip_samples.min(blocks) as usize;
            self.skip_samples = 0;
            let frame_bytes = self.bytes_per_sample * self.channels;
            let start = skip * frame_bytes;
            let mut decoded = Vec::new();
            if start < pcm.len() {
                decode_ape_pcm(&pcm[start..], self, &mut decoded);
            }
            self.pending = decoded;
            self.pending_pos = 0;
        }
        Ok(written)
    }
}

/// Convert interleaved PCM bytes from the APE decoder into interleaved f32.
fn decode_ape_pcm(pcm: &[u8], state: &ApeState, out: &mut Vec<f32>) {
    let frame_bytes = state.bytes_per_sample * state.channels;
    if frame_bytes == 0 {
        return;
    }
    out.reserve(pcm.len() / frame_bytes * state.channels);
    for frame in pcm.chunks_exact(frame_bytes) {
        for ch in 0..state.channels {
            let off = ch * state.bytes_per_sample;
            let s = &frame[off..off + state.bytes_per_sample];
            let value = match state.bits {
                8 => {
                    if state.signed_8 {
                        s[0] as i8 as f32 / 128.0
                    } else {
                        (s[0] as f32 - 128.0) / 128.0
                    }
                }
                16 => {
                    let b = [s[0], s[1]];
                    let v = if state.big_endian {
                        i16::from_be_bytes(b)
                    } else {
                        i16::from_le_bytes(b)
                    };
                    v as f32 / 32_768.0
                }
                24 => {
                    let raw = if state.big_endian {
                        (s[0] as i32) << 16 | (s[1] as i32) << 8 | s[2] as i32
                    } else {
                        s[0] as i32 | (s[1] as i32) << 8 | (s[2] as i32) << 16
                    };
                    let v = if raw & 0x80_0000 != 0 {
                        raw | !0xFF_FFFF
                    } else {
                        raw
                    };
                    v as f32 / 8_388_608.0
                }
                32 => {
                    let b = [s[0], s[1], s[2], s[3]];
                    let v = if state.big_endian {
                        i32::from_be_bytes(b)
                    } else {
                        i32::from_le_bytes(b)
                    };
                    v as f32 / 2_147_483_648.0
                }
                _ => 0.0,
            };
            out.push(value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_sine_wav(path: &Path, frames: usize, sample_rate: u32) {
        let mut data = Vec::with_capacity(frames * 2);
        for n in 0..frames {
            let v = (1000.0f64 * std::f64::consts::PI * 2.0 * n as f64 / sample_rate as f64).sin()
                * 12000.0;
            data.extend_from_slice(&(v as i16).to_le_bytes());
        }
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&sample_rate.to_le_bytes());
        wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
        wav.extend_from_slice(&data);
        File::create(path).unwrap().write_all(&wav).unwrap();
    }

    fn testdata(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("testdata")
            .join(name)
    }

    #[test]
    fn probes_duration_of_generated_wav() {
        let dir = std::env::temp_dir().join("wamp-audio-probe");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tone.wav");
        write_sine_wav(&path, 44100, 44100);
        let probe = Probe::open(&path).unwrap();
        assert!((probe.duration_secs() - 1.0).abs() < 0.01);
        assert_eq!(probe.sample_rate(), 44100);
        assert_eq!(probe.channels(), 1);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn decodes_and_seeks_wav() {
        let dir = std::env::temp_dir().join("wamp-audio-decode");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tone.wav");
        write_sine_wav(&path, 44100, 44100);
        let mut dec = Decoder::open(&path).unwrap();
        let mut buf = vec![0.0f32; 512];
        let frames = dec.read(&mut buf).unwrap();
        assert!(frames > 0);
        assert!(buf.iter().any(|&s| s.abs() > 0.1));
        dec.seek(0.5).unwrap();
        let mut buf2 = vec![0.0f32; 512];
        assert!(dec.read(&mut buf2).unwrap() > 0);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn reads_across_packet_boundaries_with_small_buffers() {
        // Regression: a request larger than the remaining frames of a decoded
        // packet must not index past `pending`. This used to panic in the
        // audio callback for real MP3 files.
        let dir = std::env::temp_dir().join("wamp-audio-chunked");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tone.wav");
        let total_frames = 10_000usize;
        write_sine_wav(&path, total_frames, 44_100);
        let mut dec = Decoder::open(&path).unwrap();
        let channels = dec.channels() as usize;
        let mut got_total = 0usize;
        for &chunk_frames in [333usize, 37, 1024, 1, 509].iter().cycle().take(80) {
            let mut buf = vec![0.0f32; chunk_frames * channels];
            let got = dec.read(&mut buf).unwrap();
            assert!(got <= chunk_frames);
            got_total += got;
            if got == 0 {
                break;
            }
        }
        // Drain the remainder so every pending packet is fully consumed.
        loop {
            let mut buf = vec![0.0f32; 257 * channels];
            let got = dec.read(&mut buf).unwrap();
            if got == 0 {
                break;
            }
            got_total += got;
        }
        assert_eq!(got_total, total_frames);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn duration_source_trait_impl_works() {
        let dir = std::env::temp_dir().join("wamp-audio-trait");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tone.wav");
        write_sine_wav(&path, 22050, 44100);
        let src = SymphoniaSource;
        let d = <SymphoniaSource as DurationSource>::duration_secs(&src, &path).unwrap();
        assert!((d - 0.5).abs() < 0.01);
        let track = <SymphoniaSource as MediaSource>::load_track(&src, &path);
        assert_eq!(track.title, "tone");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn decodes_ape_identically_to_reference_wav() {
        let ape = testdata("short_16s_c2000.ape");
        let wav = testdata("short_16s_c2000.wav");

        let probe = Probe::open(&ape).unwrap();
        assert_eq!(probe.sample_rate(), 44_100);
        assert_eq!(probe.channels(), 2);
        assert!((probe.duration_secs() - 256.0 / 44_100.0).abs() < 1e-6);

        let mut ape_dec = Decoder::open(&ape).unwrap();
        let mut wav_dec = Decoder::open(&wav).unwrap();
        assert_eq!(ape_dec.sample_rate(), wav_dec.sample_rate());
        assert_eq!(ape_dec.channels(), wav_dec.channels());
        assert_eq!(ape_dec.n_frames(), Some(256));

        let mut ape_pcm = vec![0.0f32; 256 * 2];
        let mut wav_pcm = vec![0.0f32; 256 * 2];
        let n1 = ape_dec.read(&mut ape_pcm).unwrap();
        let n2 = wav_dec.read(&mut wav_pcm).unwrap();
        assert_eq!(n1, 256);
        assert_eq!(n2, 256);
        assert_eq!(
            ape_pcm, wav_pcm,
            "APE decoded PCM differs from reference WAV"
        );
    }

    #[test]
    fn ape_seek_matches_sequential_decode() {
        let ape = testdata("short_16s_c2000.ape");
        let mut full = Decoder::open(&ape).unwrap();
        let mut all = vec![0.0f32; 256 * 2];
        assert_eq!(full.read(&mut all).unwrap(), 256);

        // Seek to frame 100 and compare the tail.
        let mut dec = Decoder::open(&ape).unwrap();
        dec.seek(100.0 / 44_100.0).unwrap();
        let mut tail = vec![0.0f32; 200 * 2];
        let got = dec.read(&mut tail).unwrap();
        assert_eq!(got, 256 - 100);
        assert_eq!(&tail[..got * 2], &all[100 * 2..]);
    }

    #[test]
    fn decodes_24_bit_ape_stream() {
        let ape = testdata("sine_24s_c2000.ape");
        let probe = Probe::open(&ape).unwrap();
        assert_eq!(probe.sample_rate(), 44_100);
        assert_eq!(probe.channels(), 2);
        let mut dec = Decoder::open(&ape).unwrap();
        let total = dec.n_frames().unwrap() as usize;
        let mut all = vec![0.0f32; total * 2];
        let got = dec.read(&mut all).unwrap();
        assert_eq!(got, total);
        assert!(
            all.iter().any(|&s| s.abs() > 0.01),
            "24-bit output is silent"
        );
    }

    #[test]
    fn converts_24_and_32_bit_ape_pcm() {
        let make_state = |bits: u16| {
            let file = File::open(testdata("short_16s_c2000.ape")).unwrap();
            let decoder = ApeDecoder::new(BufReader::new(file)).unwrap();
            ApeState {
                decoder,
                total_frames: 0,
                blocks_per_frame: 1,
                final_frame_blocks: 0,
                next_frame: 0,
                skip_samples: 0,
                channels: 1,
                bytes_per_sample: (bits / 8) as usize,
                bits,
                big_endian: false,
                signed_8: false,
                pending: Vec::new(),
                pending_pos: 0,
                eos: true,
            }
        };
        let mut out = Vec::new();
        // 24-bit: -1 and max positive.
        decode_ape_pcm(
            &[0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x7F],
            &make_state(24),
            &mut out,
        );
        assert!((out[0] + 1.0 / 8_388_608.0).abs() < 1e-9);
        assert!((out[1] - (8_388_607.0 / 8_388_608.0)).abs() < 1e-7);

        // 32-bit: -1 and 0.
        out.clear();
        decode_ape_pcm(
            &[0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0],
            &make_state(32),
            &mut out,
        );
        assert!((out[0] + 1.0 / 2_147_483_648.0).abs() < 1e-12);
        assert_eq!(out[1], 0.0);
    }
}
