//! Test-only overdrive prototypes for ADR 0072. Nothing here is built into the plugin: the module
//! is compiled for tests only, and it allocates freely because it never runs in a host.
//!
//! The `#[ignore]`d `measure` test prints the tables the ADR quotes. Run it in release, since it
//! takes a DFT over every 0.5 Hz bin from 0.5 to 250 Hz:
//! `cargo test --release --lib overdrive_research -- --ignored --nocapture`

use crate::analogue::{ln_cosh, Adaa};
use crate::dsp::{Biquad, Coeffs};
use crate::pedals::{drive_antiderivative, drive_curve, drive_gain};
use std::f64::consts::TAU;

const SR: f32 = 48_000.0;
/// Half a second of warm-up, then a 2 s analysis window. Every measured frequency is a whole
/// number of cycles in the window (multiples of 0.5 Hz), so the DFT bins are exact.
const WARM: usize = 24_000;
const WIN: usize = 96_000;
const N: usize = WARM + WIN;
/// The output level of every variant, as the amp drive's (`level_db` 0 times 0.7).
const OUT_LEVEL: f32 = 0.7;
/// The same speaker-like low-pass as the amp drive (ADR 0016).
const CAB_HZ: f32 = 6_000.0;
/// The op-amp variant's gain path rises above this (the classic mid hump).
const HUMP_HZ: f32 = 720.0;
/// The crossover variant's split (Linkwitz-Riley 4th order each side).
const XOVER_HZ: f32 = 150.0;
/// The bias of the FET-style curve: a fixed offset that makes it lopsided (even harmonics).
const FET_BIAS: f32 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    /// The amp drive's clipper as built (ADR 0016, ADR 0025 anti-aliasing).
    Baseline,
    /// Op-amp gain stage: the gain path is high-passed at 720 Hz, so lows pass near unity and
    /// the mids are driven hard, into a symmetric diode-like `tanh` clipper.
    OpAmpMidHump,
    /// Mild clipper, mixed 50/50 with the dry signal.
    Transparent,
    /// JFET-style algebraic clipper with a bias: gentler knee, lopsided, so it adds even harmonics.
    FetBiased,
    /// Dry Linkwitz-Riley low band below 150 Hz; only the highs go into the clipper.
    LowCrossover,
}

pub const ALL: [Variant; 5] = [
    Variant::Baseline,
    Variant::OpAmpMidHump,
    Variant::Transparent,
    Variant::FetBiased,
    Variant::LowCrossover,
];

pub fn name(v: Variant) -> &'static str {
    match v {
        Variant::Baseline => "baseline",
        Variant::OpAmpMidHump => "opamp_hump",
        Variant::Transparent => "transparent",
        Variant::FetBiased => "fet_biased",
        Variant::LowCrossover => "xover_low",
    }
}

fn fet_g(u: f32) -> f32 {
    u / (1.0 + u * u).sqrt()
}

/// `fet_g` shifted by the bias, and zero at 0.
fn fet_curve(x: f32) -> f32 {
    fet_g(x + FET_BIAS) - fet_g(FET_BIAS)
}

/// An antiderivative of `fet_curve`, zero at 0 (for ADAA). `d/du sqrt(1+u²) = fet_g(u)`.
fn fet_anti(x: f32) -> f32 {
    (1.0 + (x + FET_BIAS).powi(2)).sqrt() - (1.0 + FET_BIAS * FET_BIAS).sqrt() - x * fet_g(FET_BIAS)
}

pub struct Prototype {
    variant: Variant,
    gain: f32,
    adaa: Adaa,
    /// 30 Hz high-pass after the clipper, as the amp drive's.
    dc: Biquad,
    cab: Biquad,
    hump: Biquad,
    lo: [Biquad; 2],
    hi: [Biquad; 2],
}

impl Prototype {
    pub fn new(variant: Variant, drive: f32) -> Self {
        let gain = match variant {
            Variant::Transparent => 1.0 + 9.0 * drive,
            _ => drive_gain(drive),
        };
        let lp = Coeffs::lowpass(SR, XOVER_HZ, 0.707);
        let hp = Coeffs::highpass(SR, XOVER_HZ, 0.707);
        Self {
            variant,
            gain,
            adaa: Adaa::default(),
            dc: Biquad::new(Coeffs::highpass(SR, 30.0, 0.707)),
            cab: Biquad::new(Coeffs::lowpass(SR, CAB_HZ, 0.707)),
            hump: Biquad::new(Coeffs::highpass(SR, HUMP_HZ, 0.707)),
            lo: [Biquad::new(lp), Biquad::new(lp)],
            hi: [Biquad::new(hp), Biquad::new(hp)],
        }
    }

    fn shape(&mut self, c: f32) -> f32 {
        self.cab.process(self.dc.process(c))
    }

    pub fn process(&mut self, x: f32) -> f32 {
        let s = match self.variant {
            Variant::Baseline => {
                let c = self.adaa.process(x * self.gain, drive_curve, drive_antiderivative);
                self.shape(c)
            }
            Variant::OpAmpMidHump => {
                let u = x + self.gain * self.hump.process(x);
                let c = self.adaa.process(u, f32::tanh, ln_cosh);
                self.shape(c)
            }
            Variant::Transparent => {
                let c = self.adaa.process(x * self.gain, f32::tanh, ln_cosh);
                0.5 * self.shape(c) + 0.5 * x
            }
            Variant::FetBiased => {
                let c = self.adaa.process(x * self.gain, fet_curve, fet_anti);
                self.shape(c)
            }
            Variant::LowCrossover => {
                let l0 = self.lo[0].process(x);
                let lo = self.lo[1].process(l0);
                let h0 = self.hi[0].process(x);
                let hi = self.hi[1].process(h0);
                let c = self.adaa.process(hi * self.gain, drive_curve, drive_antiderivative);
                lo + self.shape(c)
            }
        };
        OUT_LEVEL * s
    }
}

fn render(v: Variant, drive: f32, input: &[f32]) -> Vec<f32> {
    let mut p = Prototype::new(v, drive);
    input.iter().map(|&x| p.process(x)).collect()
}

/// Sum of sines given as (amplitude, Hz). The phase is reduced in f64 before the sine, so the
/// tones stay exact over the 2.5 s render.
fn sine(parts: &[(f32, f64)]) -> Vec<f32> {
    (0..N)
        .map(|i| {
            parts
                .iter()
                .map(|&(a, f)| {
                    let ph = (f * i as f64 / SR as f64).fract() * TAU;
                    a * ph.sin() as f32
                })
                .sum()
        })
        .collect()
}

/// The amplitude of one exact frequency in `x` (a whole number of cycles), by a single DFT bin.
fn bin(x: &[f32], hz: f64) -> f64 {
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, &v) in x.iter().enumerate() {
        let ph = (hz * i as f64 / SR as f64).fract() * TAU;
        re += v as f64 * ph.cos();
        im -= v as f64 * ph.sin();
    }
    2.0 * (re * re + im * im).sqrt() / x.len() as f64
}

fn db(a: f64) -> f64 {
    20.0 * a.max(1e-12).log10()
}

/// The output's gain at `hz` for an input sine of `amp` at `hz`, in dB.
fn fund_gain_db(v: Variant, drive: f32, hz: f64, amp: f32) -> f64 {
    let out = render(v, drive, &sine(&[(amp, hz)]));
    db(bin(&out[WARM..], hz) / amp as f64)
}

#[test]
fn every_variant_stays_finite_and_bounded() {
    for v in ALL {
        for d in [0.0, 1.0] {
            let out = render(v, d, &sine(&[(1.0, 41.0), (1.0, 2_000.0)]));
            assert!(out.iter().all(|s| s.is_finite() && s.abs() < 2.0), "{} at drive {d}", name(v));
        }
    }
}

#[test]
fn the_crossover_keeps_a_low_e_at_the_dry_level() {
    // The low band is the dry signal at the output level: 0.7 (-3.1 dB), within 1 dB.
    let g = fund_gain_db(Variant::LowCrossover, 0.6, 41.0, 0.1);
    assert!((g - db(OUT_LEVEL as f64)).abs() < 1.0, "crossover low E gain {g:.2} dB");
}

/// The measurements the ADR quotes. Ignored by default; see the module docs for the command.
#[test]
#[ignore]
fn measure() {
    let drive = 0.6;

    println!("\n== harmonics: 41.0 Hz sine, drive {drive} (gain dB re input; H2..H5 dB re fundamental) ==");
    for amp in [0.1f32, 0.3] {
        println!("-- input {amp}");
        for v in ALL {
            let out = render(v, drive, &sine(&[(amp, 41.0)]));
            let w = &out[WARM..];
            let f1 = bin(w, 41.0);
            let hs: Vec<String> =
                (2..=5).map(|n| format!("H{n} {:6.1}", db(bin(w, 41.0 * n as f64) / f1))).collect();
            println!("{:<12} gain {:6.2}  {}", name(v), db(f1 / amp as f64), hs.join("  "));
        }
    }

    println!("\n== low-end retention: fundamental gain (dB re input) for a steady note at 0.1 ==");
    println!("{:<12} {:>12} {:>12} {:>12}", "variant", "E1 41.0 d0.2", "E1 41.0 d0.6", "B1 62.5 d0.6");
    for v in ALL {
        println!(
            "{:<12} {:>12.2} {:>12.2} {:>12.2}",
            name(v),
            fund_gain_db(v, 0.2, 41.0, 0.1),
            fund_gain_db(v, 0.6, 41.0, 0.1),
            fund_gain_db(v, 0.6, 62.5, 0.1),
        );
    }

    println!("\n== chord IMD: 41.0 + 62.5 + 83.5 Hz at 0.1 each, drive {drive} (dB re fundamentals' power) ==");
    let freqs = [41.0f64, 62.5, 83.5];
    let parts: Vec<(f32, f64)> = freqs.iter().map(|&f| (0.1f32, f)).collect();
    let is_partial = |hz: f64| (1..=5).any(|n| freqs.iter().any(|&f| (n as f64 * f - hz).abs() < 1e-6));
    println!("{:<12} {:>10} {:>10} {:>10}", "variant", "harm dB", "IM dB", "41 gain");
    for v in ALL {
        let out = render(v, drive, &sine(&parts));
        let w = &out[WARM..];
        let fund: f64 = freqs.iter().map(|&f| bin(w, f).powi(2)).sum();
        let (mut harm, mut im) = (0.0f64, 0.0f64);
        for k in 1..=500 {
            let hz = k as f64 * 0.5;
            if freqs.contains(&hz) {
                continue;
            }
            let p = bin(w, hz).powi(2);
            if is_partial(hz) {
                harm += p;
            } else {
                im += p;
            }
        }
        println!(
            "{:<12} {:>10.1} {:>10.1} {:>10.2}",
            name(v),
            10.0 * (harm / fund).log10(),
            10.0 * (im / fund).log10(),
            db(bin(w, 41.0) / 0.1),
        );
    }

    println!("\n== aliasing: 7.3 kHz sine at 0.3, drive {drive} (dBc re the 7.3 kHz output) ==");
    println!("{:<12} {:>10} {:>10} {:>10}", "variant", "26.1 kHz", "18.8 kHz", "11.5 kHz");
    for v in ALL {
        let out = render(v, drive, &sine(&[(0.3, 7_300.0)]));
        let w = &out[WARM..];
        let f = bin(w, 7_300.0);
        println!(
            "{:<12} {:>10.1} {:>10.1} {:>10.1}",
            name(v),
            db(bin(w, 26_100.0) / f),
            db(bin(w, 18_800.0) / f),
            db(bin(w, 11_500.0) / f),
        );
    }
}
