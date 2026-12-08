//! Research prototype for the envelope filter (ADR 0031). Test-only: nothing here is wired into
//! the plugin, and `EnvelopeFilter` in `pedals.rs` is unchanged.
//!
//! Each variant is a mono per-sample filter built from the same parts as the plugin's
//! (`Svf`, the same sweep range, Sens mapping and Q compensation), so the variants differ one step
//! at a time. The baseline is `BASE`, read from `EnvelopeFilter::process`, and its cutoff mapping is
//! checked by `baseline_mapping_matches_the_plugin`.
//!
//! Run the report with `cargo test --lib envelope_research -- --ignored --nocapture`. Set
//! `ENV_RESEARCH_DIR` to write the before-and-after WAVs there (default: a folder under the system temp directory).

use crate::dsp::{flush, one_pole, Biquad, Coeffs, Svf};
use crate::pedals::{filter_q, FILTER_MAX_HZ, FILTER_MIN_HZ};

const SR: f32 = 48_000.0;
const F0: f32 = 41.2; // low E

/// One variant. The plugin's filter is `BASE`.
#[derive(Clone, Copy, Debug)]
struct Cfg {
    name: &'static str,
    /// Band-pass (Q-Tron BP style) instead of the low-pass.
    band: bool,
    /// Level of the input low-passed at `low_hz`, added to the wet path (clean-low blend).
    low_mix: f32,
    low_hz: f32,
    /// Drive of a tanh on the filter's output; 0 is linear.
    sat: f32,
    attack_ms: f32,
    decay_ms: f32,
    /// Sens as the plugin maps it: `sens = 2 + s * 40`.
    sens: f32,
    q: f32,
    dry: f32,
    fx: f32,
    min_hz: f32,
    max_hz: f32,
}

const BASE: Cfg = Cfg {
    name: "A plugin today",
    band: false,
    low_mix: 0.0,
    low_hz: 150.0,
    sat: 0.0,
    attack_ms: 4.0,
    decay_ms: 120.0,
    sens: 22.0,
    q: 4.3, // filter_q(0.4)
    dry: 0.2,
    fx: 0.8,
    min_hz: FILTER_MIN_HZ,
    max_hz: FILTER_MAX_HZ,
};

fn variants() -> Vec<Cfg> {
    let b = BASE;
    vec![
        b,
        Cfg {
            name: "B band-pass + 120 Hz clean low",
            band: true,
            low_mix: 0.5,
            low_hz: 120.0,
            ..b
        },
        Cfg {
            name: "C today + tanh on filter output (drive 3)",
            sat: 3.0,
            ..b
        },
        Cfg {
            name: "D today, 1 ms attack",
            attack_ms: 1.0,
            ..b
        },
    ]
}

/// Renders `input` through `cfg`; returns the output and the cutoff at each sample (Hz).
fn render(cfg: &Cfg, input: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let mut svf = Svf::default();
    let mut low = Biquad::new(Coeffs::lowpass(SR, cfg.low_hz, 0.707));
    let attack = one_pole(SR, cfg.attack_ms * 0.001);
    let release = one_pole(SR, cfg.decay_ms * 0.001);
    let comp = if cfg.band { 1.0 } else { 1.0 / cfg.q.sqrt().max(1.0) };
    let mut env = 0.0f32;
    let mut out = Vec::with_capacity(input.len());
    let mut cut = Vec::with_capacity(input.len());
    for &x in input {
        let peak = x.abs();
        let coeff = if peak > env { attack } else { release };
        env = flush(env + coeff * (peak - env));
        let e = (env * cfg.sens).min(1.0);
        let c = cfg.min_hz * (cfg.max_hz / cfg.min_hz).powf(e);
        let mut wet = if cfg.band {
            svf.bandpass(x, SR, c, cfg.q)
        } else {
            svf.lowpass(x, SR, c, cfg.q)
        } * comp;
        if cfg.sat > 0.0 {
            wet = (wet * cfg.sat).tanh() / cfg.sat;
        }
        let clean_low = low.process(x) * cfg.low_mix;
        out.push(x * cfg.dry + wet * cfg.fx + clean_low);
        cut.push(c);
    }
    (out, cut)
}

// ------------------------------------------------------------------ synthetic notes

/// A harmonic stack on E1: `amp(h)` for harmonic h, with an attack and an exponential decay.
fn note(len_s: f32, attack_ms: f32, decay_s: f32, tilt: f32, peak: f32, f0: f32) -> Vec<f32> {
    let n = (len_s * SR) as usize;
    let attack = (attack_ms * 0.001 * SR).max(1.0);
    let mut out = vec![0.0f32; n];
    for (i, y) in out.iter_mut().enumerate() {
        let t = i as f32 / SR;
        let env = (i as f32 / attack).min(1.0) * (-t / decay_s).exp();
        let mut s = 0.0;
        for h in 1..=8 {
            let a = 1.0 / (h as f32).powf(tilt);
            s += a * (std::f32::consts::TAU * f0 * h as f32 * t).sin();
        }
        *y = s * env;
    }
    let m = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    out.iter_mut().for_each(|v| *v *= peak / m);
    out
}

/// A slap: a 98 Hz stack with a fast decay, plus a 3 kHz click in the first 5 ms.
fn slap(level: f32) -> Vec<f32> {
    let mut out = note(1.2, 0.5, 0.12, 0.7, level, 98.0);
    for (i, y) in out.iter_mut().enumerate().take((0.005 * SR) as usize) {
        let t = i as f32 / SR;
        *y += 0.3 * level * (std::f32::consts::TAU * 3000.0 * t).sin() * (1.0 - t / 0.005);
    }
    out
}

fn notes(level: f32) -> Vec<(&'static str, Vec<f32>)> {
    vec![
        ("finger", note(1.5, 8.0, 0.9, 1.5, level, F0)),
        ("pick", note(1.5, 1.0, 0.45, 0.8, level, F0)),
        ("slap", slap(level)),
    ]
}

// ------------------------------------------------------------------ measurements

/// Amplitude of the component at `f` Hz over `range` (a DFT bin at a fixed frequency).
fn amp_at(x: &[f32], f: f32, range: std::ops::Range<usize>) -> f32 {
    let (mut re, mut im) = (0.0f64, 0.0f64);
    let n = range.len() as f64;
    for i in range.clone() {
        let w = std::f64::consts::TAU * f as f64 * i as f64 / SR as f64;
        re += x[i] as f64 * w.cos();
        im += x[i] as f64 * w.sin();
    }
    (2.0 * (re * re + im * im).sqrt() / n) as f32
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

fn at(cut: &[f32], t: f32) -> f32 {
    cut[((t * SR) as usize).min(cut.len() - 1)]
}

struct Row {
    note: &'static str,
    variant: &'static str,
    cut_005: f32,
    cut_02: f32,
    cut_05: f32,
    cut_10: f32,
    peak_db: f32,
    fund_db: f32,
    fund_2nd_db: f32,
}

fn measure(note_name: &'static str, cfg: &Cfg, input: &[f32]) -> (Row, Vec<f32>) {
    let (out, cut) = render(cfg, input);
    let in_peak = input.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let out_peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    // The fundamental over 0.1 to 0.6 s, before and after, as a level change.
    let win = (0.1 * SR) as usize..(0.6 * SR) as usize;
    let fund_in = amp_at(input, F0, win.clone());
    let fund_out = amp_at(&out, F0, win.clone());
    // The second harmonic (82 Hz): how much of the octave-up body survives.
    let h2_in = amp_at(input, 2.0 * F0, win.clone());
    let h2_out = amp_at(&out, 2.0 * F0, win);
    let row = Row {
        note: note_name,
        variant: cfg.name,
        cut_005: at(&cut, 0.05),
        cut_02: at(&cut, 0.2),
        cut_05: at(&cut, 0.5),
        cut_10: at(&cut, 1.0),
        peak_db: db(out_peak / in_peak),
        fund_db: db(fund_out / fund_in),
        fund_2nd_db: db(h2_out / h2_in),
    };
    (row, out)
}

fn write_wav(path: &std::path::Path, samples: &[f32]) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SR as u32,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(path, spec).expect("create wav");
    for &s in samples {
        w.write_sample(s).expect("write sample");
    }
    w.finalize().expect("finalize wav");
}

fn render_dir() -> std::path::PathBuf {
    std::env::var("ENV_RESEARCH_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir().join("envelope_research"))
}

#[test]
fn baseline_mapping_matches_the_plugin() {
    // The cutoff sweeps from FILTER_MIN_HZ at no envelope to FILTER_MAX_HZ at full envelope.
    let silent = vec![0.0f32; 10];
    let (_, cut) = render(&BASE, &silent);
    assert!((cut[0] - FILTER_MIN_HZ).abs() < 0.01);
    let loud = vec![1.0f32; 2000];
    let (_, cut) = render(&BASE, &loud);
    assert!((cut[1999] - FILTER_MAX_HZ).abs() < 1.0, "cut {}", cut[1999]);
    assert!((BASE.q - filter_q(0.4)).abs() < 1e-6);
}

#[test]
fn research_variants_stay_finite() {
    for (_, input) in notes(0.1) {
        for cfg in variants() {
            let (out, cut) = render(&cfg, &input);
            assert!(out.iter().all(|v| v.is_finite()), "{}", cfg.name);
            assert!(cut.iter().all(|c| *c >= FILTER_MIN_HZ * 0.99 && *c <= FILTER_MAX_HZ * 1.01));
        }
    }
}

#[test]
#[ignore]
fn envelope_research_report() {
    let dir = render_dir();
    std::fs::create_dir_all(&dir).expect("render dir");
    println!(
        "\n{:<7} {:<40} {:>7} {:>7} {:>7} {:>7} {:>8} {:>9} {:>9}",
        "note", "variant", "c.05", "c.2", "c.5", "c1", "peak dB", "fund dB", "2nd dB"
    );
    for level in [0.1f32, 0.02] {
    for (note_name, input) in notes(level) {
        write_wav(&dir.join(format!("envelope_{note_name}_{level}_input.wav")), &input);
        for (i, cfg) in variants().iter().enumerate() {
            let (row, out) = measure(note_name, cfg, &input);
            println!(
                "{:<12} {:<40} {:>7.0} {:>7.0} {:>7.0} {:>7.0} {:>8.1} {:>9.1} {:>9.1}",
                format!("{}@{level}", row.note),
                row.variant,
                row.cut_005,
                row.cut_02,
                row.cut_05,
                row.cut_10,
                row.peak_db,
                row.fund_db,
                row.fund_2nd_db
            );
            write_wav(
                &dir.join(format!("envelope_{note_name}_{level}_{}.wav", ["a_today", "b_band", "c_tanh", "d_attack1ms"][i])),
                &out,
            );
        }
    }
    }
}
