//! The filters around the crusher: a four-pole low pass for the anti-alias and smoothing
//! filters, and the DC blocker.

use std::f64::consts::PI;

/// A two-pole low pass, as a topology-preserving-transform state variable filter (Simper). Its
/// cutoff can move every sample without zipper noise or instability, which the anti-alias
/// filter needs since it follows the rate knob.
#[derive(Debug, Clone, Copy, Default)]
struct Svf {
    ic1: f64,
    ic2: f64,
}

#[derive(Debug, Clone, Copy, Default)]
struct SvfCoefficients {
    a1: f64,
    a2: f64,
    a3: f64,
}

impl SvfCoefficients {
    fn low_pass(cutoff: f64, sample_rate: f64, q: f64) -> Self {
        let g = (PI * cutoff / sample_rate).tan();
        let k = 1.0 / q;
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        Self { a1, a2, a3: g * a2 }
    }
}

impl Svf {
    fn process(&mut self, c: &SvfCoefficients, x: f64) -> f64 {
        let v3 = x - self.ic2;
        let v1 = c.a1 * self.ic1 + c.a2 * v3;
        let v2 = self.ic2 + c.a2 * self.ic1 + c.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        v2
    }
}

/// The Q of the two sections of a fourth-order Butterworth low pass.
const BUTTERWORTH_Q: [f64; 2] = [0.541_196_100_146_197, 1.306_562_964_876_376_5];

/// The highest cutoff, as a fraction of the sample rate. `tan` blows up at half.
const MAX_CUTOFF: f64 = 0.45;
pub const MIN_CUTOFF_HZ: f64 = 10.0;

/// The coefficients of a fourth-order Butterworth low pass (24 dB per octave), shared by every
/// channel's filter.
#[derive(Debug, Clone, Copy, Default)]
pub struct LowPassCoefficients {
    sections: [SvfCoefficients; 2],
}

impl LowPassCoefficients {
    pub fn new(cutoff: f64, sample_rate: f64) -> Self {
        let cutoff = cutoff.clamp(
            MIN_CUTOFF_HZ.min(sample_rate * 0.25),
            sample_rate * MAX_CUTOFF,
        );
        Self {
            sections: BUTTERWORTH_Q.map(|q| SvfCoefficients::low_pass(cutoff, sample_rate, q)),
        }
    }
}

/// One channel's fourth-order low pass.
#[derive(Debug, Clone, Copy, Default)]
pub struct LowPass {
    sections: [Svf; 2],
}

impl LowPass {
    pub fn process(&mut self, c: &LowPassCoefficients, x: f64) -> f64 {
        let y = self.sections[0].process(&c.sections[0], x);
        self.sections[1].process(&c.sections[1], y)
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// The DC blocker's corner.
pub const DC_BLOCKER_HZ: f64 = 5.0;

/// A one-pole, one-zero high pass at a few hertz: removes the offset a mid-rise quantizer or a
/// lopsided waveform leaves.
#[derive(Debug, Clone, Copy, Default)]
pub struct DcBlocker {
    x1: f64,
    y1: f64,
}

impl DcBlocker {
    /// The pole for `sample_rate`.
    pub fn pole(sample_rate: f64) -> f64 {
        (-2.0 * PI * DC_BLOCKER_HZ / sample_rate).exp()
    }

    pub fn process(&mut self, pole: f64, x: f64) -> f64 {
        let y = x - self.x1 + pole * self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 48_000.0;

    /// The low pass's gain at `freq` once settled.
    fn gain_at(cutoff: f64, freq: f64) -> f64 {
        let c = LowPassCoefficients::new(cutoff, RATE);
        let mut f = LowPass::default();
        let n = 48_000;
        let mut peak: f64 = 0.0;
        for i in 0..n {
            let y = f.process(&c, (2.0 * PI * freq * i as f64 / RATE).sin());
            if i > n / 2 {
                peak = peak.max(y.abs());
            }
        }
        peak
    }

    #[test]
    fn low_pass_is_butterworth() {
        assert!((gain_at(1000.0, 100.0) - 1.0).abs() < 0.01);
        assert!((gain_at(1000.0, 1000.0) - std::f64::consts::FRAC_1_SQRT_2).abs() < 0.01);
        // 24 dB per octave: two octaves up is about -48 dB.
        assert!(gain_at(1000.0, 4000.0) < 0.005);
    }

    #[test]
    fn dc_blocker_removes_offset_and_passes_audio() {
        let pole = DcBlocker::pole(RATE);
        let mut dc = DcBlocker::default();
        let mut last = 0.0;
        for _ in 0..48_000 {
            last = dc.process(pole, 0.5);
        }
        assert!(last.abs() < 1e-6);
        let mut dc = DcBlocker::default();
        let mut peak: f64 = 0.0;
        for i in 0..48_000 {
            let y = dc.process(pole, (2.0 * PI * 200.0 * i as f64 / RATE).sin());
            if i > 24_000 {
                peak = peak.max(y.abs());
            }
        }
        assert!(peak > 0.99);
    }
}
