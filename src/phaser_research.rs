//! Research prototypes for the phaser (ADR 0033). Test-only: nothing here is wired into the
//! plugin, and `effects::Phaser` is untouched.
//!
//! Each prototype keeps the plugin's 120 Hz Linkwitz-Riley split and its mix law, so the
//! measurements compare like with like. The stages are first-order TPT all-passes, as in
//! `effects::Phaser`, with three extra knobs: unequal corner spacing, a saturating (JFET or
//! OTA-like) nonlinearity inside each stage, and a saturating feedback path. The feedback is
//! one sample late here (ADR 0003 explains why the plugin avoids that), so only the feedback
//! experiment uses it; the notch and distortion measurements run with feedback at zero.
//!
//! Run the report with `cargo test --lib phaser_research -- --nocapture`. Set
//! `PHASER_RENDER_DIR` to also write the before and after WAV renders.

use crate::dsp::{Biquad, Coeffs};
use crate::effects::{phaser_hz, Phaser, PhaserSettings, PHASER_CROSSOVER_HZ};
use crate::pedals::Frame;
use std::f32::consts::{PI, TAU};

const SR: f32 = 48_000.0;

#[derive(Clone, Copy, Debug)]
pub struct Cfg {
    pub stages: usize,
    /// Each stage's corner as a multiple of the swept corner (unequal spacing).
    pub spacing: [f32; 12],
    /// Saturation inside each stage: 0 is linear, larger is harder.
    pub drive: f32,
    /// Asymmetry of that saturation (even harmonics, as in a JFET); 0 is symmetric.
    pub bias: f32,
    /// Saturation of the feedback path: 0 is linear.
    pub fb_drive: f32,
    pub depth: f32,
    pub feedback: f32,
}

impl Cfg {
    pub fn linear(stages: usize) -> Self {
        Self { stages, spacing: [1.0; 12], drive: 0.0, bias: 0.0, fb_drive: 0.0, depth: 0.5, feedback: 0.0 }
    }
}

/// tanh-shaped saturation of a stage's input, normalised so its slope at zero is 1: a
/// prototype with `drive` 0 is the linear stage, and small signals stay near it.
fn sat(u: f32, k: f32, b: f32) -> f32 {
    if k == 0.0 {
        return u;
    }
    let tb = (k * b).tanh();
    ((k * (u + b)).tanh() - tb) / (k * (1.0 - tb * tb))
}

fn fb_sat(y: f32, k: f32) -> f32 {
    if k == 0.0 {
        y
    } else {
        (k * y).tanh() / k
    }
}

pub struct Run {
    cfg: Cfg,
    s: [f32; 12],
    last: f32,
    lows: [Biquad; 2],
    highs: [Biquad; 2],
}

impl Run {
    pub fn new(cfg: Cfg) -> Self {
        let lp = Biquad::new(Coeffs::lowpass(SR, PHASER_CROSSOVER_HZ, 0.707));
        let hp = Biquad::new(Coeffs::highpass(SR, PHASER_CROSSOVER_HZ, 0.707));
        Self { cfg, s: [0.0; 12], last: 0.0, lows: [lp, lp], highs: [hp, hp] }
    }

    /// One sample with the LFO at `lfo` (0 to 1) and the plugin's mix law (1 = notches complete).
    pub fn sample(&mut self, x: f32, lfo: f32, mix: f32) -> f32 {
        let c = self.cfg;
        let l0 = self.lows[0].process(x);
        let lows = self.lows[1].process(l0);
        let h0 = self.highs[0].process(x);
        let highs = self.highs[1].process(h0);
        let hz = phaser_hz(lfo, c.depth).min(SR * 0.4);
        let mut y = highs + fb_sat(self.last, c.fb_drive) * c.feedback;
        for i in 0..c.stages {
            let fc = (hz * c.spacing[i]).min(SR * 0.4);
            let g = (PI * fc / SR).tan();
            let gg = g / (1.0 + g);
            let v = gg * sat(y - self.s[i], c.drive, c.bias);
            let lp = v + self.s[i];
            self.s[i] = lp + v;
            y = 2.0 * lp - y;
        }
        self.last = y;
        lows + highs * (1.0 - 0.5 * mix) + y * 0.5 * mix
    }
}

/// Steady-state gain of a sine at `hz` and `amp`, measured at `at_hz` (correlation over 0.5 s
/// after 0.3 s of settling). At `at_hz` = `hz` this is the transfer gain; at a multiple it is
/// the harmonic the stage makes.
fn level(step: &mut dyn FnMut(f32) -> f32, hz: f32, amp: f32, at_hz: f32) -> f32 {
    let settle = (SR * 0.3) as usize;
    let meas = (SR * 0.5) as usize;
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for i in 0..settle + meas {
        let ph = TAU as f64 * hz as f64 * i as f64 / SR as f64;
        let y = step(amp * ph.sin() as f32) as f64;
        if i >= settle {
            let pm = TAU as f64 * at_hz as f64 * i as f64 / SR as f64;
            re += y * pm.cos();
            im += y * pm.sin();
        }
    }
    (2.0 * (re * re + im * im).sqrt() / (meas as f64 * amp as f64)) as f32
}

fn gain_at(step: &mut dyn FnMut(f32) -> f32, hz: f32, amp: f32) -> f32 {
    level(step, hz, amp, hz)
}

/// The log grid the measurements use: 24 points an octave, 40 Hz to 8 kHz.
fn grid() -> Vec<f32> {
    (0..=183).map(|k| 40.0 * 2f32.powf(k as f32 / 24.0)).collect()
}

/// The gain in dB at each grid frequency for a stateful sample step.
fn curve_db(step: &mut dyn FnMut(f32) -> f32, freqs: &[f32]) -> Vec<f32> {
    freqs.iter().map(|&f| 20.0 * gain_at(step, f, 0.1).max(1e-9).log10()).collect()
}

/// Notch frequencies: local minima at least 6 dB deep, refined by a parabola on the log grid.
fn notches(db: &[f32], freqs: &[f32]) -> Vec<f32> {
    let mut out = Vec::new();
    for i in 1..db.len() - 1 {
        let (a, b, c) = (db[i - 1], db[i], db[i + 1]);
        if b < a && b <= c && b < -6.0 {
            let delta = 0.5 * (a - c) / (a - 2.0 * b + c);
            out.push(freqs[i] * 2f32.powf(delta / 24.0));
        }
    }
    out
}

/// The `k`th harmonic the stage makes from a sine at `hz`, in dB relative to the fundamental.
fn harmonic_dbc(step: &mut dyn FnMut(f32) -> f32, hz: f32, amp: f32, k: u32) -> f32 {
    let fund = level(step, hz, amp, hz);
    let harm = level(step, hz, amp, hz * k as f32);
    20.0 * (harm.max(1e-9) / fund.max(1e-9)).log10()
}

fn variants() -> Vec<(&'static str, Cfg)> {
    let mut spread = Cfg::linear(4);
    spread.spacing[..4].copy_from_slice(&[0.8, 0.95, 1.05, 1.25]);
    let mut sym = Cfg::linear(4);
    sym.drive = 2.0;
    let mut asym = sym;
    asym.bias = 0.1;
    vec![
        ("linear_4", Cfg::linear(4)),
        ("linear_6", Cfg::linear(6)),
        ("linear_8", Cfg::linear(8)),
        ("linear_12", Cfg::linear(12)),
        ("unequal_4", spread),
        ("jfet_sym_4", sym),
        ("jfet_asym_4", asym),
    ]
}

#[test]
fn research_linear_prototype_matches_the_plugin() {
    let freqs = grid();
    let mut plugin = Phaser::new(SR);
    plugin.set(&PhaserSettings { on: true, rate_hz: 0.0, depth: 0.5, feedback: 0.0, mix: 1.0 });
    let mut step = |x: f32| {
        let mut f: Frame = [x, 0.0];
        plugin.process(&mut f, 1);
        f[0]
    };
    let plugin_db = curve_db(&mut step, &freqs);
    let mut run = Run::new(Cfg::linear(4));
    let mut step = |x: f32| run.sample(x, 0.5, 1.0);
    let proto_db = curve_db(&mut step, &freqs);
    let a = notches(&plugin_db, &freqs);
    let b = notches(&proto_db, &freqs);
    println!("plugin notches at LFO 0.5: {a:?}");
    println!("prototype notches at LFO 0.5: {b:?}");
    assert_eq!(a.len(), 2);
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(&b) {
        assert!((x / y - 1.0).abs() < 0.02, "{x} vs {y}");
    }
}

#[test]
fn research_report_notches_low_end_and_harmonics() {
    let freqs = grid();
    println!("variant       LFO   notches (Hz)                                  41.2Hz  82.4Hz  H2 -12dB  H3 -12dB  H2 -20dB  H3 -20dB (dBc, 165 Hz input)");
    for (name, cfg) in variants() {
        for &lfo in &[0.0f32, 0.5, 1.0] {
            let mut run = Run::new(cfg);
            let mut step = |x: f32| run.sample(x, lfo, 1.0);
            let db = curve_db(&mut step, &freqs);
            let n = notches(&db, &freqs);
            let mut run = Run::new(cfg);
            let mut step = |x: f32| run.sample(x, lfo, 1.0);
            let g41 = 20.0 * gain_at(&mut step, 41.2, 0.1).log10();
            let mut run = Run::new(cfg);
            let mut step = |x: f32| run.sample(x, lfo, 1.0);
            let g82 = 20.0 * gain_at(&mut step, 82.4, 0.1).log10();
            let mut h = [0.0f32; 4];
            for (j, &amp) in [0.25f32, 0.1].iter().enumerate() {
                let mut run = Run::new(cfg);
                let mut step = |x: f32| run.sample(x, lfo, 1.0);
                h[2 * j] = harmonic_dbc(&mut step, 165.0, amp, 2);
                let mut run = Run::new(cfg);
                let mut step = |x: f32| run.sample(x, lfo, 1.0);
                h[2 * j + 1] = harmonic_dbc(&mut step, 165.0, amp, 3);
            }
            let ns: Vec<String> = n.iter().map(|v| format!("{v:.0}")).collect();
            println!(
                "{name:12}  {lfo:.1}   {:42}  {g41:6.2}  {g82:6.2}  {:6.1}  {:6.1}  {:6.1}  {:6.1}",
                ns.join(", "),
                h[0],
                h[1],
                h[2],
                h[3]
            );
        }
    }
}

#[test]
fn research_crossover_ripple_at_120_hz() {
    // The plugin's wet path has no lows, so near 120 Hz the phase-shifted highs add to the
    // untouched lows. Gain in dB from 60 to 300 Hz at mix 1 shows how much that ripples.
    let freqs: Vec<f32> = (0..=40).map(|k| 60.0 * 2f32.powf(k as f32 / 12.0)).collect();
    for (name, cfg) in [("linear_4", Cfg::linear(4)), ("jfet_sym_4", variants()[5].1)] {
        for &lfo in &[0.0f32, 0.5, 1.0] {
            let mut run = Run::new(cfg);
            let mut step = |x: f32| run.sample(x, lfo, 1.0);
            let db = curve_db(&mut step, &freqs);
            let band: Vec<f32> = freqs.iter().zip(&db).filter(|(f, _)| **f >= 90.0 && **f <= 160.0).map(|(_, d)| *d).collect();
            let lo = band.iter().cloned().fold(f32::MAX, f32::min);
            let hi = band.iter().cloned().fold(f32::MIN, f32::max);
            println!("crossover {name:12} LFO {lfo:.1}: 90-160 Hz gain {lo:6.2} .. {hi:6.2} dB");
        }
    }
}

#[test]
fn research_feedback_saturation_tames_the_peaks() {
    let freqs = grid();
    let (lin, sat_cfg) = (variants()[0].1, variants()[0].1);
    let mut lin_fb = lin;
    lin_fb.feedback = 0.9;
    let mut sat_fb = sat_cfg;
    sat_fb.feedback = 0.9;
    sat_fb.fb_drive = 2.0;
    for (name, cfg) in [("linear fb 0.9", lin_fb), ("saturated fb 0.9", sat_fb)] {
        let mut run = Run::new(cfg);
        let mut step = |x: f32| run.sample(x, 0.5, 1.0);
        let db = curve_db(&mut step, &freqs);
        let peak = db.iter().cloned().fold(f32::MIN, f32::max);
        println!("{name}: highest gain on grid {peak:.1} dB");
    }
}

#[test]
fn research_cpu_cost() {
    // Milliseconds for 10 s of audio per variant. Run in release for meaningful numbers.
    let x: Vec<f32> = (0..480_000).map(|i| 0.25 * (TAU * 165.0 * i as f32 / SR).sin()).collect();
    for (name, cfg) in variants() {
        let mut run = Run::new(cfg);
        let t = std::time::Instant::now();
        let mut acc = 0.0f32;
        for (i, &s) in x.iter().enumerate() {
            acc += run.sample(s, 0.5 + 0.5 * (i as f32 * 0.0001).sin(), 0.5);
        }
        println!("cpu {name:12}: {:6.1} ms per 10 s (checksum {acc:.1})", t.elapsed().as_secs_f32() * 1000.0);
    }
}

fn write_wav(path: &std::path::Path, samples: &[f32]) {
    let data_len = samples.len() * 2;
    let mut b = Vec::with_capacity(44 + data_len);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&((36 + data_len) as u32).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&(SR as u32).to_le_bytes());
    b.extend_from_slice(&(SR as u32 * 2).to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(data_len as u32).to_le_bytes());
    for &s in samples {
        b.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    std::fs::write(path, b).unwrap();
}

/// A synthetic bass phrase: plucked notes (E1, E2, G1, A1, D1, D2) with a 1/h harmonic series.
fn bass_phrase(secs: f32) -> Vec<f32> {
    let notes = [41.2f32, 82.4, 49.0, 55.0, 36.7, 73.4];
    let note_len = (SR * 0.75) as usize;
    (0..(SR * secs) as usize)
        .map(|i| {
            let f = notes[(i / note_len) % notes.len()];
            let t = (i % note_len) as f32 / SR;
            let env = (-t * 3.0).exp();
            let mut s = 0.0;
            for h in 1..=10 {
                let fh = f * h as f32;
                if fh < SR * 0.45 {
                    s += (TAU * fh * t).sin() / h as f32;
                }
            }
            0.3 * env * s / 2.93
        })
        .collect()
}

#[test]
fn research_render_bass_before_and_after() {
    let Ok(dir) = std::env::var("PHASER_RENDER_DIR") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let input = bass_phrase(5.0);
    write_wav(&dir.join("00_dry.wav"), &input);

    // The plugin, as it stands, at the board's defaults for this comparison.
    let mut plugin = Phaser::new(SR);
    plugin.set(&PhaserSettings { on: true, rate_hz: 0.5, depth: 0.6, feedback: 0.3, mix: 0.5 });
    let out: Vec<f32> = input
        .iter()
        .map(|&x| {
            let mut f: Frame = [x, 0.0];
            plugin.process(&mut f, 1);
            f[0]
        })
        .collect();
    write_wav(&dir.join("01_plugin_now.wav"), &out);

    let mut proto = Vec::new();
    let mut sym = Cfg::linear(4);
    sym.drive = 2.0;
    let mut asym = sym;
    asym.bias = 0.1;
    let mut spread = Cfg::linear(4);
    spread.spacing[..4].copy_from_slice(&[0.8, 0.95, 1.05, 1.25]);
    let mut eight = Cfg::linear(8);
    eight.feedback = 0.3;
    for (name, mut cfg) in [("02_jfet_sym", sym), ("03_jfet_asym", asym), ("04_unequal", spread), ("05_eight_stage", eight)] {
        cfg.depth = 0.6;
        cfg.feedback = if cfg.feedback == 0.0 { 0.3 } else { cfg.feedback };
        let mut run = Run::new(cfg);
        let out: Vec<f32> = input
            .iter()
            .enumerate()
            .map(|(i, &x)| run.sample(x, 0.5 + 0.5 * (TAU * 0.5 * i as f32 / SR).sin(), 0.5))
            .collect();
        proto.push((name, out));
    }
    for (name, out) in &proto {
        write_wav(&dir.join(format!("{name}.wav")), out);
    }
    println!("renders written to {}", dir.display());
}
