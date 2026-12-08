//! Research prototype for the noise gate (ADR 0039). Test-only: nothing here is wired into the
//! plugin, and `Gate` in `effects.rs` is unchanged. Run with
//! `cargo test --lib gate_lab -- --nocapture`. Set `GATE_LAB_RENDER_DIR` to also write WAV renders.

use crate::dsp::{db_to_gain, flush, one_pole, Biquad, Coeffs};
use crate::effects::{Gate, GateSettings};
use crate::pedals::Frame;
use std::f32::consts::TAU;
use std::path::Path;

const SR: f32 = 48_000.0;
const SECONDS: f32 = 12.0;
const NOTE_START: f32 = 0.5;
const THRESHOLD_DB: f32 = -45.0;
const HYSTERESIS_DB: f32 = 6.0;
/// The detector's peak window: 25 one-millisecond blocks, longer than a 41 Hz period (24 ms).
const WINDOW_BLOCKS: usize = 25;

/// The knobs the prototype adds beside the current gate's.
#[derive(Clone, Copy, Debug)]
pub struct Lab {
    pub hold_ms: f32,
    pub range_db: f32,
    pub release_ms: f32,
    /// A 30 Hz high-pass and 50/60/100/120 Hz notches on the detector path only.
    pub filtered: bool,
}

struct Detector {
    blocks: [f32; WINDOW_BLOCKS],
    current: f32,
    filled: usize,
    next: usize,
    block_len: usize,
}

impl Detector {
    fn new(sr: f32) -> Self {
        Self { blocks: [0.0; WINDOW_BLOCKS], current: 0.0, filled: 0, next: 0, block_len: (sr * 0.001) as usize }
    }

    /// The highest absolute sample of the last 25 ms, as a gain.
    fn push(&mut self, x: f32) -> f32 {
        self.current = self.current.max(x.abs());
        self.filled += 1;
        let level = self.blocks.iter().fold(self.current, |a, &b| a.max(b));
        if self.filled >= self.block_len {
            self.blocks[self.next] = self.current;
            self.next = (self.next + 1) % WINDOW_BLOCKS;
            self.current = 0.0;
            self.filled = 0;
        }
        level
    }
}

/// A true notch (RBJ cookbook): zeros on the unit circle at `f`, so the bass beside it is untouched.
struct Notch {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Notch {
    fn new(f: f32, q: f32) -> Self {
        let w = TAU as f64 * f as f64 / SR as f64;
        let alpha = w.sin() / (2.0 * q as f64);
        let a0 = 1.0 + alpha;
        let c = w.cos();
        Self { b: [1.0 / a0, -2.0 * c / a0, 1.0 / a0], a: [-2.0 * c / a0, (1.0 - alpha) / a0], z: [0.0; 2] }
    }

    fn process(&mut self, x: f32) -> f32 {
        let x = x as f64;
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y as f32
    }
}

pub struct LabGate {
    detector: Detector,
    hpf: Biquad,
    notches: [Notch; 4],
    filtered: bool,
    open: bool,
    hold_left: usize,
    hold_n: usize,
    thr: f32,
    close: f32,
    floor: f32,
    gain: f32,
    attack: f32,
    release: f32,
}

impl LabGate {
    pub fn new(lab: Lab) -> Self {
        Self {
            detector: Detector::new(SR),
            hpf: Biquad::new(Coeffs::highpass(SR, 30.0, 0.707)),
            notches: [Notch::new(50.0, 8.0), Notch::new(60.0, 8.0), Notch::new(100.0, 8.0), Notch::new(120.0, 8.0)],
            filtered: lab.filtered,
            open: false,
            hold_left: 0,
            hold_n: (lab.hold_ms * 0.001 * SR) as usize,
            thr: db_to_gain(THRESHOLD_DB),
            close: db_to_gain(THRESHOLD_DB - HYSTERESIS_DB),
            floor: db_to_gain(lab.range_db),
            gain: 0.0,
            attack: one_pole(SR, 0.001),
            release: one_pole(SR, lab.release_ms * 0.001),
        }
    }

    /// One sample: returns the output and whether the gate is open.
    pub fn process(&mut self, x: f32) -> (f32, bool) {
        let mut key = x;
        if self.filtered {
            key = self.hpf.process(key);
            for n in self.notches.iter_mut() {
                key = n.process(key);
            }
        }
        let level = self.detector.push(key);
        if level >= self.thr {
            self.open = true;
            self.hold_left = self.hold_n;
        } else if self.open {
            if level >= self.close {
                // Inside the hysteresis band the gate stays open and the hold restarts.
                self.hold_left = self.hold_n;
            } else if self.hold_left > 0 {
                self.hold_left -= 1;
            } else {
                self.open = false;
            }
        }
        let target = if self.open { 1.0 } else { self.floor };
        let coeff = if target > self.gain { self.attack } else { self.release };
        self.gain = flush(self.gain + coeff * (target - self.gain));
        (x * self.gain, self.open)
    }
}

// ------------------------------------------------------------------ test scenes

fn pluck(t: f32) -> f32 {
    let env = (1.0 - (-t / 0.002).exp()) * (-t / 0.9).exp();
    let f = 41.2;
    let s = (TAU * f * t).sin()
        + 0.35 * (TAU * 2.0 * f * t).sin()
        + 0.15 * (TAU * 3.0 * f * t).sin()
        + 0.05 * (TAU * 4.0 * f * t).sin();
    0.5 * env * s / 1.55
}

/// A plucked low E at 41.2 Hz from 0.5 s, decaying with a 0.9 s time constant, over mains hum
/// (fundamental plus a second harmonic) and white noise at -62 dBFS RMS. Returns the mix and the
/// clean note on its own.
fn scene(hum_hz: f32, hum_db: f32, noise_db: f32) -> (Vec<f32>, Vec<f32>) {
    let n = (SECONDS * SR) as usize;
    let hum_amp = db_to_gain(hum_db);
    let noise_amp = db_to_gain(noise_db) * 3f32.sqrt();
    let mut seed: u32 = 0x1234_5678;
    let (mut input, mut note) = (Vec::with_capacity(n), Vec::with_capacity(n));
    for i in 0..n {
        let t = i as f32 / SR;
        let tn = t - NOTE_START;
        let v = if tn >= 0.0 { pluck(tn) } else { 0.0 };
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let u = (seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0;
        let hum = hum_amp * ((TAU * hum_hz * t).sin() + 0.4 * (TAU * 2.0 * hum_hz * t).sin());
        input.push(v + hum + noise_amp * u);
        note.push(v);
    }
    (input, note)
}

type Run = (Vec<f32>, Vec<bool>);

fn run_current(input: &[f32]) -> Run {
    let mut g = Gate::new(SR);
    g.set(&GateSettings { on: true, threshold_db: THRESHOLD_DB, release_ms: 80.0 });
    input
        .iter()
        .map(|&x| {
            let mut f: Frame = [x, 0.0];
            g.process(&mut f, 1);
            (f[0], g.is_open())
        })
        .unzip()
}

fn run_lab(input: &[f32], lab: Lab) -> Run {
    let mut g = LabGate::new(lab);
    input.iter().map(|&x| g.process(x)).unzip()
}

// ------------------------------------------------------------------ measurements

fn at(t: f32) -> usize {
    (t * SR) as usize
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-7).log10()
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

#[derive(Debug, Default)]
struct Measure {
    /// Closes during the note, not counting the last one, which is the note ending.
    chatter: usize,
    /// Milliseconds the note is audible above the threshold but the output is 6 dB or more down.
    lost_ms: f32,
    /// RMS of the output between notes, in dBFS, and of the input there for reference.
    residual_db: f32,
    input_db: f32,
    /// Share of the silence after the note that the gate is open.
    silence_open: f32,
}

/// The onset, from a clean run (pluck only): energy against the clean note, and the largest
/// sample step of the output against the note's, over the first 20 ms.
fn onset(note: &[f32], out: &[f32]) -> (f32, f32) {
    let (s, e) = (at(NOTE_START), at(NOTE_START + 0.02));
    let e_out: f32 = out[s..e].iter().map(|v| v * v).sum();
    let e_note: f32 = note[s..e].iter().map(|v| v * v).sum();
    let step = |x: &[f32]| x[s..e].windows(2).map(|p| (p[1] - p[0]).abs()).fold(0.0f32, f32::max);
    (10.0 * (e_out.max(1e-12) / e_note.max(1e-12)).log10(), step(out) / step(note).max(1e-12))
}

fn measure(input: &[f32], note: &[f32], out: &[f32], open: &[bool]) -> Measure {
    let thr_db = THRESHOLD_DB;
    let (a, b) = (at(NOTE_START), at(6.5));
    let closes = (a + 1..b).filter(|&i| open[i - 1] && !open[i]).count();
    let mut lost = 0;
    for w in (a..b).step_by(480) {
        let end = (w + 480).min(b);
        let np = note[w..end].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let op = out[w..end].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        if db(np) > thr_db && db(op) < db(np) - 6.0 {
            lost += 1;
        }
    }
    let silence = at(7.0)..at(SECONDS);
    Measure {
        chatter: closes.saturating_sub(1),
        lost_ms: lost as f32 * 10.0,
        residual_db: db(rms(&out[silence.clone()])),
        input_db: db(rms(&input[silence.clone()])),
        silence_open: open[silence.clone()].iter().filter(|&&o| o).count() as f32 / silence.len() as f32,
    }
}

fn write_wav(path: &Path, samples: &[f32]) {
    let spec = hound::WavSpec { channels: 1, sample_rate: SR as u32, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
    let mut w = hound::WavWriter::create(path, spec).expect("create wav");
    for &s in samples {
        w.write_sample(s).expect("write sample");
    }
    w.finalize().expect("finalize wav");
}

#[test]
fn gate_lab_report() {
    let variants: [(&str, Option<Lab>); 4] = [
        ("current Gate", None),
        ("A: 25 ms detector, range -40, no hold", Some(Lab { hold_ms: 0.0, range_db: -40.0, release_ms: 80.0, filtered: false })),
        ("B: A + 60 ms hold", Some(Lab { hold_ms: 60.0, range_db: -40.0, release_ms: 80.0, filtered: false })),
        ("C: B + detector HPF 30 Hz, mains notches", Some(Lab { hold_ms: 60.0, range_db: -40.0, release_ms: 80.0, filtered: true })),
    ];
    let scenarios = [("50 Hz hum -50 dB", 50.0, -50.0), ("50 Hz hum -42 dB", 50.0, -42.0), ("60 Hz hum -42 dB", 60.0, -42.0)];
    let render = std::env::var("GATE_LAB_RENDER_DIR").ok();
    let run = |input: &[f32], lab: &Option<Lab>| match lab {
        None => run_current(input),
        Some(l) => run_lab(input, *l),
    };

    // The onset is measured on a pluck alone, so noise and hum can't colour the click metric.
    let (_, clean_note) = scene(50.0, -200.0, -200.0);
    let (clean_in, _) = scene(50.0, -200.0, -200.0);
    println!("\nthreshold {THRESHOLD_DB} dB, hysteresis {HYSTERESIS_DB} dB, plucked E 41.2 Hz, noise -62 dBFS");
    println!("onset (pluck alone): attack energy vs clean note, and largest sample step vs clean note's");
    for (name, lab) in variants.iter() {
        let (out, _) = run(&clean_in, lab);
        let (atk, click) = onset(&clean_note, &out);
        println!("  {name:<44} attack {atk:+.2} dB, click {click:.2}");
    }
    println!("{:<44} {:<18} {:>7} {:>8} {:>9} {:>9} {:>8}", "variant", "scene", "chatter", "lost ms", "resid dB", "in dB", "stuck %");
    for (scene_name, hum_hz, hum_db) in scenarios {
        let (input, note) = scene(hum_hz, hum_db, -62.0);
        for (v, (name, lab)) in variants.iter().enumerate() {
            let (out, open) = run(&input, lab);
            let m = measure(&input, &note, &out, &open);
            println!(
                "{:<44} {:<18} {:>7} {:>8.1} {:>9.1} {:>9.1} {:>8.1}",
                name, scene_name, m.chatter, m.lost_ms, m.residual_db, m.input_db, m.silence_open * 100.0
            );
            if let Some(dir) = &render {
                // Numbered, so the names can't collide on a case-insensitive disk.
                let file = format!("{}_variant{v}.wav", scene_name.replace([' ', '.'], "_"));
                write_wav(&Path::new(dir).join(file), &out);
            }
        }
        if let Some(dir) = &render {
            write_wav(&Path::new(dir).join(format!("{}_input.wav", scene_name.replace([' ', '.'], "_"))), &input);
        }
    }

    // The detector filters must leave the low E alone: a notch or high-pass that dents 41 Hz
    // would change the key the gate listens to, so the gate would see the note as quieter.
    let mut hpf = Biquad::new(Coeffs::highpass(SR, 30.0, 0.707));
    let mut notches = [Notch::new(50.0, 8.0), Notch::new(60.0, 8.0), Notch::new(100.0, 8.0), Notch::new(120.0, 8.0)];
    let sine: Vec<f32> = (0..(SR as usize)).map(|i| (TAU * 41.2 * i as f32 / SR).sin()).collect();
    let filtered: Vec<f32> = sine
        .iter()
        .map(|&x| {
            let mut k = hpf.process(x);
            for n in notches.iter_mut() {
                k = n.process(k);
            }
            k
        })
        .collect();
    let gain_db = db(rms(&filtered[24_000..]) / rms(&sine[24_000..]));
    println!("detector filters at 41.2 Hz: {gain_db:.2} dB");
    assert!(gain_db > -2.0, "{gain_db}");
}
