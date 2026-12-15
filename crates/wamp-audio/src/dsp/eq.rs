//! 10-band equalizer and stereo gain stage.
//!
//! Port of the `AVAudioUnitEQ` chain in `AudioEngine.swift`:
//! - band 0 = low-shelf @ 70 Hz, band 9 = high-shelf @ 16 kHz,
//!   bands 1..9 = peaking (parametric) with a 1-octave bandwidth,
//! - preamp is the EQ unit's `globalGain` (bypassed together with the EQ),
//! - volume/balance are the mixer volume + player pan applied after the EQ.
//!
//! Coefficients follow the RBJ Audio EQ Cookbook and are normalized by `a0`.
//! The biquad uses Direct Form II Transposed — numerically stable at 44.1 kHz
//! even for the 16 kHz shelf.

use std::f64::consts::PI;

/// Exactly the frequencies from `AudioEngine.eqFrequencies`.
pub const EQ_FREQUENCIES: [f64; 10] = [
    70.0, 180.0, 320.0, 600.0, 1000.0, 3000.0, 6000.0, 12000.0, 14000.0, 16000.0,
];
pub const EQ_BANDS: usize = 10;
pub const MAX_GAIN_DB: f32 = 12.0;
pub const MIN_GAIN_DB: f32 = -12.0;

/// Bandwidth of the middle (peaking) bands, in octaves — Swift sets
/// `band.bandwidth = 1.0`.
const BANDWIDTH_OCTAVES: f64 = 1.0;

/// Which transfer function a biquad realizes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterKind {
    LowShelf,
    Peaking,
    HighShelf,
}

/// A single RBJ biquad, with state, working on one channel.
#[derive(Debug, Clone)]
pub struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

impl Biquad {
    /// Build a filter. `gain_db` only affects shelf/peaking shapes.
    pub fn new(kind: FilterKind, freq: f64, gain_db: f64, sample_rate: f64) -> Self {
        let (b0, b1, b2, a1, a2) = coefficients(kind, freq, gain_db, sample_rate);
        Self {
            b0,
            b1,
            b2,
            a1,
            a2,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    /// Replace coefficients (e.g. after a band gain change) without dropping
    /// the filter's state, so no click is introduced on a live EQ tweak.
    pub fn retune(&mut self, kind: FilterKind, freq: f64, gain_db: f64, sample_rate: f64) {
        let (b0, b1, b2, a1, a2) = coefficients(kind, freq, gain_db, sample_rate);
        self.b0 = b0;
        self.b1 = b1;
        self.b2 = b2;
        self.a1 = a1;
        self.a2 = a2;
    }

    pub fn reset(&mut self) {
        self.x1 = 0.0;
        self.x2 = 0.0;
        self.y1 = 0.0;
        self.y2 = 0.0;
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let xn = x as f64;
        let yn = self.b0 * xn + self.b1 * self.x1 + self.b2 * self.x2
            - self.a1 * self.y1
            - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = xn;
        self.y2 = self.y1;
        self.y1 = yn;
        yn as f32
    }

    /// Magnitude response `|H(e^{jw})|` at `freq` Hz — used by the tests to
    /// assert boost/cut behaviour without an audio device.
    pub fn magnitude_at(&self, freq: f64, sample_rate: f64) -> f64 {
        let w = 2.0 * PI * freq / sample_rate;
        let (wr, wi) = (w.cos(), -w.sin());
        // z^-2 = (cos 2w, -sin 2w)
        let (wr2, wi2) = ((2.0 * w).cos(), -(2.0 * w).sin());
        // numerator = b0 + b1 z^-1 + b2 z^-2
        let nr = self.b0 + self.b1 * wr + self.b2 * wr2;
        let ni = self.b1 * wi + self.b2 * wi2;
        // denominator = 1 + a1 z^-1 + a2 z^-2
        let dr = 1.0 + self.a1 * wr + self.a2 * wr2;
        let di = self.a1 * wi + self.a2 * wi2;
        ((nr * nr + ni * ni) / (dr * dr + di * di)).sqrt()
    }
}

/// AVAudioUnitEQ's `bandwidth` is in octaves; convert it to RBJ's Q using the
/// standard relation. At 1 octave and mid-band this is ~1.414, matching
/// Apple's parametric band.
fn bandwidth_to_q(bw_octaves: f64, w0: f64) -> f64 {
    1.0 / (2.0 * ((2.0f64).ln() / 2.0 * bw_octaves * w0 / w0.sin()).sinh())
}

fn coefficients(
    kind: FilterKind,
    freq: f64,
    gain_db: f64,
    sample_rate: f64,
) -> (f64, f64, f64, f64, f64) {
    let w0 = 2.0 * PI * freq.min(sample_rate * 0.49).max(1.0) / sample_rate;
    let cw = w0.cos();
    let sw = w0.sin();
    let a = 10f64.powf(gain_db / 40.0);
    let sqrt_a = a.sqrt();

    // Shelf slope S = 1 (the RBJ default, matching AVAudioUnitEQ shelves).
    let alpha_shelf = sw / 2.0 * 2.0f64.sqrt();

    let (b0, b1, b2, a0, a1, a2) = match kind {
        FilterKind::Peaking => {
            let alpha = sw / (2.0 * bandwidth_to_q(BANDWIDTH_OCTAVES, w0));
            (
                1.0 + alpha * a,
                -2.0 * cw,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * cw,
                1.0 - alpha / a,
            )
        }
        FilterKind::LowShelf => (
            a * ((a + 1.0) - (a - 1.0) * cw + 2.0 * sqrt_a * alpha_shelf),
            2.0 * a * ((a - 1.0) - (a + 1.0) * cw),
            a * ((a + 1.0) - (a - 1.0) * cw - 2.0 * sqrt_a * alpha_shelf),
            (a + 1.0) + (a - 1.0) * cw + 2.0 * sqrt_a * alpha_shelf,
            -2.0 * ((a - 1.0) + (a + 1.0) * cw),
            (a + 1.0) + (a - 1.0) * cw - 2.0 * sqrt_a * alpha_shelf,
        ),
        FilterKind::HighShelf => (
            a * ((a + 1.0) + (a - 1.0) * cw + 2.0 * sqrt_a * alpha_shelf),
            -2.0 * a * ((a - 1.0) + (a + 1.0) * cw),
            a * ((a + 1.0) + (a - 1.0) * cw - 2.0 * sqrt_a * alpha_shelf),
            (a + 1.0) - (a - 1.0) * cw + 2.0 * sqrt_a * alpha_shelf,
            2.0 * ((a - 1.0) - (a + 1.0) * cw),
            (a + 1.0) - (a - 1.0) * cw - 2.0 * sqrt_a * alpha_shelf,
        ),
    };
    (b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0)
}

fn kind_for_band(i: usize) -> FilterKind {
    if i == 0 {
        FilterKind::LowShelf
    } else if i == EQ_BANDS - 1 {
        FilterKind::HighShelf
    } else {
        FilterKind::Peaking
    }
}

pub fn clamp_gain(gain: f32) -> f32 {
    gain.clamp(MIN_GAIN_DB, MAX_GAIN_DB)
}

/// EQ configuration + coefficients (no per-sample state).
#[derive(Debug, Clone)]
pub struct Equalizer {
    pub bands: [f32; EQ_BANDS],
    pub preamp_gain: f32,
    pub enabled: bool,
    sample_rate: f64,
    coefficients: [(f64, f64, f64, f64, f64); EQ_BANDS],
}

impl Equalizer {
    pub fn new(sample_rate: f64) -> Self {
        let mut eq = Self {
            bands: [0.0; EQ_BANDS],
            preamp_gain: 0.0,
            enabled: true,
            sample_rate,
            coefficients: [(0.0, 0.0, 0.0, 0.0, 0.0); EQ_BANDS],
        };
        eq.rebuild();
        eq
    }

    pub fn set_sample_rate(&mut self, sample_rate: f64) {
        if (self.sample_rate - sample_rate).abs() > f64::EPSILON {
            self.sample_rate = sample_rate;
            self.rebuild();
        }
    }

    pub fn set_band(&mut self, band: usize, gain_db: f32) {
        if band < EQ_BANDS {
            self.bands[band] = clamp_gain(gain_db);
            self.rebuild_band(band);
        }
    }

    pub fn set_all_bands(&mut self, gains: &[f32]) {
        for (i, &g) in gains.iter().take(EQ_BANDS).enumerate() {
            self.bands[i] = clamp_gain(g);
        }
        self.rebuild();
    }

    pub fn set_preamp(&mut self, gain_db: f32) {
        self.preamp_gain = clamp_gain(gain_db);
    }

    pub fn reset(&mut self) {
        self.bands = [0.0; EQ_BANDS];
        self.preamp_gain = 0.0;
        self.rebuild();
    }

    fn rebuild(&mut self) {
        for i in 0..EQ_BANDS {
            self.rebuild_band(i);
        }
    }

    fn rebuild_band(&mut self, i: usize) {
        self.coefficients[i] = coefficients(
            kind_for_band(i),
            EQ_FREQUENCIES[i],
            self.bands[i] as f64,
            self.sample_rate,
        );
    }

    /// Allocate per-channel biquad state for this configuration.
    pub fn make_state(&self, channels: usize) -> EqState {
        let mut state = EqState {
            channels,
            filters: Vec::with_capacity(channels),
            preamp_linear: 1.0,
        };
        for _ in 0..channels {
            let mut band_filters = Vec::with_capacity(EQ_BANDS);
            for &(b0, b1, b2, a1, a2) in &self.coefficients {
                band_filters.push(Biquad {
                    b0,
                    b1,
                    b2,
                    a1,
                    a2,
                    x1: 0.0,
                    x2: 0.0,
                    y1: 0.0,
                    y2: 0.0,
                });
            }
            state.filters.push(band_filters);
        }
        state.preamp_linear = if self.enabled {
            10f64.powf(self.preamp_gain as f64 / 20.0) as f32
        } else {
            1.0
        };
        state
    }
}

/// Mutable per-channel biquad state. Apply to interleaved samples with
/// [`EqState::process`].
#[derive(Debug, Clone)]
pub struct EqState {
    channels: usize,
    /// `[channel][band]`
    filters: Vec<Vec<Biquad>>,
    preamp_linear: f32,
}

impl EqState {
    pub fn reset(&mut self) {
        for ch in &mut self.filters {
            for f in ch {
                f.reset();
            }
        }
    }

    /// Process interleaved f32 frames in place.
    #[inline]
    pub fn process(&mut self, samples: &mut [f32]) {
        let ch = self.channels.max(1);
        for frame in samples.chunks_exact_mut(ch) {
            for (c, sample) in frame.iter_mut().enumerate() {
                let mut v = *sample * self.preamp_linear;
                for f in &mut self.filters[c] {
                    v = f.process(v);
                }
                *sample = v;
            }
        }
    }
}

/// Post-EQ volume + balance. Swift: `mainMixerNode.outputVolume` and
/// `AVAudioPlayerNode.pan`. Pan uses a linear taper that is unity at center.
#[derive(Debug, Clone, Copy)]
pub struct StereoGain {
    pub volume: f32,
    pub balance: f32,
    pub muted: bool,
}

impl Default for StereoGain {
    fn default() -> Self {
        Self {
            volume: 0.75,
            balance: 0.0,
            muted: false,
        }
    }
}

impl StereoGain {
    pub fn new(volume: f32, balance: f32) -> Self {
        Self {
            volume,
            balance: balance.clamp(-1.0, 1.0),
            muted: false,
        }
    }

    /// Left/right linear-taper pan gains, unity at center.
    pub fn channel_gains(&self) -> (f32, f32) {
        let v = if self.muted { 0.0 } else { self.volume };
        if self.balance >= 0.0 {
            (v * (1.0 - self.balance), v)
        } else {
            (v, v * (1.0 + self.balance))
        }
    }

    /// Apply to stereo interleaved f32 samples in place. For mono, only the
    /// volume component is applied.
    pub fn process(&self, samples: &mut [f32], channels: usize) {
        let (lg, rg) = self.channel_gains();
        match channels {
            2 => {
                for frame in samples.chunks_exact_mut(2) {
                    frame[0] *= lg;
                    frame[1] *= rg;
                }
            }
            _ => {
                for s in samples.iter_mut() {
                    *s *= if self.muted { 0.0 } else { self.volume };
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frequencies_match_swift_reference() {
        assert_eq!(
            EQ_FREQUENCIES,
            [70.0, 180.0, 320.0, 600.0, 1000.0, 3000.0, 6000.0, 12000.0, 14000.0, 16000.0]
        );
    }

    #[test]
    fn flat_eq_is_unity_gain() {
        let eq = Equalizer::new(44100.0);
        let mut state = eq.make_state(2);
        let mut samples = vec![0.5f32; 16];
        state.process(&mut samples);
        for &s in &samples {
            assert!((s - 0.5).abs() < 1e-4, "flat EQ changed sample to {}", s);
        }
    }

    #[test]
    fn peaking_band_boosts_center_cuts_at_zero_gain() {
        let b = Biquad::new(FilterKind::Peaking, 1000.0, 12.0, 44100.0);
        let mag = b.magnitude_at(1000.0, 44100.0);
        assert!(mag > 3.0, "expected >3x boost at center, got {}", mag);
        let flat = Biquad::new(FilterKind::Peaking, 1000.0, 0.0, 44100.0);
        assert!((flat.magnitude_at(1000.0, 44100.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn peaking_cut_attenuates_center() {
        let b = Biquad::new(FilterKind::Peaking, 1000.0, -12.0, 44100.0);
        let mag = b.magnitude_at(1000.0, 44100.0);
        assert!(mag < 0.4, "expected attenuation at center, got {}", mag);
    }

    #[test]
    fn shelf_affects_band_edge() {
        let low = Biquad::new(FilterKind::LowShelf, 70.0, 12.0, 44100.0);
        assert!(low.magnitude_at(20.0, 44100.0) > 2.0);
        // Far above the shelf corner the response returns to unity.
        assert!((low.magnitude_at(5000.0, 44100.0) - 1.0).abs() < 0.2);
    }

    #[test]
    fn gain_is_clamped_to_twelve_db() {
        let mut eq = Equalizer::new(44100.0);
        eq.set_band(0, 100.0);
        assert_eq!(eq.bands[0], MAX_GAIN_DB);
        eq.set_band(9, -100.0);
        assert_eq!(eq.bands[9], MIN_GAIN_DB);
    }

    #[test]
    fn disabled_eq_bypasses_preamp() {
        let mut eq = Equalizer::new(44100.0);
        eq.set_preamp(12.0);
        eq.enabled = false;
        let mut state = eq.make_state(1);
        let mut samples = vec![0.25f32; 8];
        state.process(&mut samples);
        assert!((samples[0] - 0.25).abs() < 1e-5);
    }

    #[test]
    fn stereo_gain_center_is_unity_volume() {
        let g = StereoGain::new(1.0, 0.0);
        assert_eq!(g.channel_gains(), (1.0, 1.0));
        let g = StereoGain::new(1.0, 1.0);
        assert_eq!(g.channel_gains(), (0.0, 1.0));
        let g = StereoGain::new(1.0, -1.0);
        assert_eq!(g.channel_gains(), (1.0, 0.0));
    }

    #[test]
    fn muted_gain_is_silent() {
        let mut g = StereoGain::new(1.0, 0.0);
        g.muted = true;
        assert_eq!(g.channel_gains(), (0.0, 0.0));
    }
}
