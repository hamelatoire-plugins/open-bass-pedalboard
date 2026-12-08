//! Research prototypes for the amp drive (ADR 0035). Test-only: nothing here is wired into the
//! plugin. Every variant is a mono chain at 48 kHz that starts from today's `Overdrive` clipper and
//! changes one thing, so the measurements compare like with like. Run the measurements with
//! `cargo test --lib amp_research -- --nocapture`, and the WAV renders with
//! `RENDER_DIR=<folder> cargo test --release --lib amp_research::render_wavs -- --ignored`.

use crate::analogue::{ln_cosh, Adaa};
use crate::dsp::{Biquad, Coeffs};
use crate::pedals::{drive_gain, DRIVE_BIAS};
use std::f64::consts::{SQRT_2, TAU};

const SR: f32 = 48_000.0;

/// Today's clipper: a `tanh` with bias `b`, shifted so that 0 maps to 0.
fn clip(x: f32, b: f32) -> f32 {
    (x + b).tanh() - b.tanh()
}

/// An antiderivative of `clip` that is 0 at 0 (ADAA), for the same bias.
fn clip_anti(x: f32, b: f32) -> f32 {
    ln_cosh(x + b) - ln_cosh(b) - x * b.tanh()
}

/// The stand-in for the speaker after the clipper: `Overdrive`'s DC block and 6 kHz low-pass.
struct Post {
    dc: Biquad,
    cab: Option<Biquad>,
}

impl Post {
    fn new(cab: bool) -> Self {
        Self {
            dc: Biquad::new(Coeffs::highpass(SR, 30.0, 0.707)),
            cab: cab.then(|| Biquad::new(Coeffs::lowpass(SR, 6_000.0, 0.707))),
        }
    }

    fn run(&mut self, x: f32) -> f32 {
        let y = self.dc.process(x);
        match &mut self.cab {
            Some(c) => c.process(y),
            None => y,
        }
    }
}

/// One mono amp chain.
pub trait Amp {
    fn sample(&mut self, x: f32) -> f32;
}

fn run(a: &mut dyn Amp, x: &[f32]) -> Vec<f32> {
    x.iter().map(|&v| a.sample(v)).collect()
}

// ------------------------------------------------------------------ the variants

/// `Overdrive` as it is: gain, biased `tanh` (with ADAA, or naive as a reference), DC block and
/// the cab low-pass. The tone stack is left out, flat, because it is linear and not under test.
struct Baseline {
    gain: f32,
    adaa: Option<Adaa>,
    post: Post,
}

impl Baseline {
    fn new(drive: f32, cab: bool, adaa: bool) -> Self {
        Self {
            gain: drive_gain(drive),
            adaa: adaa.then(Adaa::default),
            post: Post::new(cab),
        }
    }
}

impl Amp for Baseline {
    fn sample(&mut self, x: f32) -> f32 {
        let u = x * self.gain;
        let c = match &mut self.adaa {
            Some(a) => a.process(u, |v| clip(v, DRIVE_BIAS), |v| clip_anti(v, DRIVE_BIAS)),
            None => clip(u, DRIVE_BIAS),
        };
        self.post.run(c)
    }
}

/// Idea 1: a pre-clip tilt. The clipper sees 6 dB less bass (low shelf at 200 Hz), so the lows
/// that fold into intermodulation are driven less; a matching shelf after it puts the tone back.
const TILT_DB: f32 = 6.0;
const TILT_HZ: f32 = 200.0;

struct Tilt {
    gain: f32,
    adaa: Adaa,
    pre: Biquad,
    unpre: Biquad,
    post: Post,
}

impl Tilt {
    fn new(drive: f32, cab: bool) -> Self {
        Self {
            gain: drive_gain(drive),
            adaa: Adaa::default(),
            pre: Biquad::new(Coeffs::low_shelf(SR, TILT_HZ, -TILT_DB)),
            unpre: Biquad::new(Coeffs::low_shelf(SR, TILT_HZ, TILT_DB)),
            post: Post::new(cab),
        }
    }
}

impl Amp for Tilt {
    fn sample(&mut self, x: f32) -> f32 {
        let u = self.pre.process(x) * self.gain;
        let c = self
            .adaa
            .process(u, |v| clip(v, DRIVE_BIAS), |v| clip_anti(v, DRIVE_BIAS));
        self.unpre.process(self.post.run(c))
    }
}

/// Idea 2: a dynamic bias and sag. The clipper's bias rises with the input's envelope (grid
/// conduction and a bias shift), and the gain falls with it (the supply sags under a hard note).
/// Both recover over ~150 ms, so a hard pluck blooms as it decays.
const SAG: f32 = 2.0;
const BIAS_RISE: f32 = 0.5;

struct Dynamic {
    gain: f32,
    adaa: Option<Adaa>,
    post: Post,
    env: f32,
    att: f32,
    rel: f32,
    sag: f32,
    rise: f32,
}

impl Dynamic {
    fn new(drive: f32, cab: bool, sag: f32, rise: f32, adaa: bool) -> Self {
        Self {
            gain: drive_gain(drive),
            adaa: adaa.then(Adaa::default),
            post: Post::new(cab),
            env: 0.0,
            att: (-1.0 / (SR * 0.003)).exp(),
            rel: (-1.0 / (SR * 0.15)).exp(),
            sag,
            rise,
        }
    }
}

impl Amp for Dynamic {
    fn sample(&mut self, x: f32) -> f32 {
        let a = x.abs();
        let k = if a > self.env { self.att } else { self.rel };
        self.env = k * self.env + (1.0 - k) * a;
        let g = self.gain / (1.0 + self.sag * self.env);
        // A bias of `b` is the same as an input offset `d` through the fixed clipper:
        // tanh(x + b) - tanh(b) = clip(x + d) - clip(d), with b = DRIVE_BIAS + d. Writing it this
        // way keeps ADAA exact while the bias moves (ADAA on a moving bias leaks a dx-scaled term).
        let d = self.rise * self.env;
        let u = x * g + d;
        let c = match &mut self.adaa {
            Some(ad) => ad.process(u, |v| clip(v, DRIVE_BIAS), |v| clip_anti(v, DRIVE_BIAS)),
            None => clip(u, DRIVE_BIAS),
        };
        self.post.run(c - clip(d, DRIVE_BIAS))
    }
}

/// Idea 3: two clipping stages with a DC block and a 4.5 kHz low-pass between them, as a real
/// preamp has. The second stage never sees the first stage's top harmonics, so less fizz.
struct Interstage {
    g: f32,
    adaa1: Adaa,
    adaa2: Adaa,
    dc: Biquad,
    lp: Biquad,
    post: Post,
}

impl Interstage {
    fn new(drive: f32, cab: bool) -> Self {
        Self {
            g: drive_gain(drive).sqrt(),
            adaa1: Adaa::default(),
            adaa2: Adaa::default(),
            dc: Biquad::new(Coeffs::highpass(SR, 30.0, 0.707)),
            lp: Biquad::new(Coeffs::lowpass(SR, 4_500.0, 0.707)),
            post: Post::new(cab),
        }
    }
}

impl Amp for Interstage {
    fn sample(&mut self, x: f32) -> f32 {
        let c1 = self.adaa1.process(
            x * self.g,
            |v| clip(v, DRIVE_BIAS),
            |v| clip_anti(v, DRIVE_BIAS),
        );
        let s = self.lp.process(self.dc.process(c1));
        let c2 = self.adaa2.process(
            s * self.g,
            |v| clip(v, DRIVE_BIAS),
            |v| clip_anti(v, DRIVE_BIAS),
        );
        self.post.run(c2)
    }
}

const NAMES: [&str; 7] = [
    "baseline",
    "naive",
    "tilt",
    "bias_only",
    "dynamic",
    "dynamic_naive",
    "interstage",
];

fn make(name: &str, drive: f32, cab: bool) -> Box<dyn Amp> {
    match name {
        "baseline" => Box::new(Baseline::new(drive, cab, true)),
        "naive" => Box::new(Baseline::new(drive, cab, false)),
        "tilt" => Box::new(Tilt::new(drive, cab)),
        "bias_only" => Box::new(Dynamic::new(drive, cab, 0.0, BIAS_RISE, true)),
        "dynamic" => Box::new(Dynamic::new(drive, cab, SAG, BIAS_RISE, true)),
        "dynamic_naive" => Box::new(Dynamic::new(drive, cab, SAG, BIAS_RISE, false)),
        "interstage" => Box::new(Interstage::new(drive, cab)),
        _ => unreachable!("{name}"),
    }
}

// ------------------------------------------------------------------ measurements

fn db(a: f64) -> f64 {
    20.0 * a.max(1e-12).log10()
}

/// The amplitude of one frequency in `x`, by a single DFT bin (exact for whole-Hz tones over 1 s).
fn bin_amp(x: &[f32], hz: f64) -> f64 {
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (i, &v) in x.iter().enumerate() {
        let p = TAU * hz * i as f64 / SR as f64;
        re += v as f64 * p.cos();
        im -= v as f64 * p.sin();
    }
    2.0 * (re * re + im * im).sqrt() / x.len() as f64
}

fn sine(hz: f64, amp: f32, seconds: f64) -> Vec<f32> {
    let n = (seconds * SR as f64) as usize;
    (0..n)
        .map(|i| (amp as f64 * (TAU * hz * i as f64 / SR as f64).sin()) as f32)
        .collect()
}

/// Energy above 3 kHz (2nd-order high-pass, so the 55 Hz fundamental leaks at about -69 dB),
/// as dB relative to the fundamental's amplitude `fund`.
fn fizz_dbc(x: &[f32], fund: f64) -> f64 {
    let mut hp = Biquad::new(Coeffs::highpass(SR, 3_000.0, 0.707));
    let ms: f64 = x
        .iter()
        .map(|&v| {
            let y = hp.process(v) as f64;
            y * y
        })
        .sum::<f64>()
        / x.len() as f64;
    db(ms.sqrt() * SQRT_2 / fund)
}

/// Harmonic levels at 55 Hz, in dB relative to the fundamental.
#[test]
fn harmonics_and_fizz_at_three_levels() {
    eprintln!("\n-- 55 Hz sine, drive 0.7: harmonics and fizz, dBc re the fundamental");
    eprintln!(
        "{:>6} {:<12} {:>7} {:>7} {:>7} {:>8}",
        "in", "variant", "H2", "H3", "H4", "fizz>3k"
    );
    for amp in [0.03f32, 0.1, 0.3] {
        let x = sine(55.0, amp, 1.0);
        for name in NAMES {
            let mut a = make(name, 0.7, true);
            let y = run(&mut *a, &x);
            assert!(y.iter().all(|v| v.is_finite()));
            let f = bin_amp(&y, 55.0);
            eprintln!(
                "{:>6.2} {:<12} {:>7.1} {:>7.1} {:>7.1} {:>8.1}",
                amp,
                name,
                db(bin_amp(&y, 110.0) / f),
                db(bin_amp(&y, 165.0) / f),
                db(bin_amp(&y, 220.0) / f),
                fizz_dbc(&y, f),
            );
        }
    }
}

/// Two notes a fifth-ish apart (55 and 82 Hz): the products that land on the low strings.
#[test]
fn intermodulation_on_a_two_note_interval() {
    let (f1, f2) = (55.0f64, 82.0f64);
    let n = SR as usize;
    let x: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f64 / SR as f64;
            (0.15 * (TAU * f1 * t).sin() + 0.15 * (TAU * f2 * t).sin()) as f32
        })
        .collect();
    eprintln!(
        "\n-- 55 + 82 Hz, 0.15 each, drive 0.7: intermodulation, dBc re the mean of the two tones"
    );
    eprintln!(
        "{:<12} {:>8} {:>8} {:>8} {:>8} {:>10}",
        "variant", "27 Hz", "28 Hz", "109 Hz", "137 Hz", "low IM sum"
    );
    for name in NAMES {
        let mut a = make(name, 0.7, true);
        let y = run(&mut *a, &x);
        let fund = 0.5 * (bin_amp(&y, f1) + bin_amp(&y, f2));
        let im = [27.0, 28.0, 109.0, 137.0].map(|hz| bin_amp(&y, hz));
        let low_sum = (im[0] * im[0] + im[1] * im[1]).sqrt();
        eprintln!(
            "{:<12} {:>8.1} {:>8.1} {:>8.1} {:>8.1} {:>10.1}",
            name,
            db(im[0] / fund),
            db(im[1] / fund),
            db(im[2] / fund),
            db(im[3] / fund),
            db(low_sum / fund),
        );
    }
}

/// A hard pluck at 55 Hz (instant attack, 0.6 s decay): the level over time, and each variant's
/// difference from the baseline, which is the bloom.
fn pluck() -> Vec<f32> {
    (0..SR as usize)
        .map(|i| {
            let t = i as f64 / SR as f64;
            (0.35 * (TAU * 55.0 * t).sin() * (-t / 0.6).exp()) as f32
        })
        .collect()
}

/// RMS level in dB over a 20 ms window starting at `t0_ms`.
fn window_db(y: &[f32], t0_ms: f64) -> f64 {
    let a = (t0_ms / 1000.0 * SR as f64) as usize;
    let b = a + (0.02 * SR as f64) as usize;
    let ms = y[a..b].iter().map(|&v| (v * v) as f64).sum::<f64>() / (b - a) as f64;
    db(ms.sqrt())
}

#[test]
fn pluck_bloom_against_the_baseline() {
    let x = pluck();
    let times = [0.0, 20.0, 50.0, 100.0, 200.0, 400.0];
    for drive in [0.3f32, 0.7] {
        eprintln!("\n-- hard pluck at 55 Hz, drive {drive}: 20 ms RMS dB, then difference from the baseline");
        eprint!("{:<14}", "variant");
        for t in times {
            eprint!(" {:>7}", format!("{t}ms"));
        }
        eprintln!();
        let mut base = make("baseline", drive, true);
        let b = run(&mut *base, &x);
        let base_levels: Vec<f64> = times.iter().map(|&t| window_db(&b, t)).collect();
        for name in NAMES {
            let mut a = make(name, drive, true);
            let y = run(&mut *a, &x);
            assert!(y.iter().all(|v| v.is_finite()));
            eprint!("{:<14}", name);
            for (i, &t) in times.iter().enumerate() {
                eprint!(" {:>+7.1}", window_db(&y, t) - base_levels[i]);
            }
            eprintln!();
        }
    }
}

/// A 7.3 kHz sine clipped hard: its 4th harmonic folds back to 18.8 kHz (see `analogue`). The cab
/// is left out so the clipper alone is measured, as ADR 0025 did. Two numbers: the fold-back
/// against the variant's own fundamental (which a low-pass or a sag can shrink, inflating it),
/// and against the baseline's fundamental, which is the level that matters to the ear.
#[test]
fn aliasing_against_today() {
    eprintln!("\n-- 7.3 kHz at drive 1 (no cab): fold-back at 18.8 kHz");
    let x = sine(7_300.0, 0.5, 1.0);
    for cab in [false, true] {
        let mut base = make("baseline", 1.0, cab);
        let base_fund = bin_amp(&run(&mut *base, &x), 7_300.0);
        eprintln!(
            "\n   cab {}: fold-back at 18.8 kHz",
            if cab { "on" } else { "off" }
        );
        eprintln!(
            "{:<14} {:>12} {:>14} {:>12}",
            "variant", "dBc own fund", "dBc base fund", "fund dB vs base"
        );
        for name in NAMES {
            let mut a = make(name, 1.0, cab);
            let y = run(&mut *a, &x);
            assert!(y.iter().all(|v| v.is_finite()), "{name}");
            let fund = bin_amp(&y, 7_300.0);
            eprintln!(
                "{:<14} {:>12.1} {:>14.1} {:>12.1}",
                name,
                db(bin_amp(&y, 18_800.0) / fund),
                db(bin_amp(&y, 18_800.0) / base_fund),
                db(fund / base_fund),
            );
        }
    }
}

/// With nothing driven, the pre-clip tilt and its matching shelf must cancel: the tilt variant's
/// response should equal the baseline's across the bass and the presence range.
#[test]
fn tilt_and_its_matching_shelf_cancel_when_linear() {
    eprintln!("\n-- small-signal shape, tilt minus baseline (dB), drive 0:");
    let mut worst: f64 = 0.0;
    for hz in [55.0f64, 110.0, 200.0, 440.0, 1_000.0, 5_000.0] {
        let x = sine(hz, 0.001, 1.0);
        let mut t = make("tilt", 0.0, true);
        let mut b = make("baseline", 0.0, true);
        let yt = run(&mut *t, &x);
        let yb = run(&mut *b, &x);
        let d = db(bin_amp(&yt, hz) / bin_amp(&yb, hz));
        eprintln!("{hz:>7} Hz  {d:+.2}");
        worst = worst.max(d.abs());
    }
    assert!(worst < 0.5, "{worst}");
}

#[test]
fn every_variant_stays_finite_when_hard_driven() {
    let x = sine(40.0, 1.0, 0.5);
    eprintln!("\n-- hard drive (1.0, 40 Hz at 1.0): finite samples and peak");
    for name in NAMES {
        let mut a = make(name, 1.0, true);
        let y = run(&mut *a, &x);
        let peak = y.iter().fold(0.0f32, |m, v| {
            if v.is_finite() {
                m.max(v.abs())
            } else {
                f32::INFINITY
            }
        });
        eprintln!("{:<14} peak {:.3}", name, peak);
        assert!(peak.is_finite(), "{name}");
    }
}

// ------------------------------------------------------------------ listening renders

fn write_wav(path: &std::path::Path, x: &[f32], sr: u32) {
    let mut out = Vec::with_capacity(44 + x.len() * 4);
    let data = (x.len() * 4) as u32;
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&3u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&sr.to_le_bytes());
    out.extend_from_slice(&(sr * 4).to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for v in x {
        out.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(path, out).unwrap();
}

/// Plucked notes, low E up, each 0.9 s, for the phrase render.
fn phrase() -> Vec<f32> {
    let n = (0.9 * SR as f64) as usize;
    let mut out = Vec::with_capacity(n * 6);
    for f in [41.2f64, 55.0, 82.4, 110.0, 164.8, 110.0] {
        for i in 0..n {
            let t = i as f64 / SR as f64;
            out.push((0.35 * (TAU * f * t).sin() * (-t / 0.5).exp()) as f32);
        }
    }
    out
}

/// Writes before (baseline) and after (each idea) WAVs for listening. Not committed.
#[test]
#[ignore]
fn render_wavs() {
    let Ok(dir) = std::env::var("RENDER_DIR") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let p = phrase();
    let k = pluck();
    write_wav(&dir.join("dry_phrase.wav"), &p, 48_000);
    write_wav(&dir.join("dry_pluck.wav"), &k, 48_000);
    for name in NAMES {
        let mut a = make(name, 0.7, true);
        write_wav(
            &dir.join(format!("{name}_phrase.wav")),
            &run(&mut *a, &p),
            48_000,
        );
        let mut a = make(name, 0.7, true);
        write_wav(
            &dir.join(format!("{name}_pluck.wav")),
            &run(&mut *a, &k),
            48_000,
        );
    }
}
