//! Test-only research prototype for a multiband compressor (ADR 0056). Nothing here is built into
//! the plugin. The filters are f64 copies written for measurement, so the module needs nothing
//! from `dsp::Coeffs` (whose fields are private). The compressor's gain computer and the RMS
//! calibration are the plugin's own (`comp_gain_db`, `COMP_RMS_CAL_DB`), so the numbers apply to
//! the real curve.
//!
//! Run: `cargo test --lib multiband_research -- --nocapture` (add `--release` for the timings).

use crate::pedals::{comp_gain_db, COMP_RMS_CAL_DB};
use std::f64::consts::{FRAC_1_SQRT_2, PI};

const FS: f64 = 48_000.0;
/// The Butterworth Q of each stage of a fourth-order Linkwitz-Riley crossover.
const Q: f64 = FRAC_1_SQRT_2;
/// The ratio and input gain the single compressor uses today (ADR 0026).
const RATIO: f32 = 4.0;
const INPUT_DB: f64 = 6.0;

type C2 = (f64, f64);

fn add(a: C2, b: C2) -> C2 {
    (a.0 + b.0, a.1 + b.1)
}
fn mul(a: C2, b: C2) -> C2 {
    (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
}
fn scale(a: C2, k: f64) -> C2 {
    (a.0 * k, a.1 * k)
}
fn div(a: C2, b: C2) -> C2 {
    let d = b.0 * b.0 + b.1 * b.1;
    mul(a, (b.0 / d, -b.1 / d))
}

/// A biquad's normalised coefficients (RBJ cookbook, Q given).
#[derive(Clone, Copy, Debug)]
struct Co {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

/// cos and alpha for a centre frequency and Q.
fn cs(f: f64, q: f64) -> (f64, f64) {
    let w = 2.0 * PI * f / FS;
    (w.cos(), w.sin() / (2.0 * q))
}

impl Co {
    fn norm(b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) -> Self {
        Self { b0: b0 / a0, b1: b1 / a0, b2: b2 / a0, a1: a1 / a0, a2: a2 / a0 }
    }
    fn lp(f: f64) -> Self {
        let (c, al) = cs(f, Q);
        let s = (1.0 - c) / 2.0;
        Self::norm(s, 2.0 * s, s, 1.0 + al, -2.0 * c, 1.0 - al)
    }
    fn hp(f: f64) -> Self {
        let (c, al) = cs(f, Q);
        let s = (1.0 + c) / 2.0;
        Self::norm(s, -2.0 * s, s, 1.0 + al, -2.0 * c, 1.0 - al)
    }
    /// The second-order allpass that equals the LR4 lowpass plus the LR4 highpass at `f`
    /// (B^2 + H^2 = D(-s)/D(s) for the Butterworth D). One biquad, not two.
    fn ap(f: f64) -> Self {
        let (c, al) = cs(f, Q);
        Self::norm(1.0 - al, -2.0 * c, 1.0 + al, 1.0 + al, -2.0 * c, 1.0 - al)
    }
    /// H(e^{jw}) at `f` Hz.
    fn resp(&self, f: f64) -> C2 {
        let w = 2.0 * PI * f / FS;
        let z1 = (w.cos(), -w.sin());
        let z2 = ((2.0 * w).cos(), -(2.0 * w).sin());
        let num = add(add((self.b0, 0.0), scale(z1, self.b1)), scale(z2, self.b2));
        let den = add(add((1.0, 0.0), scale(z1, self.a1)), scale(z2, self.a2));
        div(num, den)
    }
}

/// A transposed direct form II biquad in f64.
#[derive(Clone, Copy)]
struct Bq {
    c: Co,
    z1: f64,
    z2: f64,
}

impl Bq {
    fn new(c: Co) -> Self {
        Self { c, z1: 0.0, z2: 0.0 }
    }
    #[inline]
    fn run(&mut self, x: f64) -> f64 {
        let y = self.c.b0 * x + self.z1;
        self.z1 = self.c.b1 * x - self.c.a1 * y + self.z2;
        self.z2 = self.c.b2 * x - self.c.a2 * y;
        y
    }
}

/// The crossover layouts compared. Each band is a cascade of biquads.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Scheme {
    /// Today's Split: one LR4 crossover at 150 Hz.
    Two,
    /// Two LR4 crossovers at 150 Hz and 1.5 kHz, bands summed without phase correction.
    ThreeNaive,
    /// The same, with the low band passed through the upper crossover's allpass, so the sum is flat.
    ThreeCorrected,
}

const F_LOW: f64 = 150.0;
const F_HIGH: f64 = 1500.0;

fn bands(s: Scheme) -> Vec<Vec<Co>> {
    let (l1, h1) = (Co::lp(F_LOW), Co::hp(F_LOW));
    match s {
        Scheme::Two => vec![vec![l1, l1], vec![h1, h1]],
        Scheme::ThreeNaive | Scheme::ThreeCorrected => {
            let (l2, h2) = (Co::lp(F_HIGH), Co::hp(F_HIGH));
            let low = if s == Scheme::ThreeCorrected {
                vec![l1, l1, Co::ap(F_HIGH)]
            } else {
                vec![l1, l1]
            };
            vec![low, vec![h1, h1, l2, l2], vec![h1, h1, h2, h2]]
        }
    }
}

/// The summed response of a scheme at `f`, in dB and as a phase.
fn sum_response(s: Scheme, f: f64) -> C2 {
    bands(s).iter().fold((0.0, 0.0), |acc, band| {
        let h = band.iter().fold((1.0, 0.0), |p, c| mul(p, c.resp(f)));
        add(acc, h)
    })
}

fn mag_db(h: C2) -> f64 {
    20.0 * (h.0 * h.0 + h.1 * h.1).sqrt().max(1e-12).log10()
}

/// Peak-to-peak of the summed magnitude over 25 Hz to 4 kHz, log-spaced, in dB.
fn ripple_db(s: Scheme) -> f64 {
    let grid: Vec<f64> = (0..400).map(|i| 25.0 * (4000.0f64 / 25.0).powf(i as f64 / 399.0)).collect();
    let mags: Vec<f64> = grid.iter().map(|&f| mag_db(sum_response(s, f))).collect();
    let max = mags.iter().cloned().fold(f64::MIN, f64::max);
    let min = mags.iter().cloned().fold(f64::MAX, f64::min);
    max - min
}

/// Group delay of the summed response at `f`, in milliseconds (a time shift, not added latency).
fn group_delay_ms(s: Scheme, f: f64) -> f64 {
    let d = f * 1e-3;
    let phase = |x: f64| {
        let h = sum_response(s, x);
        h.1.atan2(h.0)
    };
    let mut dphi = phase(f + d) - phase(f - d);
    while dphi > PI {
        dphi -= 2.0 * PI;
    }
    while dphi < -PI {
        dphi += 2.0 * PI;
    }
    let dw = 2.0 * PI * (2.0 * d) / FS;
    // dphi / dw is in samples; convert to milliseconds.
    -dphi / dw * 1000.0 / FS
}

/// A bass note with a fundamental at 41.2 Hz (E1) and three harmonics, plus a 3 kHz slap:
/// a 30 ms decaying burst every 500 ms from 1 s on.
fn bass_with_slaps(secs: f64) -> Vec<f64> {
    let n = (secs * FS) as usize;
    (0..n)
        .map(|i| {
            let t = i as f64 / FS;
            let low: f64 = (1..=4).map(|h| (1.0 / h as f64) * (2.0 * PI * 41.2 * h as f64 * t).sin()).sum::<f64>() * 0.1;
            let high = if t >= 1.0 {
                let k = ((t - 1.0) / 0.5).floor();
                let dt = t - (1.0 + k * 0.5);
                0.5 * (-dt / 0.03).exp() * (2.0 * PI * 3000.0 * dt).sin()
            } else {
                0.0
            };
            low + high
        })
        .collect()
}

/// Runs a scheme through per-band compressors. `linked` takes one detector from the full
/// signal and applies its gain to every band; otherwise each band has its own detector. Each
/// detector is a 20 ms mean square (ADR 0026), the reduction is smoothed in dB with a 5 ms
/// attack and 200 ms release, and the curve is the plugin's `comp_gain_db`.
/// Returns each band's reduction trace in dB and the summed output.
fn simulate(s: Scheme, linked: bool, x: &[f64]) -> (Vec<Vec<f64>>, Vec<f64>) {
    let bank = bands(s);
    let nb = bank.len();
    let mut st: Vec<Vec<Bq>> = bank.iter().map(|b| b.iter().map(|c| Bq::new(*c)).collect()).collect();
    let k_ms = 1.0 - (-1.0 / (0.020 * FS)).exp();
    let a_att = 1.0 - (-1.0 / (0.005 * FS)).exp();
    let a_rel = 1.0 - (-1.0 / (0.200 * FS)).exp();
    // Detectors: one per band, then one for the full signal (index nb).
    let mut ms = vec![0.0f64; nb + 1];
    let mut gr = vec![0.0f64; nb];
    let mut grs: Vec<Vec<f64>> = vec![Vec::with_capacity(x.len()); nb];
    let mut ys = vec![0.0f64; nb];
    let mut out = Vec::with_capacity(x.len());
    for &xi in x {
        for (b, bq) in st.iter_mut().enumerate() {
            let mut v = xi;
            for f in bq.iter_mut() {
                v = f.run(v);
            }
            ys[b] = v;
        }
        ms[nb] += k_ms * (xi * xi - ms[nb]);
        for b in 0..nb {
            ms[b] += k_ms * (ys[b] * ys[b] - ms[b]);
        }
        let mut sum = 0.0;
        for b in 0..nb {
            let det = if linked { ms[nb] } else { ms[b] };
            let level = 10.0 * (det + 1e-12).log10() + COMP_RMS_CAL_DB as f64 + INPUT_DB;
            let target = comp_gain_db(level as f32, RATIO) as f64;
            let a = if target < gr[b] { a_att } else { a_rel };
            gr[b] += a * (target - gr[b]);
            grs[b].push(gr[b]);
            sum += ys[b] * 10f64.powf(gr[b] / 20.0);
        }
        out.push(sum);
    }
    (grs, out)
}

fn peak_to_peak(v: &[f64]) -> f64 {
    let max = v.iter().cloned().fold(f64::MIN, f64::max);
    let min = v.iter().cloned().fold(f64::MAX, f64::min);
    max - min
}

fn mean(v: &[f64]) -> f64 {
    v.iter().sum::<f64>() / v.len() as f64
}

const SCHEMES: [Scheme; 3] = [Scheme::Two, Scheme::ThreeNaive, Scheme::ThreeCorrected];

#[test]
fn crossover_sums_flat_only_with_phase_correction() {
    println!("scheme           ripple (dB, 25 Hz-4 kHz)");
    for s in SCHEMES {
        println!("{:<16} {:.3}", format!("{s:?}"), ripple_db(s));
    }
    assert!(ripple_db(Scheme::Two) < 0.01, "LR4 two-band sum must be flat");
    assert!(ripple_db(Scheme::ThreeCorrected) < 0.01, "allpass-corrected three-band sum must be flat");
    // The uncorrected sum is nearly flat in magnitude; its error is in phase (see the group delay test).
    assert!(ripple_db(Scheme::ThreeNaive) > 0.05, "uncorrected three-band sum has some magnitude ripple");
}

#[test]
fn group_delay_by_scheme() {
    let freqs = [41.2, 82.4, 150.0, 500.0, 1500.0];
    println!("scheme           group delay (ms) at 41, 82, 150, 500, 1500 Hz");
    for s in SCHEMES {
        let row: Vec<String> = freqs.iter().map(|&f| format!("{:.2}", group_delay_ms(s, f))).collect();
        println!("{:<16} {}", format!("{s:?}"), row.join("  "));
    }
    // The sum is a few ms of frequency-dependent shift at bass, never added latency: the
    // filters have no lookahead, so the host sees zero samples.
    assert!(group_delay_ms(Scheme::ThreeCorrected, 41.2).abs() < 10.0);
}

#[test]
fn linked_or_separate_detection_on_a_slap() {
    let x = bass_with_slaps(5.0);
    println!("scheme           detect    low GR p2p  low GR mean  high GR p2p  high GR mean  (dB, after 1.5 s)");
    let mut report = Vec::new();
    for linked in [true, false] {
        let (grs, _) = simulate(Scheme::ThreeCorrected, linked, &x);
        let from = (1.5 * FS) as usize;
        let low = &grs[0][from..];
        let high = &grs[2][from..];
        let label = if linked { "linked" } else { "separate" };
        println!(
            "ThreeCorrected   {label:<8}  {:>10.2}  {:>11.2}  {:>11.2}  {:>12.2}",
            peak_to_peak(low),
            mean(low),
            peak_to_peak(high),
            mean(high)
        );
        report.push((peak_to_peak(low), peak_to_peak(high)));
    }
    let (linked_low, _) = report[0];
    let (separate_low, separate_high) = report[1];
    assert!(separate_low < 0.5, "separate detection keeps the lows steady");
    assert!(linked_low > separate_low + 1.0, "linked detection moves the lows with the slap");
    assert!(separate_high > 3.0, "the top band still breathes on its own detector");
}

#[test]
fn cpu_cost_by_scheme() {
    // Biquads per channel per sample. A biquad (transposed direct form II) is 5 multiplies and
    // 4 adds. Each band also has a one-pole detector and a gain computer, shared across schemes
    // in cost, so they are counted once per band below.
    println!("scheme           biquads  mul/add per sample (per channel)  bands");
    for s in SCHEMES {
        let bank = bands(s);
        let biquads: usize = bank.iter().map(|b| b.len()).sum();
        println!("{:<16} {:>7}  {:>6} / {:<6}                  {}", format!("{s:?}"), biquads, biquads * 5, biquads * 4, bank.len());
    }
    // Timing: best of three runs over 10 s of signal, so the figures compare the schemes.
    // Only meaningful with --release.
    let x = bass_with_slaps(10.0);
    println!("scheme           linked  ms per 10 s of audio (best of 3)");
    for s in SCHEMES {
        for linked in [true, false] {
            let mut best = f64::MAX;
            for _ in 0..3 {
                let t0 = std::time::Instant::now();
                let (_, out) = simulate(s, linked, &x);
                best = best.min(t0.elapsed().as_secs_f64() * 1000.0);
                assert!(out.iter().all(|v| v.is_finite()));
            }
            println!("{:<16} {:<6}  {:.1}", format!("{s:?}"), linked, best);
        }
    }
}
