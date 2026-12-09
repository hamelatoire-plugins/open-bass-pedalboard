//! Test-only prototypes for ADR 0064 (low-end tools). Nothing here is part of the plugin's
//! build: `lib.rs` registers this module under `#[cfg(test)]`. The tests print their
//! measurements; run `cargo test --lib low_end_research -- --nocapture --test-threads=1`.

use crate::dsp::{Biquad, Coeffs};
use std::f32::consts::PI;

const SR: f32 = 48_000.0;

const BASS: [f32; 5] = [1.0, 0.5, 0.33, 0.25, 0.2];
const BRIGHT: [f32; 5] = [1.0, 0.8, 0.6, 0.45, 0.3];
const THIN: [f32; 3] = [1.0, 0.1, 0.03];

fn noise(seed: &mut u32) -> f32 {
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    (*seed >> 8) as f32 / (1u32 << 23) as f32 - 1.0
}

/// A plucked note: its harmonics decay together, with a 3 ms click at the onset, as a pick makes.
fn pluck(f0: f32, secs: f32, harm: &[f32], tau: f32, seed: &mut u32) -> Vec<f32> {
    let n = (secs * SR) as usize;
    (0..n)
        .map(|i| {
            let t = i as f32 / SR;
            let mut s = 0.0;
            for (k, a) in harm.iter().enumerate() {
                s += a * (2.0 * PI * f0 * (k as f32 + 1.0) * t).sin();
            }
            let click = if t < 0.003 { 0.2 * noise(seed) * (1.0 - t / 0.003) } else { 0.0 };
            0.5 * s * (-t / tau).exp() + click
        })
        .collect()
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-9).log10()
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|&v| (v as f64) * (v as f64)).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

fn corr(a: &[f32], b: &[f32]) -> f64 {
    let (mut num, mut ea, mut eb) = (0.0f64, 0.0f64, 0.0f64);
    for (&p, &q) in a.iter().zip(b) {
        num += p as f64 * q as f64;
        ea += p as f64 * p as f64;
        eb += q as f64 * q as f64;
    }
    num / (ea * eb).sqrt().max(1e-12)
}

/// Magnitude of one frequency in `x`, with a Hann window (for amplitude ratios).
fn tone(x: &[f32], f: f64) -> f64 {
    let n = x.len() as f64;
    let c = 2.0 * (2.0 * std::f64::consts::PI * f / SR as f64).cos();
    let (mut s1, mut s2) = (0.0f64, 0.0f64);
    for (i, &v) in x.iter().enumerate() {
        let hann = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n).cos();
        let s0 = v as f64 * hann + c * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    (s1 * s1 + s2 * s2 - c * s1 * s2).max(0.0).sqrt()
}

fn run_filter(stages: Vec<Coeffs>, x: &[f32]) -> Vec<f32> {
    let mut bq: Vec<Biquad> = stages.into_iter().map(Biquad::new).collect();
    x.iter().map(|&v| bq.iter_mut().fold(v, |acc, b| b.process(acc))).collect()
}

fn hp(fc: f32, stages: usize) -> Vec<Coeffs> {
    (0..stages).map(|_| Coeffs::highpass(SR, fc, 0.707)).collect()
}

// ------------------------------------------------------------ tracker and sub

/// The octaver's tracker (ADR 0030): a 260 Hz low-pass, upward crossings with 5% hysteresis,
/// a 0.6-period dead time and a running period. Returns whether a cycle starts here.
struct Tracker {
    lp: Biquad,
    env: f32,
    low: bool,
    n: usize,
    last: Option<usize>,
    period: f32,
}

impl Tracker {
    fn new() -> Self {
        Self { lp: Biquad::new(Coeffs::lowpass(SR, 260.0, 0.707)), env: 0.0, low: true, n: 0, last: None, period: 0.0 }
    }

    fn tick(&mut self, x: f32) -> (bool, f32) {
        let y = self.lp.process(x);
        self.env = (self.env * 0.9995).max(y.abs());
        let thr = 0.05 * self.env;
        self.n += 1;
        if y < -thr {
            self.low = true;
        }
        if !(self.low && y > thr) {
            return (false, y);
        }
        self.low = false;
        let n = self.n;
        match self.last {
            None => {}
            Some(last) => {
                let d = (n - last) as f32;
                if self.period > 0.0 && d < 0.6 * self.period {
                    return (false, y);
                }
                self.period = if self.period == 0.0 || d > 2.0 * self.period { d } else { 0.8 * self.period + 0.2 * d };
            }
        }
        self.last = Some(n);
        (true, y)
    }
}

/// The note's level as a fraction of its slow peak (a 20 Hz follower over a ~1 s peak), as
/// the octaver's gate uses it (ADR 0030).
struct Follow {
    a20: f32,
    lvl: f32,
    slow: f32,
}

impl Follow {
    fn new() -> Self {
        Self { a20: (-2.0 * PI * 20.0 / SR).exp(), lvl: 0.0, slow: 0.0 }
    }

    fn tick(&mut self, y: f32) -> f32 {
        self.slow = (self.slow * 0.99998).max(y.abs());
        self.lvl = self.a20 * self.lvl + (1.0 - self.a20) * y.abs();
        (self.lvl / (self.slow + 1e-9)).min(1.0)
    }
}

/// The sub-harmonic enhancer as a prototype: a sine an octave below the note. The tracker
/// finds each cycle; the sine's phase is reset on every other cycle start, so it re-locks to
/// the note once per sine cycle. Its level follows the note through the octaver's gate.
struct Sub {
    tr: Tracker,
    fol: Follow,
    gate: f32,
    phase: f32,
    count: usize,
}

impl Sub {
    fn new() -> Self {
        Self { tr: Tracker::new(), fol: Follow::new(), gate: 0.0, phase: 0.0, count: 0 }
    }

    /// Returns (sub sample, its envelope).
    fn tick(&mut self, x: f32) -> (f32, f32) {
        let (acc, y) = self.tr.tick(x);
        let shape = self.fol.tick(y);
        let open = if shape > 0.01 { 1.0 } else { 0.0 };
        self.gate = self.fol.a20 * self.gate + (1.0 - self.fol.a20) * open;
        if acc {
            self.count += 1;
            if self.count % 2 == 1 {
                self.phase = 0.0;
            }
        }
        let p = self.tr.period;
        if p <= 0.0 {
            return (0.0, 0.0);
        }
        self.phase += 1.0 / (2.0 * p);
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        let env = self.gate * shape;
        (env * (2.0 * PI * self.phase).sin(), env)
    }
}

struct SubScore {
    cycles: usize,
    off: usize,
    plus: usize,
    minus: usize,
    harm2: f64,
    harm3: f64,
    click: f64,
}

/// Scores the sub against `f0_of` (the note's true pitch at each sample). Cycles are counted
/// from upward zero crossings where the sub sounds, and a cycle is off by more than 50 cents.
/// `seg` is the note length for the fast passage (its first 40 ms of each note are skipped).
fn sub_case(x: &[f32], f0_of: &dyn Fn(usize) -> f32, seg: usize, f_sub: Option<f64>) -> SubScore {
    let mut sub = Sub::new();
    let (mut s, mut e) = (Vec::with_capacity(x.len()), Vec::with_capacity(x.len()));
    for &v in x {
        let (a, b) = sub.tick(v);
        s.push(a);
        e.push(b);
    }
    let warm = (0.04 * SR) as usize;
    let mut last: Option<usize> = None;
    let (mut cycles, mut off, mut plus, mut minus) = (0, 0, 0, 0);
    for i in 1..s.len() {
        if s[i - 1] < 0.0 && s[i] >= 0.0 && e[i] > 0.05 {
            if let Some(l) = last {
                let expect = 2.0 * SR as f64 / f0_of(i) as f64;
                let ratio = (i - l) as f64 / expect;
                let settled = seg == usize::MAX || i % seg >= warm;
                if settled && i > (0.1 * SR) as usize {
                    cycles += 1;
                    let cents = 1200.0 * ratio.log2();
                    if cents.abs() > 50.0 {
                        off += 1;
                        if ratio < 0.75 {
                            plus += 1;
                        } else if ratio > 1.5 {
                            minus += 1;
                        }
                    }
                }
            }
            last = Some(i);
        }
    }
    let (mut harm2, mut harm3, mut click) = (f64::NAN, f64::NAN, f64::NAN);
    if let Some(f) = f_sub {
        let w = &s[(0.3 * SR) as usize..(0.9 * SR) as usize];
        let h1 = tone(w, f);
        harm2 = tone(w, 2.0 * f) / h1;
        harm3 = tone(w, 3.0 * f) / h1;
        let amp = w.iter().fold(0f32, |m, v| m.max(v.abs())) as f64;
        let maxjump = w.windows(2).map(|p| (p[1] - p[0]).abs() as f64).fold(0.0, f64::max);
        click = maxjump / (amp * 2.0 * std::f64::consts::PI * f / SR as f64);
    }
    SubScore { cycles, off, plus, minus, harm2, harm3, click }
}

fn fmt(v: f64) -> String {
    if v.is_nan() { "-".to_string() } else { format!("{v:.3}") }
}

#[test]
fn sub_tracker_measurements() {
    let mut seed = 1u32;
    let dur = 1.5;
    let e1 = pluck(41.2, dur, &BASS, 0.6, &mut seed);
    let b0 = pluck(30.87, dur, &BASS, 0.6, &mut seed);
    let e1b = pluck(41.2, dur, &BRIGHT, 0.6, &mut seed);
    let b1b = pluck(61.74, dur, &BRIGHT, 0.6, &mut seed);
    let chord: Vec<f32> = pluck(41.2, dur, &BASS, 0.6, &mut seed)
        .iter()
        .zip(pluck(61.74, dur, &BRIGHT, 0.6, &mut seed))
        .map(|(a, b)| a + b)
        .collect();
    let seg = (0.125 * SR) as usize;
    let mut fast = vec![0.0f32; seg * 8];
    for k in 0..8 {
        let note = pluck(41.2 * 2f32.powf(k as f32 / 12.0), 0.125, &BASS, 0.1, &mut seed);
        for (i, v) in note.iter().enumerate() {
            fast[k * seg + i] += v;
        }
    }
    let f0_fast = move |i: usize| 41.2 * 2f32.powf(((i / seg).min(7)) as f32 / 12.0);
    let constant = |f: f32| move |_: usize| f;

    let cases: [(&str, Vec<f32>, &dyn Fn(usize) -> f32, usize, Option<f64>); 6] = [
        ("E1 bass pluck", e1, &constant(41.2), usize::MAX, Some(20.6)),
        ("B0 bass pluck", b0, &constant(30.87), usize::MAX, Some(15.435)),
        ("E1 bright pluck", e1b, &constant(41.2), usize::MAX, Some(20.6)),
        ("B1 bright pluck", b1b, &constant(61.74), usize::MAX, Some(30.87)),
        ("E1+B1 chord", chord, &constant(41.2), usize::MAX, Some(20.6)),
        ("fast 16ths E1-D2", fast, &f0_fast, seg, None),
    ];
    for (name, x, f0, seg, f_sub) in cases.iter() {
        let r = sub_case(x, *f0, *seg, *f_sub);
        let pct = if r.cycles > 0 { 100.0 * r.off as f64 / r.cycles as f64 } else { 0.0 };
        println!(
            "sub {name:<18} cycles {:>4} off {pct:>5.1}% +1oct {:>3} -1oct {:>3} | 2nd {} 3rd {} | click {}",
            r.cycles, r.plus, r.minus, fmt(r.harm2), fmt(r.harm3), fmt(r.click)
        );
        assert!(r.cycles > 0, "{name}: no cycles counted");
    }
}

// ------------------------------------------------------ psychoacoustic bass

/// Mode 0: dry. Mode 1: sine harmonics 2, 3 and 4 of the tracked note, phase-locked to its
/// cycle starts, following the note's level. Mode 2: a waveshaper, x|x| scaled to the peak.
fn harmonic_variant(x: &[f32], mode: u8) -> Vec<f32> {
    let mut tr = Tracker::new();
    let mut fol = Follow::new();
    let mut phase = 0.0f32;
    x.iter()
        .map(|&v| match mode {
            0 => v,
            1 => {
                let (acc, y) = tr.tick(v);
                if acc {
                    phase = 0.0;
                }
                let shape = fol.tick(y);
                let p = tr.period;
                if p > 0.0 {
                    phase += 1.0 / p;
                    if phase >= 1.0 {
                        phase -= 1.0;
                    }
                }
                let h: f32 = [(2.0f32, 0.5f32), (3.0, 0.33), (4.0, 0.25)]
                    .iter()
                    .map(|(k, a)| a * (2.0 * PI * k * phase).sin())
                    .sum();
                v + shape * h
            }
            _ => {
                fol.tick(v);
                let xn = v / (fol.slow + 1e-9);
                v + 0.3 * fol.slow * xn * xn.abs()
            }
        })
        .collect()
}

/// The strongest autocorrelation lag in 30 to 80 Hz, as a pitch, with its normalised height.
fn virtual_pitch(x: &[f32]) -> (f64, f64) {
    let (mut best_lag, mut best_r) = (0usize, 0.0f64);
    for lag in 600..1600 {
        if lag >= x.len() {
            break;
        }
        let (mut num, mut ea, mut eb) = (0.0f64, 0.0f64, 0.0f64);
        for i in 0..x.len() - lag {
            let (p, q) = (x[i] as f64, x[i + lag] as f64);
            num += p * q;
            ea += p * p;
            eb += q * q;
        }
        let r = num / (ea * eb).sqrt().max(1e-12);
        if r > best_r {
            best_r = r;
            best_lag = lag;
        }
    }
    (SR as f64 / best_lag.max(1) as f64, best_r)
}

#[test]
fn psychoacoustic_harmonics_measurements() {
    let mut seed = 7u32;
    let thin = pluck(41.2, 1.5, &THIN, 1.0, &mut seed);
    let bass = pluck(41.2, 1.5, &BASS, 1.0, &mut seed);
    let (a, b) = ((0.3 * SR) as usize, (1.0 * SR) as usize);
    for (name, x) in [("thin E1", &thin), ("E1 bass", &bass)] {
        for (mode, label) in [(0u8, "dry"), (1, "tracked harmonics"), (2, "waveshaper")] {
            let y = harmonic_variant(x, mode);
            assert!(y.iter().all(|v| v.is_finite()), "{name} {label}: non-finite output");
            let mut phone = Biquad::new(Coeffs::highpass(SR, 150.0, 0.707));
            let speaker: Vec<f32> = y.iter().map(|&v| phone.process(v)).collect();
            let (pitch, r) = virtual_pitch(&speaker[a..b]);
            println!(
                "psy {name:<8} {label:<18} speaker>150Hz {:>7.1} dBFS  full {:>7.1} dBFS  pitch {pitch:>6.1} Hz  r {r:.2}",
                db(rms(&speaker[a..b])),
                db(rms(&y[a..b]))
            );
        }
    }
}

// -------------------------------------------------------------- rumble filter

#[test]
fn rumble_filter_measurements() {
    let options: [(&str, usize, f32); 5] = [
        ("HP 2nd 20 Hz", 1, 20.0),
        ("HP 4th 20 Hz", 2, 20.0),
        ("HP 2nd 25 Hz", 1, 25.0),
        ("HP 2nd 30 Hz", 1, 30.0),
        ("HP 4th 25 Hz", 2, 25.0),
    ];
    let freqs = [10.3f32, 15.0, 20.0, 25.0, 30.87, 41.2];
    let rumble: Vec<f32> = (0..(2.0 * SR) as usize).map(|i| 0.3 * (2.0 * PI * 15.0 * i as f32 / SR).sin()).collect();
    println!("rumble: analytic gain in dB at 10.3 (E1 -2 oct), 15, 20, 25, 30.87 (B0), 41.2 (E1) Hz");
    for (name, stages, fc) in options {
        let gains: Vec<String> = freqs
            .iter()
            .map(|&f| format!("{:>6.2}", hp(fc, stages).iter().map(|c| c.magnitude_db(SR, f)).sum::<f32>()))
            .collect();
        let out = run_filter(hp(fc, stages), &rumble);
        let (a, b) = ((0.5 * SR) as usize, (2.0 * SR) as usize);
        let measured = db(tone(&out[a..b], 15.0) / tone(&rumble[a..b], 15.0));
        println!("rumble {name:<14} {}  | 15 Hz sine, processed: {measured:>6.1} dB", gains.join(" "));
    }
}

// ------------------------------------------------------------ low-end mono

#[test]
fn low_end_mono_measurements() {
    let mut seed = 11u32;
    let n = (1.5 * SR) as usize;
    let l_low = pluck(41.2, 1.5, &BASS, 1.0, &mut seed);
    let delayed: Vec<f32> = (0..n).map(|i| if i >= 240 { 0.8 * l_low[i - 240] } else { 0.0 }).collect();
    let anti: Vec<f32> = l_low.iter().map(|v| -0.8 * v).collect();
    let tone_at = |f: f32, amp: f32| -> Vec<f32> { (0..n).map(|i| amp * (2.0 * PI * f * i as f32 / SR).sin()).collect() };
    let hi_l = tone_at(1000.0, 0.3);
    let hi_r = tone_at(1400.0, 0.3);
    let lp4 = || vec![Coeffs::lowpass(SR, 120.0, 0.707), Coeffs::lowpass(SR, 120.0, 0.707)];
    let (a, b) = ((0.2 * SR) as usize, (1.0 * SR) as usize);

    for (label, right) in [("5 ms delayed, in phase", &delayed), ("anti-phase", &anti)] {
        let l: Vec<f32> = l_low.iter().zip(&hi_l).map(|(p, q)| p + q).collect();
        let r: Vec<f32> = right.iter().zip(&hi_r).map(|(p, q)| p + q).collect();
        let lo_l = run_filter(lp4(), &l);
        let lo_r = run_filter(lp4(), &r);
        let mono: Vec<f32> = lo_l.iter().zip(&lo_r).map(|(p, q)| 0.5 * (p + q)).collect();
        println!(
            "mono<120 Hz {label:<22} low corr before {:>5.2} after 1.00 | low level L {:>6.2} dB  R {:>6.2} dB",
            corr(&lo_l[a..b], &lo_r[a..b]),
            db(rms(&mono[a..b])) - db(rms(&lo_l[a..b])),
            db(rms(&mono[a..b])) - db(rms(&lo_r[a..b])),
        );
    }
}
