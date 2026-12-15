//! wamp-audio — decoding, DSP and gapless playback engine, ported from
//! wamp (Swift) `Wamp/Audio/AudioEngine.swift`.
//!
//! Module map:
//! - [`source`]   — symphonia decode + metadata; implements `DurationSource`
//!   (wamp-cue) and `MediaSource` (wamp-playlist)
//! - [`dsp`]      — 10-band EQ, stereo gain, FFT spectrum analyzer
//! - [`pipeline`] — device-independent gapless segment scheduler
//! - [`engine`]   — cpal output + `PlaybackBackend`
//! - [`resample`] — linear rate conversion when file rate ≠ device rate

pub mod dsp;
pub mod engine;
pub mod error;
pub mod pipeline;
pub mod resample;
pub mod source;

pub use dsp::{Equalizer, SpectrumAnalyzer, StereoGain, EQ_FREQUENCIES};
pub use engine::{AudioEngine, DEFAULT_SPECTRUM_BARS};
pub use error::AudioError;
pub use pipeline::{GaplessPipeline, Segment, TrackFinished, PREFETCH_FRAMES};
pub use source::{Decoder, Probe, SymphoniaSource};
