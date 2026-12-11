//! Test-only prototype for ADR 0076: a tone preamp in the style of a bass preamp with a sweepable
//! mid, an adaptive low cut and a clean-to-warm clipper. Described generically; nothing here ships.
//!
//! The chain: an adaptive low cut (its corner rises with Drive), the Drive gain, a biased tanh
//! clipper with first-order antiderivative anti-aliasing (ADR 0025, zero latency), a DC block, a
//! 3-band EQ after the clipper (bass shelf, sweepable mid peak, treble shelf), the level, then the
//! Blend, which mixes the untouched input back in (the DI role).
//!
//! Run the measurements with `cargo test --lib tone_preamp_research -- --nocapture`.

use crate::analogue::{ln_cosh, Adaa};
use crate::dsp::{Biquad, Coeffs};
use crate::pedals::drive_gain;
use std::f64::consts::PI;

const RATE: f32 = 48_000.0;
/// Half a second of settling before the analysis window.
const SETTLE: usize = 24_000;
/// Two seconds, so every 0.5 Hz step is an exact DFT bin.
const WINDOW: usize = 96_000;
const TOTAL: usize = SETTLE + WINDOW;

/// The prototype's controls.
#[derive(Clone, Copy, Debug)]
pub struct Tone {
    /// 0 to 1: the gain into the clipper (`drive_gain`, 60^drive) and the bias's warmth.
    pub drive: f32,
    /// Bass shelf at 100 Hz, dB.
    pub bass_db: f32,
    /// Sweepable mid peak, dB, at `mid_hz` (Q 1.0).
    pub mid_db: f32,
    pub mid_hz: f32,
    /// Treble shelf at 3 kHz, dB.
    pub treble_db: f32,
    /// 0 is the full pedal; 1 is the dry input (the DI role), bit for bit.
    pub blend: f32,
    /// The output level, 0 to 1.
    pub level: f32,
    /// True: the low cut's corner rises with Drive. False: fixed at 30 Hz.
    pub adaptive: bool,
    /// True: first-order antiderivative anti-aliasing. False: the bare clipper, for comparison.
    pub adaa: bool,
}

impl Default for Tone {
    fn default() -> Self {
        Self { drive: 0.5, bass_db: 0.0, mid_db: 0.0, mid_hz: 700.0, treble_db: 0.0, blend: 0.0, level: 0.7, adaptive: true, adaa: true }
    }
}

/// The low cut's corner: 30 Hz at Drive 0, rising to 90 Hz at Drive 1 when adaptive.
pub fn low_cut_hz(t: &Tone) -> f32 {
    if t.adaptive {
        30.0 + 60.0 * t.drive
    } else {
        30.0
    }
}

/// The clipper's bias: 0.05 (nearly symmetric) at Drive 0 to 0.35 at Drive 1, so the clipper is
/// clean-ish at low drive and adds even harmonics as the drive rises.
pub fn clipper_bias(drive: f32) -> f32 {
    0.05 + 0.3 * drive
}

pub struct Preamp {
    t: Tone,
    lowcut: Biquad,
    gain: f32,
    bias: f32,
    adaa: Adaa,
    dc: Biquad,
    bass: Biquad,
    mid: Biquad,
    treble: Biquad,
}

impl Preamp {
    pub fn new(t: Tone) -> Self {
        Self {
            lowcut: Biquad::new(Coeffs::highpass(RATE, low_cut_hz(&t), 0.707)),
            gain: drive_gain(t.drive),
            bias: clipper_bias(t.drive),
            adaa: Adaa::default(),
            dc: Biquad::new(Coeffs::highpass(RATE, 20.0, 0.707)),
            bass: Biquad::new(Coeffs::low_shelf(RATE, 100.0, t.bass_db)),
            mid: Biquad::new(Coeffs::peaking(RATE, t.mid_hz, 1.0, t.mid_db)),
            treble: Biquad::new(Coeffs::high_shelf(RATE, 3000.0, t.treble_db)),
            t,
        }
    }

    /// One sample. No buffer and no oversampling, so the latency is zero.
    pub fn process(&mut self, x: f32) -> f32 {
        let hp = self.lowcut.process(x);
        let u = self.gain * hp;
        let b = self.bias;
        let curve = move |v: f32| (v + b).tanh() - b.tanh();
        let anti = move |v: f32| ln_cosh(v + b) - ln_cosh(b) - v * b.tanh();
        let clipped = if self.t.adaa { self.adaa.process(u, curve, anti) } else { curve(u) };
        let y = self.dc.process(clipped);
        let y = self.treble.process(self.mid.process(self.bass.process(y)));
        let wet = y * self.t.level;
        self.t.blend * x + (1.0 - self.t.blend) * wet
    }
}

fn render(t: Tone, input: &[f32]) -> Vec<f32> {
    let mut p = Preamp::new(t);
    input.iter().map(|&x| p.process(x)).collect()
}

fn sine(freq: f32, amp: f32) -> Vec<f32> {
    (0..TOTAL).map(|n| amp * (2.0 * PI * freq as f64 * n as f64 / RATE as f64).sin() as f32).collect()
}

/// The amplitude of one frequency in the analysis window, Hann-windowed (exact for 0.5 Hz bins).
fn amp_at(out: &[f32], freq: f32) -> f64 {
    let (mut re, mut im, mut wsum) = (0.0f64, 0.0f64, 0.0f64);
    for n in 0..WINDOW {
        let w = 0.5 - 0.5 * (2.0 * PI * n as f64 / WINDOW as f64).cos();
        let x = out[SETTLE + n] as f64 * w;
        let phase = 2.0 * PI * freq as f64 * (SETTLE + n) as f64 / RATE as f64;
        re += x * phase.cos();
        im -= x * phase.sin();
        wsum += w;
    }
    2.0 * (re * re + im * im).sqrt() / wsum
}

fn db(a: f64) -> f64 {
    20.0 * a.max(1e-12).log10()
}

#[test]
fn harmonics_by_drive() {
    let input = sine(41.0, 0.15);
    println!("\nE1 41.0 Hz at 0.15, flat EQ, blend 0 (dB re fundamental)");
    println!("drive | H2     H3     H4     H5");
    for drive in [0.2, 0.5, 0.8] {
        let out = render(Tone { drive, ..Tone::default() }, &input);
        let f1 = amp_at(&out, 41.0);
        let h: Vec<f64> = (2..=5).map(|k| db(amp_at(&out, 41.0 * k as f32) / f1)).collect();
        println!("{drive:.1}   | {:6.1} {:6.1} {:6.1} {:6.1}", h[0], h[1], h[2], h[3]);
        assert!(f1 > 0.0 && out.iter().all(|v| v.is_finite()));
    }
}

#[test]
fn low_end_retention_on_b1_and_e1() {
    println!("\nFundamental gain re input 0.1, flat EQ (dB). Adaptive low cut off vs on.");
    println!("note  adaptive drive | gain");
    for (name, f) in [("E1", 41.0f32), ("B1", 61.5)] {
        let input = sine(f, 0.1);
        for adaptive in [false, true] {
            for drive in [0.0, 0.5, 1.0] {
                let out = render(Tone { drive, adaptive, ..Tone::default() }, &input);
                let g = db(amp_at(&out, f) / 0.1);
                println!("{name}    {:5}    {drive:.1}  | {g:6.2}", adaptive);
                assert!(g.is_finite());
            }
        }
    }
}

#[test]
fn mid_sweep_moves_the_peak() {
    println!("\nMid peak at +9 dB, Q 1.0, sweep setting vs found peak (Hz):");
    for set in [250.0f32, 500.0, 1000.0, 1500.0] {
        let c = Coeffs::peaking(RATE, set, 1.0, 9.0);
        let mut best = (0.0f32, f32::MIN);
        let mut f = 100.0f32;
        while f <= 4000.0 {
            let m = c.magnitude_db(RATE, f);
            if m > best.1 {
                best = (f, m);
            }
            f *= 1.01;
        }
        println!("set {set:6.0} -> peak {:6.0} at {:.2} dB", best.0, best.1);
        assert!((best.0 / set).ln().abs() < 0.1, "peak {} did not track {}", best.0, set);
        assert!((best.1 - 9.0).abs() < 0.5);
    }
}

#[test]
fn aliasing_with_and_without_adaa() {
    let input = sine(7_300.0, 0.3);
    println!("\n7.3 kHz at 0.3, drive 0.8, folded harmonics (dBc re the 7.3 kHz output)");
    println!("anti-alias | H4 folded to 18.8k | H5 folded to 11.5k | H6 folded to 4.2k");
    for adaa in [false, true] {
        let out = render(Tone { drive: 0.8, adaa, ..Tone::default() }, &input);
        let f1 = amp_at(&out, 7_300.0);
        let a4 = db(amp_at(&out, 18_800.0) / f1);
        let a5 = db(amp_at(&out, 11_500.0) / f1);
        let a6 = db(amp_at(&out, 4_200.0) / f1);
        println!("{:10} | {a4:18.1} | {a5:18.1} | {a6:16.1}", adaa);
        assert!(out.iter().all(|v| v.is_finite()));
    }
}

#[test]
fn blend_one_is_the_dry_input_and_extremes_stay_finite() {
    let input = sine(61.5, 0.5);
    let dry = render(Tone { drive: 1.0, blend: 1.0, ..Tone::default() }, &input);
    assert!(dry.iter().zip(&input).all(|(a, b)| a == b), "blend 1 must return the input exactly");

    let extreme = Tone { drive: 1.0, bass_db: 12.0, mid_db: 12.0, mid_hz: 250.0, treble_db: 12.0, level: 1.0, ..Tone::default() };
    let noisy: Vec<f32> = (0..TOTAL).map(|n| if n % 7 == 0 { 1.0 } else { -0.8 }).collect();
    let out = render(extreme, &noisy);
    assert!(out.iter().all(|v| v.is_finite()));
}
