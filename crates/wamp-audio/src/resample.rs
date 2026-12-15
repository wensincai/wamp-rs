//! Minimal stateful linear resampler for interleaved f32 frames.
//!
//! The engine outputs at the device's rate while decoded files may be at
//! 44.1/48 kHz (or rarer rates). A linear interpolator keeps the gapless
//! pipeline simple and deterministic; it is bypassed entirely when the rates
//! match, which is the common case and preserves sample-exact CUE boundaries.

#[derive(Debug, Clone)]
pub struct LinearResampler {
    /// Input frames consumed per one output frame.
    step: f64,
    /// Position (in input frames) of the next output frame to emit.
    next_out: f64,
    channels: usize,
    previous: Vec<f32>,
    previous_index: i64,
    started: bool,
}

impl LinearResampler {
    pub fn new(input_rate: u32, output_rate: u32, channels: usize) -> Self {
        Self {
            step: input_rate as f64 / output_rate as f64,
            next_out: 0.0,
            channels: channels.max(1),
            previous: vec![0.0; channels.max(1)],
            previous_index: -1,
            started: false,
        }
    }

    pub fn is_passthrough(&self) -> bool {
        (self.step - 1.0).abs() < f64::EPSILON
    }

    pub fn reset(&mut self) {
        self.next_out = 0.0;
        self.previous.fill(0.0);
        self.previous_index = -1;
        self.started = false;
    }

    /// Feed one interleaved input frame. Emits zero or more output frames into
    /// `out`, returning the number of frames written.
    pub fn push_frame(&mut self, frame: &[f32], out: &mut Vec<f32>) -> usize {
        let idx = if self.started {
            self.previous_index + 1
        } else {
            0
        };
        if !self.started {
            self.previous.copy_from_slice(frame);
            self.previous_index = idx;
            self.started = true;
            return 0;
        }

        let mut written = 0;
        // Emit every output position that falls in [previous_index, idx].
        while self.next_out < idx as f64 {
            let frac = self.next_out - self.previous_index as f64;
            for c in 0..self.channels {
                let a = self.previous.get(c).copied().unwrap_or(0.0);
                let b = frame.get(c).copied().unwrap_or(a);
                out.push(a + (b - a) * frac as f32);
            }
            written += 1;
            self.next_out += self.step;
        }
        self.previous.copy_from_slice(frame);
        self.previous_index = idx;
        written
    }

    /// Hold the last sample to flush any remaining output positions at the
    /// tail of a segment.
    pub fn flush(&mut self, out: &mut Vec<f32>, until_input_frame: f64) -> usize {
        let mut written = 0;
        while self.next_out < until_input_frame && written < 16 {
            for c in 0..self.channels {
                out.push(self.previous.get(c).copied().unwrap_or(0.0));
            }
            written += 1;
            self.next_out += self.step;
        }
        written
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passthrough_when_rates_match() {
        let r = LinearResampler::new(44100, 44100, 2);
        assert!(r.is_passthrough());
    }

    #[test]
    fn upsamples_to_twice_as_many_frames() {
        let mut r = LinearResampler::new(22050, 44100, 1);
        let mut out = Vec::new();
        for n in 0..100 {
            r.push_frame(&[n as f32], &mut out);
        }
        // ~199 output frames for 100 input frames at 2x.
        assert!(out.len() >= 195 && out.len() <= 200, "got {}", out.len());
    }

    #[test]
    fn downsample_reduces_frames() {
        let mut r = LinearResampler::new(48000, 24000, 1);
        let mut out = Vec::new();
        for n in 0..100 {
            r.push_frame(&[n as f32], &mut out);
        }
        assert!(out.len() >= 48 && out.len() <= 52, "got {}", out.len());
    }
}
