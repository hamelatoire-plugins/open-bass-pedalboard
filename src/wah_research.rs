//! Wah research prototype (ADR 0037). Test-only: nothing here is wired into the plugin, and
//! the shipped `Wah` in `effects.rs` is unchanged. It compares the current band-pass wah with
//! an inductor-style model (a resonant low-pass and band-pass mix whose Q follows the sweep),
//! a range switch, a pot-taper curve and a soft-clipped resonant peak, and it writes WAV renders
//! when `WAH_RENDER_DIR` is set.
#![cfg(test)]

use crate::dsp::one_pole;
use crate::effects::{Wah, WahSettings, WAH_HIGH_HZ, WAH_LOW_HZ};
use std::f32::consts::{PI, TAU};
use std::time::Instant;

const SR: f32 = 48_000.0;

/// A trapezoidal state-variable filter (Cytomic form) that returns its low-pass and band-pass
/// outputs together. `dsp::Svf` returns one per call, so it can't give both at once.
#[derive(Clone, Copy, Default)]
struct Svf3 {
    ic1: f32,
    ic2: f32,
}

impl Svf3 {
    #[inline]
    fn tick(&mut self, x: f32, freq: f32, q: f32) -> (f32, f32) {
        let g = (PI * freq.clamp(10.0, SR * 0.45) / SR).tan();
        let k = 1.0 / q.max(0.1);
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        (v2, v1)
    }
}

/// The models under test. `Current` is the shipped `Wah` with its default range and Q.
#[derive(Clone, Copy, Debug)]
pub enum Model {
    Current,
    /// Resonant low-pass + band-pass mix. `q_slope` lowers Q as the sweep rises (0 = fixed Q),
    /// `lp_weight` is the low-pass share of the wet signal, `drive` soft-clips the band-pass
    /// (0 = linear). `lo`/`hi` are the range in Hz, `taper` bends the pot curve (1 = log sweep).
    Inductor { lo: f32, hi: f32, q: f32, q_slope: f32, lp_weight: f32, drive: f32, taper: f32 },
}

/// The inductor-style default this research proposes to measure against.
pub const INDUCTOR_BASS: Model = Model::Inductor {
    lo: WAH_LOW_HZ,
    hi: WAH_HIGH_HZ,
    q: 4.0,
    q_slope: 0.3,
    lp_weight: 0.5,
    drive: 0.0,
    taper: 1.0,
};

/// Position (0 heel .. 1 toe) to centre frequency. `taper` = 1 is the log sweep the plugin uses.
fn centre_hz(lo: f32, hi: f32, taper: f32, p: f32) -> f32 {
    lo * (hi / lo).powf(p.clamp(0.0, 1.0).powf(taper))
}

/// Runs one model over a stream of samples; `pos` gives the pedal position per sample.
pub struct Runner {
    model: Model,
    wah: Wah,
    svf: Svf3,
    smooth_pos: f32,
    smooth: f32,
}

impl Runner {
    pub fn new(model: Model) -> Self {
        let mut wah = Wah::new(SR);
        wah.set(&WahSettings { on: true, position: 0.5, q: 0.4, mix: 1.0 });
        Self { model, wah, svf: Svf3::default(), smooth_pos: 0.5, smooth: one_pole(SR, 0.01) }
    }

    #[inline]
    pub fn process(&mut self, x: f32, pos: f32) -> f32 {
        match self.model {
            Model::Current => {
                let mut frame = [x, 0.0];
                self.wah.set(&WahSettings { on: true, position: pos, q: 0.4, mix: 1.0 });
                self.wah.process(&mut frame, 1);
                frame[0]
            }
            Model::Inductor { lo, hi, q, q_slope, lp_weight, drive, taper } => {
                self.smooth_pos += (pos - self.smooth_pos) * self.smooth;
                let hz = centre_hz(lo, hi, taper, self.smooth_pos);
                // Q falls as the sweep rises (q_slope = 0 keeps it fixed).
                let qe = (q * (hz / WAH_LOW_HZ).powf(-q_slope)).max(0.5);
                let (lp, bp) = self.svf.tick(x, hz, qe);
                // Band-pass peak gain is 1. The low-pass is scaled by 1/sqrt(Q) so its
                // resonant peak sits between its DC level and the band-pass peak.
                let lp = lp / qe.sqrt();
                let bp = if drive > 0.0 { (drive * bp).tanh() / drive } else { bp };
                // 0.25 dry under the wah, as the shipped pedal does.
                0.25 * x + 1.6 * ((1.0 - lp_weight) * bp + lp_weight * lp)
            }
        }
    }
}

fn sine(i: usize, hz: f32, amp: f32) -> f32 {
    amp * (TAU * hz * i as f32 / SR).sin()
}

/// Steady-state gain in dB of a model at a fixed position and frequency.
fn gain_db(model: Model, pos: f32, hz: f32) -> f32 {
    let mut r = Runner::new(model);
    let n = (0.25 * SR) as usize;
    let settle = (0.15 * SR) as usize;
    let (mut inp, mut out) = (0.0f32, 0.0f32);
    for i in 0..n {
        let x = sine(i, hz, 0.1);
        let y = r.process(x, pos);
        if i >= settle {
            inp += x * x;
            out += y * y;
        }
    }
    10.0 * (out / inp.max(1e-12)).sqrt().max(1e-9).log10()
}

/// Peak gain (dB), peak frequency, and a -3 dB Q estimate, from a 1/48-octave grid.
fn peak_and_q(model: Model, pos: f32) -> (f32, f32, f32) {
    let freqs: Vec<f32> = (0..=(48 * 7)).map(|k| 30.0 * 2f32.powf(k as f32 / 48.0)).collect();
    let g: Vec<f32> = freqs.iter().map(|&f| gain_db(model, pos, f)).collect();
    let (ip, &peak) = g.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap();
    let half = peak - 3.0;
    let mut lo = ip;
    while lo > 0 && g[lo] > half {
        lo -= 1;
    }
    let mut hi = ip;
    while hi + 1 < g.len() && g[hi] > half {
        hi += 1;
    }
    let bw = freqs[hi] - freqs[lo];
    (peak, freqs[ip], freqs[ip] / bw.max(1.0))
}

/// Output level of a 41.2 Hz low E against the input, with the 2nd and 3rd harmonic relative to
/// the fundamental (dB), in the steady state at `pos`.
fn low_e_and_harmonics(model: Model, pos: f32) -> (f32, f32, f32) {
    let mut r = Runner::new(model);
    let f0 = 41.2;
    let n = (0.5 * SR) as usize;
    let mut out = vec![0.0f32; n];
    for i in 0..n {
        out[i] = r.process(sine(i, f0, 0.2), pos);
    }
    let tail = &out[(0.3 * SR) as usize..];
    let amp_at = |hz: f32| {
        let (mut s, mut c) = (0.0f64, 0.0f64);
        for (j, &v) in tail.iter().enumerate() {
            let t = TAU as f64 * hz as f64 * (j as f64 + 0.3 * SR as f64) / SR as f64;
            s += v as f64 * t.sin();
            c += v as f64 * t.cos();
        }
        (2.0 * (s * s + c * c).sqrt() / tail.len() as f64) as f32
    };
    let a1 = amp_at(f0).max(1e-9);
    let fund_db = 20.0 * (a1 / 0.2).log10();
    let h2 = 20.0 * (amp_at(2.0 * f0).max(1e-9) / a1).log10();
    let h3 = 20.0 * (amp_at(3.0 * f0).max(1e-9) / a1).log10();
    (fund_db, h2, h3)
}

/// The position-to-frequency curve and the time spent in each octave of the sweep.
fn sweep_time_per_octave(model: Model) -> Vec<f32> {
    let positions: Vec<f32> = (0..=1000).map(|i| i as f32 / 1000.0).collect();
    let mut hist = vec![0.0f32; 6];
    for p in positions {
        let hz = match model {
            Model::Current => crate::effects::wah_hz(p),
            Model::Inductor { lo, hi, taper, .. } => centre_hz(lo, hi, taper, p),
        };
        let oct = (hz / WAH_LOW_HZ).log2().floor().clamp(0.0, 5.0) as usize;
        hist[oct] += 1.0 / 1001.0;
    }
    hist
}

fn render_wav(name: &str, samples: &[f32]) {
    let Ok(dir) = std::env::var("WAH_RENDER_DIR") else { return };
    let spec = hound::WavSpec { channels: 1, sample_rate: 48_000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(std::path::Path::new(&dir).join(name), spec).unwrap();
    for &s in samples {
        w.write_sample((s.clamp(-1.0, 1.0) * 32_000.0) as i16).unwrap();
    }
    w.finalize().unwrap();
}

/// A 6-second bass figure: low E and G plucks (fundamental plus harmonics, decaying), with the
/// pedal rocked heel to toe and back twice.
fn bass_figure() -> (Vec<f32>, Vec<f32>) {
    let n = (6.0 * SR) as usize;
    let mut input = vec![0.0f32; n];
    let mut pos = vec![0.0f32; n];
    for (i, (x, p)) in input.iter_mut().zip(pos.iter_mut()).enumerate() {
        let t = i as f32 / SR;
        let note = (t / 0.5).floor();
        let tt = t - note * 0.5;
        let f0 = if note as i32 % 2 == 0 { 41.2 } else { 49.0 };
        let env = (-tt * 4.0).exp();
        let mut s = 0.0;
        for (h, a) in [(1.0f32, 1.0f32), (2.0, 0.5), (3.0, 0.3), (4.0, 0.15)] {
            s += a * (TAU * f0 * h * t).sin();
        }
        *x = 0.25 * env * s / 2.0;
        *p = 0.5 - 0.5 * (TAU * t / 1.5).cos();
    }
    (input, pos)
}

#[test]
fn wah_research_measurements() {
    let fixed_q = Model::Inductor { lo: WAH_LOW_HZ, hi: WAH_HIGH_HZ, q: 4.0, q_slope: 0.0, lp_weight: 0.5, drive: 0.0, taper: 1.0 };
    let guitar = Model::Inductor { lo: 350.0, hi: 2_200.0, q: 4.0, q_slope: 0.3, lp_weight: 0.5, drive: 0.0, taper: 1.0 };
    let models = [
        ("current", Model::Current),
        ("inductor_bass", INDUCTOR_BASS),
        ("ind_fixed_q", fixed_q),
        ("guitar_range", guitar),
    ];
    for (name, model) in models {
        let t0 = Instant::now();
        for p in [0.0f32, 0.5, 1.0] {
            let (peak, fpk, q) = peak_and_q(model, p);
            let (e, h2, h3) = low_e_and_harmonics(model, p);
            println!(
                "{name:14} pos {p:.1}: peak {peak:+6.2} dB at {fpk:7.1} Hz, Q~{q:4.1}, \
                 low E {e:+6.2} dB, H2 {h2:+6.1} dBc, H3 {h3:+6.1} dBc"
            );
            assert!(peak.is_finite() && e.is_finite());
        }
        println!("{name:14} measure time {:?}", t0.elapsed());
        println!("{name:14} octave share (120,240,480,960,1920,3840 Hz bands): {:?}", sweep_time_per_octave(model));
    }
}

#[test]
fn wah_research_cpu() {
    // Relative cost only: run with `cargo test --release --lib wah_research_cpu -- --nocapture`.
    let (input, pos) = bass_figure();
    for (name, model) in [("current", Model::Current), ("inductor_bass", INDUCTOR_BASS)] {
        let mut r = Runner::new(model);
        let t0 = Instant::now();
        let mut acc = 0.0f32;
        for (x, p) in input.iter().zip(&pos) {
            acc += r.process(*x, *p);
        }
        let ns = t0.elapsed().as_nanos() as f64 / input.len() as f64;
        println!("{name:14} {ns:.1} ns/sample (acc {acc:.3})");
        assert!(acc.is_finite());
    }
}

#[test]
fn wah_research_renders() {
    let (input, pos) = bass_figure();
    render_wav("wah_input_dry.wav", &input);
    for (name, model) in [
        ("wah_before_current.wav", Model::Current),
        ("wah_after_inductor_bass.wav", INDUCTOR_BASS),
    ] {
        let mut r = Runner::new(model);
        let out: Vec<f32> = input.iter().zip(&pos).map(|(x, p)| r.process(*x, *p)).collect();
        assert!(out.iter().all(|v| v.is_finite()));
        render_wav(name, &out);
    }
}
