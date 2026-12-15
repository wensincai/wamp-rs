//! Digital signal processing: 10-band.equalizer, stereo gain stage and
//! real-time spectrum analyzer.
//!
//! Everything in this module is pure logic over interleaved f32 samples —
//! no audio-device IO — so it can be exercised by headless unit tests and
//! reused by both the live engine and the offline renderer.

pub mod eq;
pub mod spectrum;

pub use eq::{Biquad, EqState, Equalizer, FilterKind, StereoGain, EQ_BANDS, EQ_FREQUENCIES};
pub use spectrum::SpectrumAnalyzer;
