//! Real-time spectrum analyzer. Port of the vDSP FFT tap in
//! `AudioEngine.swift` (`processSpectrumData` / `prepareSpectrumFFT`).
//!
//! Parameter parity with the Swift implementation:
//! - Hann window, FFT size a power of two (the tap uses 1024),
//! - log-spaced bin ranges from 32 Hz to min(16 kHz, Nyquist),
//! - band power summed per bar, `sqrt(power)/windowSum` amplitude,
//! - compression exponent 0.5 (lifts quiet bands), gain +4.5 dB,
//! - clamped to [0, 1].

use rustfft::num_complex::Complex;
use rustfft::{Fft, FftPlanner};
use std::f64::consts::PI;
use std::ops::Range;
use std::sync::Arc;

pub const SPECTRUM_MIN_FREQUENCY: f64 = 32.0;
pub const SPECTRUM_MAX_FREQUENCY: f64 = 16_000.0;
pub const SPECTRUM_COMPRESSION: f64 = 0.5;
/// +4.5 dB expressed as a linear amplitude factor: 10^(4.5/20).
pub const SPECTRUM_GAIN: f64 = 1.6788040181124997;

/// Reusable FFT state. Construct once per (fft_size, bars, sample_rate)
/// triple and call [`SpectrumAnalyzer::analyze`] on each buffer.
pub struct SpectrumAnalyzer {
    fft_size: usize,
    half_size: usize,
    bars: usize,
    window: Vec<f32>,
    normalization: f64,
    ranges: Vec<Range<usize>>,
    fft: Arc<dyn Fft<f32>>,
    scratch: Vec<Complex<f32>>,
}

impl SpectrumAnalyzer {
    pub fn new(fft_size: usize, bars: usize, sample_rate: f64) -> Self {
        assert!(fft_size >= 2 && fft_size.is_power_of_two());
        assert!(bars > 0 && bars <= fft_size / 2);

        let half_size = fft_size / 2;
        // Periodic Hann window — same shape as vDSP_HANN_NORM.
        let window: Vec<f32> = (0..fft_size)
            .map(|n| (0.5 - 0.5 * (2.0 * PI * n as f64 / fft_size as f64).cos()) as f32)
            .collect();
        let normalization: f64 = window.iter().map(|&w| w as f64).sum();

        let hz_per_bin = sample_rate / fft_size as f64;
        let max_frequency = SPECTRUM_MAX_FREQUENCY.min(sample_rate / 2.0);
        let ratio = (max_frequency / SPECTRUM_MIN_FREQUENCY).powf(1.0 / bars as f64);
        let ranges: Vec<Range<usize>> = (0..bars)
            .map(|i| {
                let lower = SPECTRUM_MIN_FREQUENCY * ratio.powi(i as i32);
                let upper = SPECTRUM_MIN_FREQUENCY * ratio.powi(i as i32 + 1);
                let start = ((lower / hz_per_bin) as usize).max(1).min(half_size - 1);
                let end = ((upper / hz_per_bin) as usize)
                    .max(start + 1)
                    .min(half_size);
                start..end
            })
            .collect();

        let mut planner = FftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(fft_size);

        Self {
            fft_size,
            half_size,
            bars,
            window,
            normalization,
            ranges,
            fft,
            scratch: vec![Complex::new(0.0, 0.0); fft_size],
        }
    }

    /// Analyze one block of mono samples. Blocks shorter than `fft_size` are
    /// zero-padded; longer blocks are truncated (the Swift tap uses a fixed
    /// 1024-frame buffer).
    ///
    /// Returns one value in [0, 1] per bar.
    pub fn analyze(&mut self, samples: &[f32]) -> Vec<f32> {
        for (i, slot) in self.scratch.iter_mut().enumerate() {
            let s = samples.get(i).copied().unwrap_or(0.0) * self.window[i];
            *slot = Complex::new(s, 0.0);
        }
        self.fft.process(&mut self.scratch);

        let mut spectrum = vec![0.0f32; self.bars];
        for (i, range) in self.ranges.iter().enumerate() {
            // rustfft's forward transform is unscaled, matching vDSP's
            // zrip magnitude domain up to a constant we fold into
            // normalization by the window sum.
            let power: f64 = range
                .clone()
                .map(|k| {
                    let c = self.scratch[k];
                    (c.re as f64) * (c.re as f64) + (c.im as f64) * (c.im as f64)
                })
                .sum();
            let amplitude = power.sqrt() / self.normalization;
            spectrum[i] = (amplitude.powf(SPECTRUM_COMPRESSION) * SPECTRUM_GAIN).min(1.0) as f32;
        }
        spectrum
    }

    pub fn fft_size(&self) -> usize {
        self.fft_size
    }

    pub fn bars(&self) -> usize {
        self.bars
    }

    /// FFT-bin ranges used for each bar — exposed for layout/debugging.
    pub fn ranges(&self) -> &[Range<usize>] {
        &self.ranges
    }

    pub fn half_size(&self) -> usize {
        self.half_size
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gain_matches_plus_4_5_db() {
        assert!((SPECTRUM_GAIN - 10f64.powf(4.5 / 20.0)).abs() < 1e-9);
    }

    #[test]
    fn silence_produces_zero_bars() {
        let mut a = SpectrumAnalyzer::new(1024, 19, 44100.0);
        let out = a.analyze(&vec![0.0; 1024]);
        assert!(out.iter().all(|&v| v == 0.0));
    }

    #[test]
    fn tone_lights_up_the_matching_bar() {
        let mut a = SpectrumAnalyzer::new(1024, 19, 44100.0);
        let sr = 44100.0;
        // 1000 Hz sine at full scale.
        let signal: Vec<f32> = (0..1024)
            .map(|n| (2.0 * PI * 1000.0 * n as f64 / sr).sin() as f32)
            .collect();
        let out = a.analyze(&signal);
        let peak = out
            .iter()
            .enumerate()
            .max_by(|x, y| x.1.partial_cmp(y.1).unwrap())
            .unwrap();
        assert!(
            *peak.1 > 0.1,
            "tone should produce a visible bar, got {:?}",
            out
        );
        // 1 kHz sits in a low-mid bar, not the very first (32 Hz) or last.
        assert!(peak.0 > 1 && peak.0 < 18, "unexpected peak bar {}", peak.0);
    }

    #[test]
    fn bars_are_log_spaced_and_monotonic() {
        let a = SpectrumAnalyzer::new(1024, 26, 44100.0);
        let ranges = a.ranges();
        assert_eq!(ranges.len(), 26);
        for (i, r) in ranges.iter().enumerate() {
            assert!(r.start < r.end, "empty bar {}", i);
            assert!(r.end <= a.half_size());
            if i > 0 {
                assert!(
                    r.start >= ranges[i - 1].start,
                    "bin ranges not monotonic at {}",
                    i
                );
            }
        }
    }

    #[test]
    fn short_blocks_are_zero_padded() {
        let mut a = SpectrumAnalyzer::new(1024, 19, 44100.0);
        let out = a.analyze(&vec![0.1; 64]);
        assert_eq!(out.len(), 19);
        assert!(out.iter().all(|v| v.is_finite()));
    }
}
