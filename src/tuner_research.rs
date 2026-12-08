//! Tuner research prototype (ADR 0049). Test-only: nothing here is wired into the plugin, and
//! `src/analyzer.rs` and `src/pitch.rs` are unchanged. It re-implements the built-in tuner's
//! tracking (ADR 0026) with the frame length, the analysis rate and the median length as
//! parameters, runs each variant on bass tones, and prints the numbers the ADR quotes. Run with
//! `cargo test --lib tuner_research -- --nocapture`.
#![cfg(test)]

use crate::analyzer::Analyzer;
use crate::pitch::{Pitch, PitchDetector};
use std::f32::consts::TAU;
use std::hint::black_box;
use std::time::Instant;

const SR: f32 = 48_000.0;
/// -55 dBFS, the analyzer's gate (`GATE_DB`).
const GATE_RMS: f32 = 0.001_778;
/// `PitchTracker::MIN_CLARITY` and `PitchTracker`'s miss limit.
const MIN_CLARITY: f32 = 0.8;
const MAX_MISSES: u32 = 4;

/// One way of running the tuner. `V0` is what ships.
#[derive(Clone, Copy, Debug)]
struct Variant {
    name: &'static str,
    frame: usize,
    hop: usize,
    median: usize,
}

const VARIANTS: [Variant; 6] = [
    Variant { name: "V0 shipped (4800, hop 800, med 5)", frame: 4800, hop: 800, median: 5 },
    Variant { name: "V1 short frame (3200)", frame: 3200, hop: 800, median: 5 },
    Variant { name: "V2 median of 3", frame: 4800, hop: 800, median: 3 },
    Variant { name: "V3 analysis at 100 Hz (hop 480)", frame: 4800, hop: 480, median: 5 },
    Variant { name: "V4 long frame (9600)", frame: 9600, hop: 800, median: 5 },
    Variant { name: "V5 median of 9", frame: 4800, hop: 800, median: 9 },
];

/// The bass frequencies the report covers: a five-string's low B, drop D, the E string, and two
/// more.
const BASS: [f32; 5] = [30.87, 36.71, 41.20, 55.00, 82.41];

/// The tracker in `PitchTracker`, with its median length as a parameter.
struct Smoother {
    recent: Vec<f32>,
    len: usize,
    misses: u32,
}

impl Smoother {
    fn new(len: usize) -> Self {
        Self { recent: Vec::with_capacity(len), len, misses: 0 }
    }

    fn median(&self) -> Option<f32> {
        if self.recent.is_empty() {
            return None;
        }
        let mut v = self.recent.clone();
        v.sort_by(|a, b| a.total_cmp(b));
        Some(v[v.len() / 2])
    }

    fn update(&mut self, reading: Option<Pitch>) -> Option<f32> {
        match reading {
            Some(p) if p.clarity >= MIN_CLARITY => {
                if let Some(m) = self.median() {
                    if (12.0 * (p.freq / m).log2()).abs() > 1.0 {
                        self.recent.clear();
                    }
                }
                if self.recent.len() == self.len {
                    self.recent.remove(0);
                }
                self.recent.push(p.freq);
                self.misses = 0;
            }
            _ => {
                self.misses += 1;
                if self.misses >= MAX_MISSES {
                    self.recent.clear();
                }
            }
        }
        self.median()
    }
}

/// Runs `v` over `x` (which starts at the note's onset) and returns (time at the end of the
/// frame in seconds, smoothed reading) for every analysis. Before the start the frame is silent,
/// as in `Analyzer`.
fn track(v: Variant, x: &[f32]) -> Vec<(f32, Option<f32>)> {
    let mut det = PitchDetector::new(v.frame, SR);
    let mut sm = Smoother::new(v.median);
    let mut frame = vec![0.0f32; v.frame];
    let mut out = vec![];
    let mut i = v.hop;
    while i <= x.len() {
        for (k, f) in frame.iter_mut().enumerate() {
            let idx = i as isize - v.frame as isize + k as isize;
            *f = if idx >= 0 { x[idx as usize] } else { 0.0 };
        }
        let rms = (frame.iter().map(|s| s * s).sum::<f32>() / v.frame as f32).sqrt();
        let reading = if rms > GATE_RMS { det.detect(&frame) } else { None };
        out.push((i as f32 / SR, sm.update(reading)));
        i += v.hop;
    }
    out
}

fn cents(a: f32, b: f32) -> f32 {
    1200.0 * (a / b).log2()
}

/// A plucked bass note: harmonic k at `1/k^tilt` (the fundamental at `fund` against the rest),
/// amplitude decaying with time constant `tau` seconds (0 for none). Starts at t = 0.
fn pluck(hz: f32, tilt: f32, fund: f32, tau: f32, seconds: f32) -> Vec<f32> {
    (0..(seconds * SR) as usize)
        .map(|i| {
            let t = i as f32 / SR;
            let env = if tau > 0.0 { (-t / tau).exp() } else { 1.0 };
            let mut v = 0.0;
            for k in 1..=8 {
                let kf = k as f32;
                let level = if k == 1 { fund } else { 1.0 };
                v += level * kf.powf(-tilt) * (TAU * kf * hz * t).sin();
            }
            0.4 * env * v / (1.0 + tilt)
        })
        .collect()
}

/// A bass string with stretched partials: harmonic k at `k * hz * sqrt(1 + b k^2)` (stiffness
/// `b`), harmonics at `1/k` with the fundamental at 0.4, and white noise at `noise` times the
/// signal's RMS, from a fixed-seed LCG so the run repeats.
fn bass_string(hz: f32, b: f32, noise: f32, seconds: f32) -> Vec<f32> {
    let clean: Vec<f32> = (0..(seconds * SR) as usize)
        .map(|i| {
            let t = i as f32 / SR;
            let mut v = 0.0;
            for k in 1..=8 {
                let kf = k as f32;
                let fk = kf * hz * (1.0 + b * kf * kf).sqrt();
                let level = if k == 1 { 0.4 } else { 1.0 };
                v += level / kf * (TAU * fk * t).sin();
            }
            0.4 * v / 2.0
        })
        .collect();
    let rms = (clean.iter().map(|s| s * s).sum::<f32>() / clean.len() as f32).sqrt();
    let mut state = 987_654_321u32;
    clean
        .iter()
        .map(|&s| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let u = (state >> 8) as f32 / (1 << 24) as f32 - 0.5; // uniform, rms 1/sqrt(12)
            s + noise * rms * u * 12f32.sqrt()
        })
        .collect()
}

/// Option S: a stretch-fitted fundamental from one long Hann-windowed spectrum. Finds each
/// partial k near k * `guess` (within 3 %), refines it by parabolic interpolation, then fits
/// (f_k / k)^2 = f0^2 (1 + B k^2) by least squares on x = k^2, y = (f_k / k)^2: the intercept
/// is f0^2, so the stretch is fitted out rather than read as pitch. Costs one FFT of four times
/// the window, so it is a measurement tool here, not a real-time candidate.
fn stretch_fit(window: &[f32], guess: f32) -> Option<f32> {
    use realfft::RealFftPlanner;
    let n = window.len();
    let size = n * 4;
    let mut planner = RealFftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(size);
    let mut input = fft.make_input_vec();
    for (i, x) in window.iter().enumerate() {
        let w = 0.5 - 0.5 * (TAU * i as f32 / n as f32).cos();
        input[i] = x * w;
    }
    let mut spec = fft.make_output_vec();
    fft.process(&mut input, &mut spec).ok()?;
    let mags: Vec<f32> = spec.iter().map(|c| c.norm()).collect();
    let bin_hz = SR / size as f32;
    let peak_max = mags.iter().skip(1).fold(0.0f32, |m, &v| m.max(v));
    let mut pts: Vec<(f32, f32)> = vec![];
    for k in 1..=8usize {
        let kf = k as f32;
        let lo = ((kf * guess * 0.97) / bin_hz).floor() as usize;
        let hi = ((kf * guess * 1.03) / bin_hz).ceil() as usize;
        if lo < 1 || hi + 1 >= mags.len() {
            break;
        }
        let mut best = lo;
        for b in lo..=hi {
            if mags[b] > mags[best] {
                best = b;
            }
        }
        if mags[best] < 0.02 * peak_max {
            continue;
        }
        let (a, b, c) = (mags[best - 1], mags[best], mags[best + 1]);
        let denom = a - 2.0 * b + c;
        let shift = if denom.abs() < 1e-12 { 0.0 } else { 0.5 * (a - c) / denom };
        let f = (best as f32 + shift) * bin_hz;
        pts.push((kf * kf, (f / kf) * (f / kf)));
    }
    if pts.len() < 2 {
        return None;
    }
    let m = pts.len() as f32;
    let sx: f32 = pts.iter().map(|p| p.0).sum();
    let sy: f32 = pts.iter().map(|p| p.1).sum();
    let sxx: f32 = pts.iter().map(|p| p.0 * p.0).sum();
    let sxy: f32 = pts.iter().map(|p| p.0 * p.1).sum();
    let denom = m * sxx - sx * sx;
    if denom.abs() < 1e-9 {
        return None;
    }
    let intercept = (sy - (m * sxy - sx * sy) / denom * sx) / m;
    (intercept > 0.0).then(|| intercept.sqrt())
}

fn pure(hz: f32, seconds: f32) -> Vec<f32> {
    (0..(seconds * SR) as usize).map(|i| 0.3 * (TAU * hz * i as f32 / SR).sin()).collect()
}

struct Stats {
    /// Mean absolute error, mean signed error (bias) and the largest absolute error, in cents.
    mean_abs: f32,
    bias: f32,
    max_abs: f32,
    /// Readings that gave no note in the window.
    none: usize,
}

fn stats(r: &[(f32, Option<f32>)], truth: f32, t0: f32, t1: f32) -> Stats {
    let mut errs = vec![];
    let mut none = 0;
    for &(t, f) in r {
        if t < t0 || t >= t1 {
            continue;
        }
        match f {
            Some(f) => errs.push(cents(f, truth)),
            None => none += 1,
        }
    }
    let n = errs.len().max(1) as f32;
    Stats {
        mean_abs: errs.iter().map(|e| e.abs()).sum::<f32>() / n,
        bias: errs.iter().sum::<f32>() / n,
        max_abs: errs.iter().fold(0.0f32, |m, e| m.max(e.abs())),
        none,
    }
}

/// Milliseconds from `from` until the reading first sits within `tol` cents of `truth`.
fn lock_ms(r: &[(f32, Option<f32>)], truth: f32, tol: f32, from: f32) -> Option<f32> {
    for &(t, f) in r {
        if t >= from {
            if let Some(f) = f {
                if cents(f, truth).abs() <= tol {
                    return Some((t - from) * 1000.0);
                }
            }
        }
    }
    None
}

/// The first time after 0.1 s, in seconds, at which a frame of the analyzer's length (100 ms,
/// ending at that time) falls below the gate, so the tuner stops reading the note.
fn gate_time(x: &[f32]) -> f32 {
    let w = 4800;
    let mut end = w;
    while end <= x.len() {
        let rms = (x[end - w..end].iter().map(|s| s * s).sum::<f32>() / w as f32).sqrt();
        if end as f32 / SR > 0.1 && rms < GATE_RMS {
            return end as f32 / SR;
        }
        end += 480;
    }
    f32::INFINITY
}

/// Microseconds for one `detect` on a frame of `frame` samples (debug build unless run with
/// `--release`; the ratios between variants are what matter).
fn detect_us(frame: usize) -> f32 {
    let mut det = PitchDetector::new(frame, SR);
    let buf: Vec<f32> = (0..frame).map(|i| 0.3 * (TAU * 41.2 * i as f32 / SR).sin()).collect();
    let n = 300;
    let t = Instant::now();
    for _ in 0..n {
        black_box(det.detect(black_box(&buf)));
    }
    t.elapsed().as_secs_f32() * 1e6 / n as f32
}

#[test]
fn variant_zero_matches_the_shipped_analyzer() {
    // The harness must be the shipped tuner, or the numbers below mean nothing.
    let x = pluck(41.20, 1.0, 0.4, 0.0, 1.5);
    let mut a = Analyzer::new(SR);
    let mut shipped = vec![];
    for &s in &x {
        if a.push(s) {
            shipped.push(a.freq());
        }
    }
    let ours: Vec<Option<f32>> = track(VARIANTS[0], &x).into_iter().map(|(_, f)| f).collect();
    assert_eq!(ours.len(), shipped.len());
    for (o, s) in ours.iter().zip(&shipped) {
        match (o, s) {
            (Some(a), Some(b)) => assert!((a - b).abs() < 1e-3, "{a} vs {b}"),
            (None, None) => {}
            _ => panic!("reading presence differs: {o:?} vs {s:?}"),
        }
    }
}

#[test]
fn tuner_research_report() {
    println!("\n== Steady pluck (fund 0.4, tilt 1), 1.0-2.5 s: mean|err| / max|err| / bias, cents ==");
    for v in VARIANTS {
        print!("{:<34}", v.name);
        for f in BASS {
            let r = track(v, &pluck(f, 1.0, 0.4, 0.0, 2.5));
            let s = stats(&r, f, 1.0, 2.5);
            print!(" {:5.2}/{:5.2}/{:+5.2}", s.mean_abs, s.max_abs, s.bias);
        }
        println!();
    }
    println!("   columns: {:?}", BASS);

    println!("\n== Steady pure sine, 1.0-2.5 s: mean|err| / max|err| / bias, cents ==");
    for v in VARIANTS {
        print!("{:<34}", v.name);
        for f in BASS {
            let r = track(v, &pure(f, 2.5));
            let s = stats(&r, f, 1.0, 2.5);
            print!(" {:5.2}/{:5.2}/{:+5.2}", s.mean_abs, s.max_abs, s.bias);
        }
        println!();
    }

    println!("\n== Realistic string (B = 2e-4 stretched partials, noise at -30 dB re signal), 1.0-2.5 s ==");
    for v in VARIANTS {
        print!("{:<34}", v.name);
        for f in BASS {
            let r = track(v, &bass_string(f, 2e-4, 0.03, 2.5));
            let s = stats(&r, f, 1.0, 2.5);
            print!(" {:5.2}/{:5.2}/{:+5.2}", s.mean_abs, s.max_abs, s.bias);
        }
        println!();
    }

    println!("\n== Stiffness B: mean signed error in cents, 1.0-2.5 s. V0 (shipped) vs option S (stretch fit, 0.4 s window at 2.5 s) ==");
    for b in [0.0f32, 1e-4, 2e-4, 5e-4] {
        print!("B={b:<7.0e} V0:");
        for f in BASS {
            let r = track(VARIANTS[0], &bass_string(f, b, 0.03, 2.5));
            print!(" {:+6.2}", stats(&r, f, 1.0, 2.5).bias);
        }
        print!("   S:");
        for f in BASS {
            let x = bass_string(f, b, 0.03, 2.5);
            let w = &x[(2.1 * SR) as usize..(2.5 * SR) as usize];
            let est = stretch_fit(w, f).map_or(f32::NAN, |e| cents(e, f));
            print!(" {est:+6.2}");
        }
        println!();
    }
    println!("   columns: {:?}", BASS);
    {
        let w = bass_string(41.20, 2e-4, 0.03, 0.4);
        let t = Instant::now();
        for _ in 0..20 {
            black_box(stretch_fit(black_box(&w), 41.20));
        }
        println!("   option S cost on a 0.4 s window (debug build): {:.0} us per call", t.elapsed().as_secs_f32() * 1e6 / 20.0);
    }

    println!("\n== Offset check: a string set +0.5 / -0.5 cents off, realistic string, 1.0-2.5 s (mean signed error) ==");
    for v in VARIANTS {
        print!("{:<34}", v.name);
        for off in [0.5f32, -0.5] {
            let f = 41.20 * 2f32.powf(off / 1200.0);
            let r = track(v, &bass_string(f, 2e-4, 0.03, 2.5));
            let s = stats(&r, f, 1.0, 2.5);
            print!("  set {:+.1}: bias {:+.2}, mean|err| {:.2} cents", off, s.bias, s.mean_abs);
        }
        println!();
    }

    println!("\n== Lock from silence: ms to within 5 / 1 cent (pluck, fund 0.4, tilt 1) ==");
    for v in VARIANTS {
        print!("{:<34}", v.name);
        for f in BASS {
            let r = track(v, &pluck(f, 1.0, 0.4, 0.0, 1.0));
            let l5 = lock_ms(&r, f, 5.0, 0.0).map_or(-1.0, |m| m);
            let l1 = lock_ms(&r, f, 1.0, 0.0).map_or(-1.0, |m| m);
            print!(" {:4.0}/{:4.0}", l5, l1);
        }
        println!();
    }

    println!("\n== String change, ms to within 5 cents of the new note (pluck, fund 0.4) ==");
    for v in VARIANTS {
        print!("{:<34}", v.name);
        for to in [30.87f32, 36.71] {
            let mut x = pluck(41.20, 1.0, 0.4, 0.0, 1.0);
            x.extend(pluck(to, 1.0, 0.4, 0.0, 1.0));
            let r = track(v, &x);
            let l = lock_ms(&r, to, 5.0, 1.0).map_or(-1.0, |m| m);
            print!("  E1->{:<5} {:5.0} ms", to, l);
        }
        println!();
    }

    println!("\n== Decay: pluck on E1 with tau 0.25 s. Last reading, dropouts before the gate, max|err| before it ==");
    let x = pluck(41.20, 1.0, 0.4, 0.25, 2.0);
    let gate = gate_time(&x);
    println!("   signal falls below -55 dBFS at {gate:.3} s");
    for v in VARIANTS {
        let r = track(v, &x);
        let last = r.iter().filter(|(_, f)| f.is_some()).map(|(t, _)| *t).fold(0.0f32, f32::max);
        let s = stats(&r, 41.20, 0.3, gate);
        println!(
            "{:<34} last reading {:.3} s, {:3} dropouts in 0.3 s..gate, max|err| {:5.2} cents",
            v.name, last, s.none, s.max_abs
        );
    }

    println!("\n== Cost of one detect() on a frame (debug build; the frame grows with the variant) ==");
    for v in VARIANTS {
        let us = detect_us(v.frame);
        // Readings per second times the cost per reading, as a share of one core.
        let share = us * (SR / v.hop as f32) / 1e6 * 100.0;
        println!("{:<34} {:7.1} us per call, {:5.2} % of a core at {:.0} readings/s", v.name, us, share, SR / v.hop as f32);
    }

    println!("\n== Strobe arithmetic: beat rate at a harmonic h for an error of 0.5 cents ==");
    for f in BASS {
        let base = f * (2f32.powf(0.5 / 1200.0) - 1.0);
        println!("   {f:6.2} Hz: fundamental {:.4} Hz ({:.0} s per beat), 8th harmonic {:.4} Hz ({:.1} s per beat)",
            base, 1.0 / base, 8.0 * base, 1.0 / (8.0 * base));
    }

    println!("\n== Reference pitch: the cents a note at 440 Hz shows against a reference ==");
    for reference in [432.0f32, 440.0, 442.0, 444.0] {
        println!("   A = {reference:.0} Hz: 440 Hz shows {:+.2} cents", cents(440.0, reference));
    }
}

#[test]
fn research_numbers_are_sane() {
    // The shipped tracker follows every bass note in the table to within a few cents.
    for f in BASS {
        let r = track(VARIANTS[0], &pluck(f, 1.0, 0.4, 0.0, 2.5));
        let s = stats(&r, f, 1.0, 2.5);
        assert_eq!(s.none, 0, "{f} Hz dropped out while steady");
        assert!(s.max_abs < 5.0, "{f} Hz: max error {} cents", s.max_abs);
    }
}
