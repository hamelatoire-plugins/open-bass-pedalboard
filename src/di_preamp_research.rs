//! Test-only prototypes for a bass DI/preamp pedal (ADR 0055). Nothing here is in the plugin:
//! `lib.rs` registers this module under `#[cfg(test)]`, and the tests print the tables in ADR 0055
//! with `cargo test --lib di_preamp_research -- --nocapture`.
//!
//! The chain, in signal order: an optional high-pass before the clipper (the "tight" low cut),
//! the drive gain, a clipper (tanh with a bias, so an asymmetric clipper for the tube-style family),
//! a DC block, a 6 kHz low-pass standing in for a cabinet, then the four tone bands, and the clean
//! blend mixed back after the tone. The clean studio family skips the clipper.

use crate::dsp::{Biquad, Coeffs};
use crate::pedals::drive_gain;
use std::f64::consts::PI;

const SR: f32 = 48_000.0;

/// Which circuit family the prototype imitates, described generically.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Family {
    /// A transparent studio DI: no clipper at all, only the tone bands.
    Clean,
    /// A valve-style DI: an asymmetric clipper (a bias that gives even harmonics).
    Tube,
    /// A tight solid-state drive: a symmetric clipper, cut low before it.
    Tight,
}

impl Family {
    fn bias(self) -> f32 {
        match self {
            Family::Clean | Family::Tight => 0.0,
            Family::Tube => 0.3,
        }
    }
}

/// The controls the proposal would expose, as one struct.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Di {
    pub family: Family,
    /// Clean blend: 0 is all driven, 1 is all clean (the bass untouched).
    pub blend: f32,
    /// Drive, 0 to 1, through the shipped `drive_gain` curve.
    pub drive: f32,
    /// Low cut before the clipper in Hz; 0 is off.
    pub tight_hz: f32,
    /// Grunt: a low shelf at 100 Hz, in dB.
    pub grunt_db: f32,
    /// Mid: a peak at 500 Hz, or 800 Hz with the switch, in dB.
    pub mid_db: f32,
    pub mid_high: bool,
    /// Attack: a peak at 1.8 kHz, in dB.
    pub attack_db: f32,
    /// Presence: a high shelf at 3 kHz, in dB.
    pub presence_db: f32,
}

impl Di {
    pub fn flat(family: Family) -> Self {
        Di { family, blend: 0.0, drive: 0.5, tight_hz: 0.0, grunt_db: 0.0, mid_db: 0.0, mid_high: false, attack_db: 0.0, presence_db: 0.0 }
    }
}

/// One channel of the prototype.
pub struct DiChain {
    cfg: Di,
    pre: Biquad,
    dc: Biquad,
    cab: Biquad,
    grunt: Biquad,
    mid: Biquad,
    attack: Biquad,
    presence: Biquad,
}

impl DiChain {
    pub fn new(cfg: Di) -> Self {
        let mut c = Self {
            cfg,
            pre: Biquad::new(Coeffs::PASS),
            dc: Biquad::new(Coeffs::PASS),
            cab: Biquad::new(Coeffs::PASS),
            grunt: Biquad::new(Coeffs::PASS),
            mid: Biquad::new(Coeffs::PASS),
            attack: Biquad::new(Coeffs::PASS),
            presence: Biquad::new(Coeffs::PASS),
        };
        c.apply();
        c
    }

    fn apply(&mut self) {
        let c = self.cfg;
        self.pre.set(if c.tight_hz > 0.0 { Coeffs::highpass(SR, c.tight_hz, 0.707) } else { Coeffs::PASS });
        self.dc.set(Coeffs::highpass(SR, 25.0, 0.707));
        self.cab.set(Coeffs::lowpass(SR, 6_000.0, 0.707));
        self.grunt.set(Coeffs::low_shelf(SR, 100.0, c.grunt_db));
        self.mid.set(Coeffs::peaking(SR, if c.mid_high { 800.0 } else { 500.0 }, 0.9, c.mid_db));
        self.attack.set(Coeffs::peaking(SR, 1_800.0, 1.2, c.attack_db));
        self.presence.set(Coeffs::high_shelf(SR, 3_000.0, c.presence_db));
    }

    pub fn process(&mut self, x: f32) -> f32 {
        let c = self.cfg;
        let driven = if c.family == Family::Clean {
            x
        } else {
            let pre = self.pre.process(x);
            let bias = c.family.bias();
            let g = drive_gain(c.drive) * pre;
            let clipped = (g + bias).tanh() - bias.tanh();
            let blocked = self.dc.process(clipped);
            self.cab.process(blocked)
        };
        let mut y = self.grunt.process(driven);
        y = self.mid.process(y);
        y = self.attack.process(y);
        y = self.presence.process(y);
        if c.family == Family::Clean {
            y
        } else {
            (1.0 - c.blend) * y + c.blend * x
        }
    }

    /// The tone bands alone, as the magnitude response a control draws.
    pub fn tone_magnitude_db(cfg: Di, freq: f32) -> f32 {
        let mut total = 0.0;
        for c in [
            Coeffs::low_shelf(SR, 100.0, cfg.grunt_db),
            Coeffs::peaking(SR, if cfg.mid_high { 800.0 } else { 500.0 }, 0.9, cfg.mid_db),
            Coeffs::peaking(SR, 1_800.0, 1.2, cfg.attack_db),
            Coeffs::high_shelf(SR, 3_000.0, cfg.presence_db),
        ] {
            total += c.magnitude_db(SR, freq);
        }
        total
    }
}

/// Runs one configuration over an input.
fn run(cfg: Di, input: &[f32]) -> Vec<f32> {
    let mut chain = DiChain::new(cfg);
    input.iter().map(|&x| chain.process(x)).collect()
}

/// A sum of sines, `n` samples long.
fn sines(parts: &[(f32, f32)], n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| {
            parts
                .iter()
                .map(|&(f, a)| a * (2.0 * PI * f as f64 * i as f64 / SR as f64).sin() as f32)
                .sum()
        })
        .collect()
}

/// The amplitude of one frequency in a Hann-windowed block, by a single-bin DFT.
fn amp_at(y: &[f32], freq: f32) -> f32 {
    let n = y.len();
    let (mut re, mut im, mut wsum) = (0f64, 0f64, 0f64);
    for (i, &s) in y.iter().enumerate() {
        let w = 0.5 - 0.5 * (2.0 * PI * i as f64 / (n - 1) as f64).cos();
        let ph = 2.0 * PI * freq as f64 * i as f64 / SR as f64;
        re += s as f64 * w * ph.cos();
        im += s as f64 * w * ph.sin();
        wsum += w;
    }
    (2.0 * (re * re + im * im).sqrt() / wsum) as f32
}

/// The steady part of a two-second run: the first half second is discarded so the DC block settles.
const SETTLE: usize = 24_000;
const LEN: usize = 96_000;

fn steady(y: &[f32]) -> &[f32] {
    &y[SETTLE..]
}

/// Harmonics in dB relative to the fundamental, and the energy above 3 kHz (fizz) in dB.
fn harmonics(cfg: Di, f0: f32, amp: f32) -> (f32, f32, f32, f32) {
    let y = run(cfg, &sines(&[(f0, amp)], LEN));
    let y = steady(&y);
    let fund = amp_at(y, f0);
    let db = |a: f32| 20.0 * (a / fund).log10();
    let h2 = db(amp_at(y, 2.0 * f0));
    let h3 = db(amp_at(y, 3.0 * f0));
    let h4 = db(amp_at(y, 4.0 * f0));
    // Fizz: RMS above 3 kHz, from a 3 kHz high-pass, against the fundamental's RMS.
    let mut hp = Biquad::new(Coeffs::highpass(SR, 3_000.0, 0.707));
    let rms = (y.iter().map(|&s| hp.process(s) as f64).map(|v| v * v).sum::<f64>() / y.len() as f64).sqrt() as f32;
    let fizz = 20.0 * (rms / (fund / std::f32::consts::SQRT_2)).log10();
    (h2, h3, h4, fizz)
}

/// The low-end intermodulation of a 55 Hz and 82 Hz pair at 0.15 each, in dB relative to 0.15.
/// Returns (27, 28, 109, 137) Hz, and the sum of their power relative to the two fundamentals.
fn intermod(cfg: Di) -> (f32, f32, f32, f32, f32) {
    let a = 0.15;
    let y = run(cfg, &sines(&[(55.0, a), (82.0, a)], LEN));
    let y = steady(&y);
    let db = |v: f32| 20.0 * (v / a).max(1e-9).log10();
    let im = [amp_at(y, 27.0), amp_at(y, 28.0), amp_at(y, 109.0), amp_at(y, 137.0)];
    let fund = (amp_at(y, 55.0).powi(2) + amp_at(y, 82.0).powi(2)).sqrt();
    let sum_power = im.iter().map(|v| v * v).sum::<f32>().sqrt();
    (db(im[0]), db(im[1]), db(im[2]), db(im[3]), 20.0 * (sum_power / fund).log10())
}

#[test]
fn the_clean_studio_di_is_transparent() {
    // With every band flat, the clean family is the input, to a hundredth of a dB.
    let cfg = Di::flat(Family::Clean);
    for f in [55.0, 1_000.0, 6_000.0] {
        let y = run(cfg, &sines(&[(f, 0.1)], LEN));
        let db = 20.0 * (amp_at(steady(&y), f) / 0.1).log10();
        assert!(db.abs() < 0.01, "clean DI at {f} Hz is {db} dB off");
    }
}

#[test]
fn full_clean_blend_is_the_bass_untouched() {
    // Blend at 1 is the input itself, bit for bit, whatever the tone and drive settings.
    let cfg = Di { blend: 1.0, drive: 1.0, grunt_db: 12.0, mid_db: -12.0, presence_db: 9.0, tight_hz: 160.0, ..Di::flat(Family::Tube) };
    let input = sines(&[(55.0, 0.2), (220.0, 0.05)], 4_096);
    let out = run(cfg, &input);
    assert_eq!(out, input);
}

#[test]
fn the_tube_family_is_the_even_harmonic_one() {
    // An asymmetric clipper makes the second harmonic; a symmetric one makes the odd ones.
    let (tube_h2, tube_h3, _, _) = harmonics(Di { drive: 0.3, ..Di::flat(Family::Tube) }, 55.0, 0.15);
    let (tight_h2, tight_h3, _, _) = harmonics(Di { drive: 0.3, ..Di::flat(Family::Tight) }, 55.0, 0.15);
    assert!(tube_h2 > tight_h2 + 5.0, "tube H2 {tube_h2} vs tight H2 {tight_h2}");
    assert!(tight_h3 > tight_h2, "tight should be odd-dominated: H2 {tight_h2}, H3 {tight_h3}");
    assert!(tube_h3 < tight_h3 + 1.0);
}

#[test]
fn the_pre_clip_low_cut_reduces_the_low_intermodulation() {
    // The bass that reaches the clipper drives the intermodulation. Cutting it before the clipper
    // reduces the 109 Hz product and the low sum, while the 55 Hz fundamental still passes.
    // Absolute level of the 109 Hz product. Caveat (ADR 0055): the cut also lowers the fundamentals
    // linearly, so this drop is not all clipper; the table reports the raw levels only.
    let open = intermod(Di { drive: 0.7, ..Di::flat(Family::Tight) });
    let cut = intermod(Di { drive: 0.7, tight_hz: 120.0, ..Di::flat(Family::Tight) });
    assert!(cut.2 < open.2 - 3.0, "109 Hz product open {} dB, with the low cut {} dB", open.2, cut.2);
}

#[test]
fn the_mid_switch_moves_the_mid_band() {
    let off = Di { mid_db: 6.0, ..Di::flat(Family::Tight) };
    let high = Di { mid_db: 6.0, mid_high: true, ..Di::flat(Family::Tight) };
    // The 500 Hz peak's 6 dB becomes about 3.4 dB at 500 Hz once the 800 Hz switch moves the peak.
    assert!(DiChain::tone_magnitude_db(off, 500.0) > DiChain::tone_magnitude_db(high, 500.0) + 2.0);
    assert!(DiChain::tone_magnitude_db(high, 800.0) > DiChain::tone_magnitude_db(off, 800.0) + 2.0);
}

#[test]
fn every_control_at_its_extremes_stays_finite() {
    for family in [Family::Clean, Family::Tube, Family::Tight] {
        for tight in [0.0, 200.0] {
            let cfg = Di {
                family,
                blend: 0.0,
                drive: 1.0,
                tight_hz: tight,
                grunt_db: 12.0,
                mid_db: 12.0,
                mid_high: true,
                attack_db: 12.0,
                presence_db: 12.0,
            };
            let out = run(cfg, &sines(&[(27.0, 1.0), (1_000.0, 1.0)], 20_000));
            assert!(out.iter().all(|v| v.is_finite()), "{family:?} produced a non-finite sample");
        }
    }
}

/// The tables for ADR 0055. Printed, not asserted: run with `--nocapture`.
#[test]
fn research_table() {
    println!("\n## Harmonics at 55 Hz, input 0.15, flat tone, blend 0 (dB relative to the fundamental)");
    println!("| family | drive | H2 | H3 | H4 | fizz above 3 kHz |");
    println!("|---|---|---|---|---|---|");
    for family in [Family::Tube, Family::Tight] {
        for drive in [0.3, 0.7] {
            let (h2, h3, h4, fizz) = harmonics(Di { drive, ..Di::flat(family) }, 55.0, 0.15);
            println!("| {family:?} | {drive} | {h2:.1} | {h3:.1} | {h4:.1} | {fizz:.1} |");
        }
    }

    println!("\n## Low intermodulation, 55 + 82 Hz at 0.15 each, drive 0.7 (dB relative to 0.15)");
    println!("| variant | 27 Hz | 28 Hz | 109 Hz | 137 Hz | (raw levels) |");
    println!("|---|---|---|---|---|---|");
    for (name, cfg) in [
        ("tube, no low cut", Di { drive: 0.7, ..Di::flat(Family::Tube) }),
        ("tight, no low cut", Di { drive: 0.7, ..Di::flat(Family::Tight) }),
        ("tight, low cut 90 Hz", Di { drive: 0.7, tight_hz: 90.0, ..Di::flat(Family::Tight) }),
        ("tight, low cut 120 Hz", Di { drive: 0.7, tight_hz: 120.0, ..Di::flat(Family::Tight) }),
        ("tight, low cut 160 Hz", Di { drive: 0.7, tight_hz: 160.0, ..Di::flat(Family::Tight) }),
    ] {
        let (a, b, c, d, _) = intermod(cfg);
        println!("| {name} | {a:.1} | {b:.1} | {c:.1} | {d:.1} | |");
    }

    println!("\n## Tone bands: magnitude in dB at 55, 100, 250, 500, 800, 1.8k, 3k, 6k Hz");
    println!("| setting | 55 | 100 | 250 | 500 | 800 | 1.8k | 3k | 6k |");
    println!("|---|---|---|---|---|---|---|---|---|");
    let settings = [
        ("flat", Di::flat(Family::Clean)),
        ("grunt +6", Di { grunt_db: 6.0, ..Di::flat(Family::Clean) }),
        ("mid +6 at 500", Di { mid_db: 6.0, ..Di::flat(Family::Clean) }),
        ("mid +6 at 800 (switch)", Di { mid_db: 6.0, mid_high: true, ..Di::flat(Family::Clean) }),
        ("attack +6", Di { attack_db: 6.0, ..Di::flat(Family::Clean) }),
        ("presence +6", Di { presence_db: 6.0, ..Di::flat(Family::Clean) }),
    ];
    for (name, cfg) in settings {
        let m = |f: f32| DiChain::tone_magnitude_db(cfg, f);
        println!(
            "| {name} | {:.1} | {:.1} | {:.1} | {:.1} | {:.1} | {:.1} | {:.1} | {:.1} |",
            m(55.0), m(100.0), m(250.0), m(500.0), m(800.0), m(1_800.0), m(3_000.0), m(6_000.0)
        );
    }
}
