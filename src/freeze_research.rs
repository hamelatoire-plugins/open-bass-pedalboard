//! Research prototypes for the freeze pedal (ADR 0045). Test-only: nothing here is wired into the
//! plugin, and `effects::Freeze` is untouched.
//!
//! The plugin's freeze holds the last quarter-second and loops it with two sine-squared heads half a
//! loop apart. This file measures that design against alternatives on sustained bass notes from 30
//! to 110 Hz, for the held sound (a layer) and for an octave layer:
//!
//! - **Hann N s:** the same two-head design with a longer loop.
//! - **Locked:** the loop is a whole number of the note's periods, found at the switch by an
//!   autocorrelation, with an equal-power seam crossfade. The read head can run faster or slower,
//!   which gives the octave: one cycle of the loop is read at 0.5x or 2x.
//! - **Grain N ms:** the octave the other way: two overlapping sine-squared grains read the current
//!   quarter-second loop at 0.5x or 2x, with no period lock.
//!
//! Each engine hears 2.5 s of note, is switched to hold, and is measured over the held sound from
//! 0.5 s to 2.5 s. `resid` is what is left after a least-squares fit of the target's harmonics, so it
//! counts ripple, seams, clicks and inharmonic colour together (0 dB would be a perfect steady
//! tone). `ripple` is the spread of one-cycle RMS. `click` is the largest sample step of that
//! residual. `off` is the largest sample step in the 0.2 s after the switch-off, against the largest
//! before it (a ratio at or below 1 means the switch-off adds no step).
//!
//! Run the report with `cargo test --lib freeze_research::report -- --ignored --nocapture` and the
//! timings with `cargo test --release --lib freeze_research::timing -- --ignored --nocapture`.

use crate::effects::{Freeze, FreezeSettings, FREEZE_SECONDS};
use crate::pedals::Frame;
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::time::Instant;

const SR: f32 = 48_000.0;
/// Low B, low E, A, and A2: the bass fundamentals under test.
const NOTES: [f32; 4] = [30.0, 41.2, 55.0, 110.0];
/// The plugin's swell time (its default).
const SWELL_S: f32 = 0.3;
/// The footswitch's fade, as `dsp::Fade` uses it.
const RAMP_S: f32 = 0.01;
/// Harmonics in the least-squares fit (16 covers the octave-down output of an 8-harmonic note).
const HARM: usize = 16;
const CAPTURE_S: f32 = 2.5;
const SKIP_S: f32 = 0.5;
const SWITCH_OFF_S: f32 = 2.5;
const ANALYSE_S: f32 = 2.0;
const HOLD_S: f32 = 3.2;

fn samples(seconds: f32) -> usize {
    (seconds * SR).round() as usize
}

/// A sustained bass note: harmonics 1/k^1.3 for k = 1..8, peaking near 0.3.
fn bass(i: usize, f0: f32) -> f32 {
    let t = i as f32 / SR;
    let (mut sum, mut norm) = (0.0f32, 0.0f32);
    for k in 1..=8 {
        let a = (k as f32).powf(-1.3);
        sum += a * (TAU * k as f32 * f0 * t).sin();
        norm += a;
    }
    0.3 * sum / norm
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}

fn max_step(x: &[f32]) -> f32 {
    x.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

/// Linear interpolation into a buffer at a fractional index, wrapping at its end.
fn read(buf: &[f32], pos: f32) -> f32 {
    let n = buf.len();
    let p = pos.rem_euclid(n as f32);
    let i = p.floor() as usize % n;
    let f = p - p.floor();
    buf[i] * (1.0 - f) + buf[(i + 1) % n] * f
}

/// A linear ramp from 0 to 1 (or back) over `seconds`.
struct Ramp {
    value: f32,
    target: f32,
    step: f32,
}

impl Ramp {
    fn new(seconds: f32) -> Self {
        Self { value: 0.0, target: 0.0, step: 1.0 / samples(seconds).max(1) as f32 }
    }

    fn set(&mut self, on: bool) {
        self.target = if on { 1.0 } else { 0.0 };
    }

    fn next(&mut self) -> f32 {
        if self.value < self.target {
            self.value = (self.value + self.step).min(1.0);
        } else if self.value > self.target {
            self.value = (self.value - self.step).max(0.0);
        }
        self.value
    }
}

/// A freeze engine: input in, output out. Before `freeze` the output is the input; after, it is the
/// held sound alone (the dry is off, as the plugin's Dry is 0 here).
pub trait Engine {
    fn name(&self) -> String;
    fn push(&mut self, x: f32) -> f32;
    fn freeze(&mut self);
    fn unfreeze(&mut self);
    /// Samples of held sound kept, per channel.
    fn held_samples(&self) -> usize;
}

// ------------------------------------------------------------------ the plugin's design

/// The plugin's freeze, as it is (`effects::Freeze`), at dry 0, level 1 and the default swell.
pub struct Current(Freeze);

impl Current {
    pub fn new() -> Self {
        Self(Freeze::new(SR))
    }
}

impl Engine for Current {
    fn name(&self) -> String {
        "plugin 0.25 s (effects::Freeze)".into()
    }

    fn push(&mut self, x: f32) -> f32 {
        let mut f: Frame = [x, 0.0];
        self.0.process(&mut f, 1);
        f[0]
    }

    fn freeze(&mut self) {
        self.0.set(&FreezeSettings { on: true, level: 1.0, dry: 0.0, swell_ms: SWELL_S * 1000.0 });
    }

    fn unfreeze(&mut self) {
        self.0.set(&FreezeSettings { on: false, level: 1.0, dry: 0.0, swell_ms: SWELL_S * 1000.0 });
    }

    fn held_samples(&self) -> usize {
        samples(FREEZE_SECONDS)
    }
}

// ----------------------------------------------------------------------- Hann, any length

/// The plugin's two-head design at any loop length, copied from `effects::Freeze`.
pub struct Hann {
    len: usize,
    ring: Vec<f32>,
    write: usize,
    pub(crate) held: Vec<f32>,
    read: usize,
    mix: Ramp,
    swell: Ramp,
}

impl Hann {
    pub fn new(seconds: f32) -> Self {
        let len = samples(seconds);
        Self {
            len,
            ring: vec![0.0; len],
            write: 0,
            held: vec![0.0; len],
            read: 0,
            mix: Ramp::new(RAMP_S),
            swell: Ramp::new(SWELL_S),
        }
    }

    /// It always listens, so there is something to hold the moment it's switched on.
    fn listen(&mut self, x: f32) {
        self.ring[self.write] = x;
        self.write = (self.write + 1) % self.len;
    }

    /// Copies the last `len` samples, oldest first, into the held loop.
    fn snapshot(&mut self) {
        for i in 0..self.len {
            self.held[i] = self.ring[(self.write + i) % self.len];
        }
        self.read = 0;
    }
}

impl Engine for Hann {
    fn name(&self) -> String {
        format!("Hann {:.2} s", self.len as f32 / SR)
    }

    fn push(&mut self, x: f32) -> f32 {
        self.listen(x);
        let mix = self.mix.next();
        if mix == 0.0 {
            return x;
        }
        let swell = self.swell.next();
        let len = self.len as f32;
        let other = (self.read + self.len / 2) % self.len;
        let w = |i: usize| (PI * i as f32 / len).sin().powi(2);
        let y = self.held[self.read] * w(self.read) + self.held[other] * w(other);
        self.read = (self.read + 1) % self.len;
        x * (1.0 - mix) + y * swell * mix
    }

    fn freeze(&mut self) {
        self.snapshot();
        self.swell.value = 0.0;
        self.swell.set(true);
        self.mix.set(true);
    }

    fn unfreeze(&mut self) {
        self.mix.set(false);
    }

    fn held_samples(&self) -> usize {
        self.len
    }
}

// ------------------------------------------------------------------- period-locked loop

/// The autocorrelation period of a bass note, in samples at 48 kHz: the normalised
/// autocorrelation (NSDF) of a 4x decimated copy over 25 to 400 Hz, taking the first peak that is
/// at least 90 % of the highest (so a period is not taken for twice its length), then a parabola
/// through the full-rate NSDF around it.
pub fn estimate_period(x: &[f32]) -> f32 {
    fn nsdf(buf: &[f32], lag: usize) -> f32 {
        let n = buf.len() - lag;
        let (mut num, mut e1, mut e2) = (0.0f32, 0.0f32, 0.0f32);
        for i in 0..n {
            num += buf[i] * buf[i + lag];
            e1 += buf[i] * buf[i];
            e2 += buf[i + lag] * buf[i + lag];
        }
        2.0 * num / (e1 + e2 + 1e-12)
    }
    fn demean(v: &[f32]) -> Vec<f32> {
        let mean = v.iter().sum::<f32>() / v.len() as f32;
        v.iter().map(|s| s - mean).collect()
    }
    let dec: Vec<f32> = x.chunks_exact(4).map(|c| c.iter().sum::<f32>() / 4.0).collect();
    let d = demean(&dec);
    let (lo, hi) = (30usize, 480usize);
    let vals: Vec<f32> = (0..=hi).map(|lag| if lag < lo { 0.0 } else { nsdf(&d, lag) }).collect();
    let top = vals[lo..=hi].iter().cloned().fold(0.0f32, f32::max);
    let mut best = lo;
    for lag in lo + 1..hi {
        if vals[lag] >= 0.9 * top && vals[lag] >= vals[lag - 1] && vals[lag] >= vals[lag + 1] {
            best = lag;
            break;
        }
    }
    let full = demean(x);
    let c = 4 * best;
    let ys: Vec<f32> = (c - 4..=c + 4).map(|lag| nsdf(&full, lag)).collect();
    let j = (0..ys.len()).max_by(|&a, &b| ys[a].partial_cmp(&ys[b]).unwrap()).unwrap();
    let j = j.clamp(1, ys.len() - 2);
    let (a, b, cc) = (ys[j - 1], ys[j], ys[j + 1]);
    let delta = 0.5 * (a - cc) / (a - 2.0 * b + cc + 1e-12);
    (c - 4 + j) as f32 + delta
}

/// The note's loop: a whole number of periods (about a quarter-second), read as one cycle, with the
/// cycle's first `seam` samples crossfaded (equal power) into the samples that follow it.
pub struct Locked {
    ring: Vec<f32>,
    write: usize,
    cycle: Vec<f32>,
    m: f32,
    seam: usize,
    base: f32,
    pos: f32,
    rate: f32,
    oracle: Option<f32>,
    pub period: f32,
    mix: Ramp,
    swell: Ramp,
}

impl Locked {
    /// `oracle` gives the true frequency instead of the detector's answer, to split the detector's
    /// error from the loop's.
    pub fn new(rate: f32, oracle: Option<f32>) -> Self {
        Self {
            ring: vec![0.0; samples(1.0)],
            write: 0,
            cycle: Vec::new(),
            m: 0.0,
            seam: samples(0.01),
            base: 0.0,
            pos: 0.0,
            rate,
            oracle,
            period: 0.0,
            mix: Ramp::new(RAMP_S),
            swell: Ramp::new(SWELL_S),
        }
    }

    fn hold_at(&self, p: f32) -> f32 {
        read(&self.cycle, self.base + p)
    }

    fn sample_at(&self, pos: f32) -> f32 {
        let head = self.hold_at(pos);
        let s = self.seam as f32;
        if pos >= s {
            return head;
        }
        let tail = self.hold_at(pos + self.m);
        // Sum-to-one weights: the tail and the head are the same sound when the loop is periodic,
        // so equal-power weights (cos + sin) would swell the seam by up to 3 dB.
        let th = FRAC_PI_2 * pos / s;
        th.cos().powi(2) * tail + th.sin().powi(2) * head
    }
}

impl Engine for Locked {
    fn name(&self) -> String {
        match self.oracle {
            Some(_) => format!("locked, oracle period, x{:.1}", self.rate),
            None => format!("locked, detected period, x{:.1}", self.rate),
        }
    }

    fn push(&mut self, x: f32) -> f32 {
        let len = self.ring.len();
        self.ring[self.write] = x;
        self.write = (self.write + 1) % len;
        let mix = self.mix.next();
        if mix == 0.0 {
            return x;
        }
        let swell = self.swell.next();
        let y = self.sample_at(self.pos);
        self.pos += self.rate;
        if self.pos >= self.m {
            self.pos -= self.m;
        }
        x * (1.0 - mix) + y * swell * mix
    }

    fn freeze(&mut self) {
        let len = self.ring.len();
        let recent: Vec<f32> = (0..len).map(|i| self.ring[(self.write + i) % len]).collect();
        let period = match self.oracle {
            Some(f) => SR / f,
            None => estimate_period(&recent[len - samples(0.5)..]),
        };
        let k = (samples(0.25) as f32 / period).ceil().max(1.0);
        self.m = k * period;
        self.period = period;
        let need = self.m.ceil() as usize + self.seam + 2;
        self.base = (need - 1) as f32 - (self.m + self.seam as f32);
        self.cycle = recent[len - need..].to_vec();
        self.pos = 0.0;
        self.swell.value = 0.0;
        self.swell.set(true);
        self.mix.set(true);
    }

    fn unfreeze(&mut self) {
        self.mix.set(false);
    }

    fn held_samples(&self) -> usize {
        self.cycle.len()
    }
}

// ------------------------------------------------------------------------ grain octave

/// An octave from the plugin's quarter-second loop: two sine-squared grains, half a grain apart,
/// each reading the loop at `rate` from where the grain started. No period lock.
pub struct Grain {
    cap: Hann,
    grain: usize,
    rate: f32,
    n: usize,
    mix: Ramp,
    swell: Ramp,
}

impl Grain {
    pub fn new(grain_ms: f32, rate: f32) -> Self {
        let grain = samples(grain_ms * 0.001) & !1;
        Self {
            cap: Hann::new(FREEZE_SECONDS),
            grain,
            rate,
            n: 0,
            mix: Ramp::new(RAMP_S),
            swell: Ramp::new(SWELL_S),
        }
    }
}

impl Engine for Grain {
    fn name(&self) -> String {
        format!("grain {:.0} ms on the 0.25 s loop, x{:.1}", self.grain as f32 / SR * 1000.0, self.rate)
    }

    fn push(&mut self, x: f32) -> f32 {
        self.cap.listen(x);
        let mix = self.mix.next();
        if mix == 0.0 {
            return x;
        }
        let swell = self.swell.next();
        let held = &self.cap.held;
        let g = self.grain;
        let h = g / 2;
        let k = self.n / h;
        let ta = self.n - k * h;
        let tb = ta + h;
        let wa = (PI * ta as f32 / g as f32).sin().powi(2);
        let mut y = wa * read(held, (k * h) as f32 + self.rate * ta as f32);
        if k >= 1 {
            let wb = (PI * tb as f32 / g as f32).sin().powi(2);
            y += wb * read(held, ((k - 1) * h) as f32 + self.rate * tb as f32);
        }
        self.n += 1;
        x * (1.0 - mix) + y * swell * mix
    }

    fn freeze(&mut self) {
        self.cap.snapshot();
        self.n = 0;
        self.swell.value = 0.0;
        self.swell.set(true);
        self.mix.set(true);
    }

    fn unfreeze(&mut self) {
        self.mix.set(false);
    }

    fn held_samples(&self) -> usize {
        self.cap.len
    }
}

// ------------------------------------------------------------------------- the harness

#[derive(Clone, Copy)]
enum Spec {
    Current,
    Hann(f32),
    Locked { rate: f32, oracle: bool },
    Grain { grain_ms: f32, rate: f32 },
}

impl Spec {
    fn build(self, f0: f32) -> Box<dyn Engine> {
        match self {
            Spec::Current => Box::new(Current::new()),
            Spec::Hann(s) => Box::new(Hann::new(s)),
            Spec::Locked { rate, oracle } => Box::new(Locked::new(rate, oracle.then_some(f0))),
            Spec::Grain { grain_ms, rate } => Box::new(Grain::new(grain_ms, rate)),
        }
    }

    /// The output's frequency as a multiple of the note's.
    fn ratio(self) -> f32 {
        match self {
            Spec::Current | Spec::Hann(_) => 1.0,
            Spec::Locked { rate, .. } | Spec::Grain { rate, .. } => rate,
        }
    }
}

const LINEUP: [Spec; 11] = [
    Spec::Current,
    Spec::Hann(0.5),
    Spec::Hann(1.0),
    Spec::Hann(2.0),
    Spec::Locked { rate: 1.0, oracle: false },
    Spec::Locked { rate: 1.0, oracle: true },
    Spec::Grain { grain_ms: 50.0, rate: 0.5 },
    Spec::Grain { grain_ms: 100.0, rate: 0.5 },
    Spec::Locked { rate: 0.5, oracle: false },
    Spec::Grain { grain_ms: 50.0, rate: 2.0 },
    Spec::Locked { rate: 2.0, oracle: false },
];

// Least squares over the harmonics 1..=HARM of a frequency, plus DC.
const N: usize = 2 * HARM + 1;

fn basis(i: usize, hz: f32) -> [f64; N] {
    let t = i as f64 / SR as f64;
    let mut b = [0f64; N];
    b[0] = 1.0;
    for k in 1..=HARM {
        let w = std::f64::consts::TAU * k as f64 * hz as f64 * t;
        b[2 * k - 1] = w.sin();
        b[2 * k] = w.cos();
    }
    b
}

/// The fitted harmonic model of `y` at `hz`.
fn fit(y: &[f32], hz: f32) -> Vec<f32> {
    let mut a = vec![vec![0f64; N + 1]; N];
    for (i, &v) in y.iter().enumerate() {
        let b = basis(i, hz);
        for r in 0..N {
            a[r][N] += b[r] * v as f64;
            for c in 0..=r {
                a[r][c] += b[r] * b[c];
            }
        }
    }
    for r in 0..N {
        for c in 0..r {
            a[c][r] = a[r][c];
        }
    }
    // Gauss-Jordan with partial pivoting.
    for col in 0..N {
        let piv = (col..N).max_by(|&i, &j| a[i][col].abs().partial_cmp(&a[j][col].abs()).unwrap()).unwrap();
        a.swap(col, piv);
        let pivot_row = a[col].clone();
        for r in 0..N {
            if r != col {
                let f = a[r][col] / pivot_row[col];
                for c in col..=N {
                    a[r][c] -= f * pivot_row[c];
                }
            }
        }
    }
    let coef: Vec<f64> = (0..N).map(|r| a[r][N] / a[r][r]).collect();
    (0..y.len())
        .map(|i| {
            let b = basis(i, hz);
            b.iter().zip(&coef).map(|(x, c)| x * c).sum::<f64>() as f32
        })
        .collect()
}

#[derive(Clone, Copy, Debug)]
struct Stats {
    residual_db: f32,
    ripple_db: f32,
    click: f32,
    level_db: f32,
    off_ratio: f32,
}

/// Runs one engine on one note and measures the held sound against the target frequency.
fn trial(e: &mut dyn Engine, f0: f32, target_hz: f32) -> Stats {
    for i in 0..samples(CAPTURE_S) {
        e.push(bass(i, f0));
    }
    let input_rms = rms(&(0..samples(1.0)).map(|i| bass(i, f0)).collect::<Vec<_>>());
    e.freeze();
    let off_at = samples(SWITCH_OFF_S);
    let mut out = Vec::with_capacity(samples(HOLD_S));
    for i in 0..samples(HOLD_S) {
        if i == off_at {
            e.unfreeze();
        }
        out.push(e.push(0.0));
    }
    let region = &out[samples(SKIP_S)..samples(SKIP_S) + samples(ANALYSE_S)];
    let model = fit(region, target_hz);
    let resid: Vec<f32> = region.iter().zip(&model).map(|(y, m)| y - m).collect();
    let window = (SR / target_hz).round() as usize;
    let cycles: Vec<f32> = region.chunks(window).filter(|c| c.len() == window).map(rms).collect();
    let (lo, hi) = cycles.iter().fold((f32::MAX, 0f32), |(lo, hi), &v| (lo.min(v), hi.max(v)));
    let steady = max_step(&out[samples(2.3)..off_at]);
    let off = max_step(&out[off_at..off_at + samples(0.2)]);
    Stats {
        residual_db: 20.0 * (rms(&resid) / rms(region)).log10(),
        ripple_db: 20.0 * (hi / lo.max(1e-9)).log10(),
        click: max_step(&resid),
        level_db: 20.0 * (rms(region) / input_rms).log10(),
        off_ratio: off / steady.max(1e-9),
    }
}

#[test]
fn plugin_hold_is_reproduced_by_the_prototype() {
    // Hann at 0.25 s is the same algorithm as effects::Freeze, so the two should match sample for
    // sample: this checks the prototype before its numbers are trusted.
    let mut plugin = Current::new();
    let mut proto = Hann::new(FREEZE_SECONDS);
    for i in 0..samples(0.5) {
        let x = bass(i, 55.0);
        plugin.push(x);
        proto.push(x);
    }
    plugin.freeze();
    proto.freeze();
    let worst = (0..samples(1.0))
        .map(|_| (plugin.push(0.0) - proto.push(0.0)).abs())
        .fold(0.0f32, f32::max);
    assert!(worst < 1e-4, "{worst}");
}

#[test]
fn the_period_detector_finds_each_bass_note() {
    for &f0 in &NOTES {
        let est = estimate_period(&(0..samples(0.5)).map(|i| bass(i, f0)).collect::<Vec<_>>());
        assert!((est - SR / f0).abs() < 0.5, "{f0} Hz: {est} vs {}", SR / f0);
    }
}

#[test]
fn the_plugin_loop_ripples_at_30_hz_and_the_locked_loop_does_not() {
    let plugin = trial(&mut Current::new(), 30.0, 30.0);
    let locked = trial(&mut Locked::new(1.0, Some(30.0)), 30.0, 30.0);
    assert!(plugin.ripple_db > 1.0, "{plugin:?}");
    assert!(locked.ripple_db < 0.5, "{locked:?}");
    assert!(locked.residual_db < plugin.residual_db, "{plugin:?} {locked:?}");
}

#[test]
#[ignore]
fn report() {
    println!("held memory per channel (samples) and the switch-on cost:");
    for spec in LINEUP {
        let e = spec.build(55.0);
        println!("  {:<40} {:>7} samples = {:>5.0} KB", e.name(), e.held_samples(), e.held_samples() as f32 * 4.0 / 1024.0);
    }
    for &f0 in &NOTES {
        println!("\n=== note {f0} Hz ===");
        for spec in LINEUP {
            let mut e = spec.build(f0);
            let target = f0 * spec.ratio();
            let s = trial(e.as_mut(), f0, target);
            println!(
                "{:>6.1} Hz -> {:>6.1} Hz  {:<36} resid {:>7.1} dB  ripple {:>5.2} dB  click {:.5}  level {:>6.1} dB  off {:.2}",
                f0,
                target,
                e.name(),
                s.residual_db,
                s.ripple_db,
                s.click,
                s.level_db,
                s.off_ratio
            );
        }
    }
}

#[test]
#[ignore]
fn timing() {
    for spec in LINEUP {
        let mut e = spec.build(55.0);
        for i in 0..samples(1.0) {
            e.push(bass(i, 55.0));
        }
        let t0 = Instant::now();
        e.freeze();
        let freeze_us = t0.elapsed().as_secs_f64() * 1e6;
        let t1 = Instant::now();
        let n = samples(10.0);
        let mut acc = 0.0f32;
        for _ in 0..n {
            acc += e.push(0.0);
        }
        let ns = t1.elapsed().as_secs_f64() * 1e9 / n as f64;
        println!("{:<40} {:>7.1} ns/sample  switch-on {:>9.1} us  (checksum {acc:.3})", e.name(), ns, freeze_us);
    }
    let buf: Vec<f32> = (0..samples(0.5)).map(|i| bass(i, 41.2)).collect();
    let t = Instant::now();
    let mut p = 0.0;
    for _ in 0..100 {
        p += estimate_period(&buf);
    }
    println!("estimate_period on 0.5 s: {:.2} ms per call (checksum {p:.1})", t.elapsed().as_secs_f64() * 1e3 / 100.0);
}
