//! Helpers that make the digital pedals sound more like the analogue ones they stand for (ADR 0025).
//!
//! Everything here is zero-latency and allocation-free, so it runs inside `process` and the board
//! keeps reporting no latency.
//!
//! - **Anti-aliased clipping** (`Adaa`): first-order antiderivative anti-aliasing. A clipper's
//!   output is averaged over each sample step, which removes most of the harmonics that would
//!   otherwise fold back below the Nyquist frequency as harsh, inharmonic grit. It costs one
//!   `ln` and one `exp` per sample, and no oversampling, so there's no delay.
//! - **Tape wow and flutter** (`TapeWobble`): a slow and a fast wobble of the delay time, so a
//!   repeat's pitch drifts a few cents the way a tape transport's does.
//! - **Bucket-brigade tone** (`BBD_TONE_HZ`): a BBD chorus's wet signal is band-limited by its
//!   sample-and-hold clocking. The chorus rolls its top end off with this low-pass.
//! - **Tape loop saturation** (`tape_saturate`): the repeats in a tape loop round off their peaks.

use crate::dsp::{Biquad, Coeffs};
use std::f32::consts::LN_2;
use std::f64::consts::TAU;

/// Below this change in input between two samples, the antiderivative's slope is undefined, so
/// the clipper is evaluated at the midpoint instead.
const ADAA_EPS: f32 = 1e-3;

/// `ln(cosh(v))`, computed without overflow: `|v| + ln(1 + e^(-2|v|)) - ln 2`.
#[inline]
pub fn ln_cosh(v: f32) -> f32 {
    let a = v.abs();
    a + (-2.0 * a).exp().ln_1p() - LN_2
}

/// First-order antiderivative anti-aliasing for a memoryless clipper `y = curve(x)`, where
/// `anti` is an antiderivative of `curve` with `anti(0) = 0`. The output is the clipper's average
/// over the step from the previous input to this one.
#[derive(Clone, Copy, Debug, Default)]
pub struct Adaa {
    x1: f32,
    f1: f32,
}

impl Adaa {
    #[inline]
    pub fn process(&mut self, x: f32, curve: impl Fn(f32) -> f32, anti: impl Fn(f32) -> f32) -> f32 {
        let dx = x - self.x1;
        let f0 = anti(x);
        let y = if dx.abs() < ADAA_EPS { curve(0.5 * (x + self.x1)) } else { (f0 - self.f1) / dx };
        self.x1 = x;
        self.f1 = f0;
        y
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// The wow and flutter of a tape transport, shared by both channels, as a relative change of the
/// delay time: -1 to 1 for each of the two wobbles.
#[derive(Clone, Copy, Debug, Default)]
pub struct TapeWobble {
    wow: f64,
    flutter: f64,
}

/// The wow's depth as a fraction of the delay time at its peak (0.15 %, about 3 cents on a bass).
pub const WOW_DEPTH: f32 = 0.0015;
/// The flutter's depth as a fraction of the delay time at its peak (0.03 %).
pub const FLUTTER_DEPTH: f32 = 0.0003;
const WOW_HZ: f64 = 0.55;
const FLUTTER_HZ: f64 = 6.3;

impl TapeWobble {
    /// The relative change of the delay time this sample, then advances the transport by one
    /// sample. Its magnitude is at most `WOW_DEPTH + FLUTTER_DEPTH`.
    #[inline]
    pub fn next(&mut self, sample_rate: f32) -> f32 {
        let wow = (TAU * self.wow).sin() as f32;
        let flutter = (TAU * self.flutter).sin() as f32;
        let step = 1.0 / sample_rate as f64;
        self.wow = (self.wow + WOW_HZ * step).fract();
        self.flutter = (self.flutter + FLUTTER_HZ * step).fract();
        WOW_DEPTH * wow + FLUTTER_DEPTH * flutter
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// The bucket-brigade's tone: a low-pass on the chorus's wet signal, in Hz. The brigade's own
/// filters (`BucketBrigade`) now do this job, so this is kept for the delay's notes.
pub const BBD_TONE_HZ: f32 = 6_500.0;

/// Buckets in the brigade: a 1024-stage chip clocked on two phases, so the delay is 512 samples
/// of the brigade's own clock (ADR 0041).
const BBD_BUCKETS: usize = 512;
/// The anti-alias filter before the brigade, and the reconstruction filter after it, in Hz.
const BBD_AA_HZ: f32 = 9_000.0;
const BBD_RECON_HZ: f32 = 7_000.0;

/// A bucket-brigade delay line (ADR 0041): the input is anti-aliased, sampled and held into a
/// bucket at the brigade's clock, and the output is the oldest bucket, reconstructed. The clock
/// sets the delay (`BBD_BUCKETS` clock periods), so the sample rate moves with the modulation.
/// The ring is allocated once in `new`, so `process` never allocates.
#[derive(Clone, Debug)]
pub struct BucketBrigade {
    sr: f32,
    ring: Vec<f32>,
    write: usize,
    acc: f32,
    aa: Biquad,
    recon: Biquad,
}

impl BucketBrigade {
    pub fn new(sr: f32) -> Self {
        Self {
            sr,
            ring: vec![0.0; BBD_BUCKETS],
            write: 0,
            acc: 0.0,
            aa: Biquad::new(Coeffs::lowpass(sr, BBD_AA_HZ, 0.707)),
            recon: Biquad::new(Coeffs::lowpass(sr, BBD_RECON_HZ, 0.707)),
        }
    }

    /// One sample in, the delayed sample out, with the delay in ms.
    #[inline]
    pub fn process(&mut self, x: f32, delay_ms: f32) -> f32 {
        let sampled = self.aa.process(x);
        // The clock that puts BBD_BUCKETS buckets across the delay.
        let clock = BBD_BUCKETS as f32 / (delay_ms.max(0.1) * 0.001);
        self.acc += clock / self.sr;
        while self.acc >= 1.0 {
            self.acc -= 1.0;
            self.ring[self.write] = sampled;
            self.write = (self.write + 1) % BBD_BUCKETS;
        }
        self.recon.process(self.ring[self.write])
    }

    pub fn reset(&mut self) {
        self.ring.fill(0.0);
        self.write = 0;
        self.acc = 0.0;
        self.aa.reset();
        self.recon.reset();
    }
}

/// How hard a tape loop's repeats are pushed into their saturation.
const LOOP_DRIVE: f32 = 2.5;

/// The tape loop's soft saturation: `tanh` of the repeat, scaled back down by the drive. Quiet
/// repeats pass at unity and only the loud peaks round off, so it never adds gain.
#[inline]
pub fn tape_saturate(x: f32) -> f32 {
    (LOOP_DRIVE * x).tanh() / LOOP_DRIVE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ln_cosh_matches_the_direct_formula_and_stays_finite() {
        for v in [-3.0f32, -0.4, 0.0, 0.7, 2.5] {
            assert!((ln_cosh(v) - v.cosh().ln()).abs() < 1e-5, "{v}");
        }
        assert!(ln_cosh(500.0).is_finite());
        assert!((ln_cosh(500.0) - (500.0 - LN_2)).abs() < 1e-3);
    }

    #[test]
    fn adaa_of_a_straight_line_is_the_curve_itself() {
        // For a clipper that is linear over the step, ADAA returns the clipper's value.
        let curve = |x: f32| 0.5 * x;
        let anti = |x: f32| 0.25 * x * x;
        let mut a = Adaa::default();
        for i in 0..50 {
            let x = 0.1 * i as f32;
            let y = a.process(x, curve, anti);
            if i > 0 {
                assert!((y - curve(x - 0.05)).abs() < 1e-4, "{i} {y}");
            }
        }
    }

    #[test]
    fn tape_saturation_is_transparent_when_quiet_and_never_adds_gain() {
        assert!((tape_saturate(0.01) / 0.01 - 1.0).abs() < 0.01);
        for i in -300..=300 {
            let x = i as f32 / 100.0;
            assert!(tape_saturate(x).abs() <= x.abs() + 1e-6);
        }
    }

    /// The amplitude of one exact frequency in `x`, by a single DFT bin.
    fn bin_amp(x: &[f32], sr: f64, hz: f64) -> f64 {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &v) in x.iter().enumerate() {
            let p = TAU * hz * i as f64 / sr;
            re += v as f64 * p.cos();
            im -= v as f64 * p.sin();
        }
        2.0 * (re * re + im * im).sqrt() / x.len() as f64
    }

    /// Clips a sine with `curve`, either straight or with the anti-aliasing, at `sr`.
    fn clipped_sine(
        curve: impl Fn(f32) -> f32,
        anti: Option<fn(f32) -> f32>,
        gain: f32,
        hz: f32,
        sr: f32,
    ) -> Vec<f32> {
        let mut a = Adaa::default();
        (0..sr as usize)
            .map(|i| {
                let u = gain * 0.5 * (std::f32::consts::TAU * hz * i as f32 / sr).sin();
                match anti {
                    Some(f) => a.process(u, &curve, f),
                    None => curve(u),
                }
            })
            .collect()
    }

    #[test]
    fn antiderivatives_have_the_clipper_as_their_slope() {
        let h = 1e-3f32;
        for i in -300..=300 {
            let x = i as f32 / 100.0;
            let d = (crate::pedals::drive_antiderivative(x + h) - crate::pedals::drive_antiderivative(x - h)) / (2.0 * h);
            assert!((d - crate::pedals::drive_curve(x)).abs() < 2e-3, "drive {x}");
            let d = (crate::effects::fuzz_antiderivative(x + h) - crate::effects::fuzz_antiderivative(x - h)) / (2.0 * h);
            assert!((d - crate::effects::fuzz_curve(x)).abs() < 2e-3, "fuzz {x}");
        }
    }

    #[test]
    fn anti_aliasing_cuts_the_harmonics_that_fold_back_on_the_overdrive() {
        // A 7.3 kHz sine clipped hard at 48 kHz: its 4th harmonic, at 29.2 kHz, folds back to
        // 18.8 kHz, which no harmonic of 7.3 kHz lands on. Anything there is aliasing.
        let sr = 48_000.0;
        let gain = 60.0f32; // drive = 1
        let fold = 18_800.0;
        let naive = clipped_sine(crate::pedals::drive_curve, None, gain, 7_300.0, sr);
        let adaa = clipped_sine(
            crate::pedals::drive_curve,
            Some(crate::pedals::drive_antiderivative),
            gain,
            7_300.0,
            sr,
        );
        let fund = bin_amp(&naive, sr as f64, 7_300.0);
        let alias_naive = bin_amp(&naive, sr as f64, fold) / fund;
        let alias_adaa = bin_amp(&adaa, sr as f64, fold) / fund;
        eprintln!("overdrive alias: naive {:.1} dBc, adaa {:.1} dBc", 20.0 * alias_naive.log10(), 20.0 * alias_adaa.log10());
        // First-order ADAA takes about 5 dB off the folded harmonic (measured: -46 to -52 dBc).
        assert!(alias_adaa < alias_naive * 0.6, "{alias_adaa} vs {alias_naive}");
        assert!(20.0 * alias_adaa.log10() < -50.0, "{}", 20.0 * alias_adaa.log10());
    }

    #[test]
    fn anti_aliasing_cuts_the_fuzz_fold_back_too() {
        let sr = 48_000.0;
        let gain = crate::effects::fuzz_gain(1.0);
        let fold = 18_800.0;
        let naive = clipped_sine(crate::effects::fuzz_curve, None, gain, 7_300.0, sr);
        let adaa = clipped_sine(
            crate::effects::fuzz_curve,
            Some(crate::effects::fuzz_antiderivative),
            gain,
            7_300.0,
            sr,
        );
        let fund = bin_amp(&naive, sr as f64, 7_300.0);
        let alias_naive = bin_amp(&naive, sr as f64, fold) / fund;
        let alias_adaa = bin_amp(&adaa, sr as f64, fold) / fund;
        eprintln!("fuzz alias: naive {:.1} dBc, adaa {:.1} dBc", 20.0 * alias_naive.log10(), 20.0 * alias_adaa.log10());
        // Measured -61.5 to -66.4 dBc: about 5 dB off.
        assert!(alias_adaa < alias_naive * 0.6, "{alias_adaa} vs {alias_naive}");
    }

    #[test]
    fn tape_wobble_stays_within_its_depth_and_wobbles_both_ways() {
        let sr = 48_000.0;
        let mut w = TapeWobble::default();
        let (mut lo, mut hi) = (f32::MAX, f32::MIN);
        for _ in 0..(sr as usize * 10) {
            let v = w.next(sr);
            lo = lo.min(v);
            hi = hi.max(v);
        }
        let depth = WOW_DEPTH + FLUTTER_DEPTH;
        assert!(lo >= -depth - 1e-6 && hi <= depth + 1e-6, "{lo} {hi}");
        assert!(lo < -0.5 * WOW_DEPTH && hi > 0.5 * WOW_DEPTH, "{lo} {hi}");
    }
}
