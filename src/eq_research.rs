//! Graphic EQ research prototype (ADR 0043). Test-only: nothing here is wired into the plugin,
//! and the shipped `Eq` in `pedals.rs` (ADR 0010) is unchanged. It measures the seven-band
//! graphic EQ and three options against it: bass-first band centres, a proportional-Q slope
//! (a band narrows as it boosts, as gyrator bands do), and a pre-warp that solves the slider
//! gains so the summed response lands on each slider at its own centre. It also measures a
//! saturating gyrator core for harmonics, and the cost of each option.
//! Run with `cargo test --release --lib eq_research -- --nocapture` to see the numbers.
#![cfg(test)]

use crate::dsp::{Biquad, Coeffs};
use crate::pedals::{eq_band, EQ_BANDS, EQ_BANDS_HZ, EQ_Q, EQ_RANGE_DB};
use std::f32::consts::TAU;
use std::time::Instant;

const SR: f32 = 48_000.0;
const TRIALS: usize = 500;

/// A band layout: where the bands sit, their Q at 0 dB, and how Q moves with gain.
#[derive(Clone, Copy, Debug)]
pub struct Layout {
    pub name: &'static str,
    pub centres: [f32; EQ_BANDS],
    pub q: f32,
    /// Q = q * 10^(slope * gain_db / 20). 0 is constant-Q; positive narrows the boosts.
    pub slope: f32,
}

/// The shipped layout (ADR 0010).
pub const CURRENT: Layout = Layout { name: "current 50..10k, Q1.4", centres: EQ_BANDS_HZ, q: EQ_Q, slope: 0.0 };
/// Bass-first centres, each about 1.3 octaves from the next, so no two neighbours share a band.
pub const BASS_CENTRES: [f32; EQ_BANDS] = [40.0, 100.0, 250.0, 630.0, 1_600.0, 4_000.0, 10_000.0];
pub const BASS_Q14: Layout = Layout { name: "bass centres, Q1.4", centres: BASS_CENTRES, q: EQ_Q, slope: 0.0 };
pub const BASS_Q10: Layout = Layout { name: "bass centres, Q1.0", centres: BASS_CENTRES, q: 1.0, slope: 0.0 };
pub const BASS_PROP: Layout = Layout { name: "bass centres, prop-Q 0.5", centres: BASS_CENTRES, q: EQ_Q, slope: 0.5 };
pub const LAYOUTS: [Layout; 4] = [CURRENT, BASS_Q10, BASS_Q14, BASS_PROP];

impl Layout {
    fn coeffs(&self, i: usize, gain_db: f32) -> Coeffs {
        let q = self.q * 10f32.powf(self.slope * gain_db / 20.0);
        Coeffs::peaking(SR, self.centres[i], q, gain_db)
    }

    /// The summed response in dB at `f` for slider gains `g`: the filters multiply, so the dB add.
    fn response_db(&self, g: &[f32; EQ_BANDS], f: f32) -> f32 {
        (0..EQ_BANDS).map(|i| self.coeffs(i, g[i]).magnitude_db(SR, f)).sum()
    }

    /// The biquads for slider gains `g`.
    fn bands(&self, g: &[f32; EQ_BANDS]) -> Vec<Biquad> {
        (0..EQ_BANDS).map(|i| Biquad::new(self.coeffs(i, g[i]))).collect()
    }
}

/// Solves the slider gains so the summed response at each centre equals its target in dB.
/// Gauss-Seidel sweeps; each band's own peak is its gain, so the loop converges quickly.
pub fn prewarp(l: &Layout, targets: &[f32; EQ_BANDS]) -> [f32; EQ_BANDS] {
    prewarp_limited(l, targets, 2.0 * EQ_RANGE_DB)
}

/// `prewarp` with the slider limit (dB) given, so the ADR can show how much range it needs.
pub fn prewarp_limited(l: &Layout, targets: &[f32; EQ_BANDS], limit: f32) -> [f32; EQ_BANDS] {
    let mut g = *targets;
    for _ in 0..24 {
        let mut worst = 0.0f32;
        for i in 0..EQ_BANDS {
            let err = targets[i] - l.response_db(&g, l.centres[i]);
            worst = worst.max(err.abs());
            g[i] = (g[i] + err).clamp(-limit, limit);
        }
        if worst < 0.01 {
            break;
        }
    }
    g
}

/// A deterministic generator, so the numbers in the ADR can be reproduced.
struct Lcg(u64);

impl Lcg {
    /// A value in [0, 1).
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) as f32 / (1u64 << 31) as f32
    }

    /// Slider gains, each uniform in the EQ's range.
    fn sliders(&mut self) -> [f32; EQ_BANDS] {
        std::array::from_fn(|_| (self.next() * 2.0 - 1.0) * EQ_RANGE_DB)
    }
}

/// 20 Hz to 20 kHz on a log grid of 400 points.
fn grid() -> impl Iterator<Item = f32> {
    (0..=400).map(|k| 20.0 * 1000f32.powf(k as f32 / 400.0))
}

/// The amplitude of the tone at `f` in `y`, with `y` holding a whole number of its cycles.
fn tone_amp(y: &[f32], f: f32) -> f32 {
    let (mut re, mut im) = (0f64, 0f64);
    for (n, &v) in y.iter().enumerate() {
        let p = TAU as f64 * f as f64 * n as f64 / SR as f64;
        re += v as f64 * p.cos();
        im += v as f64 * p.sin();
    }
    (2.0 * (re * re + im * im).sqrt() / y.len() as f64) as f32
}

/// The gyrator core: the linear bands, then a tanh stage whose knee is `drive` (0 is linear).
fn run_in_place(bands: &mut [Biquad], drive: f32, x: &mut [f32]) {
    for s in x.iter_mut() {
        let y = bands.iter_mut().fold(*s, |v, b| b.process(v));
        *s = if drive > 0.0 { drive * (y / drive).tanh() } else { y };
    }
}

/// Summed error at the centres (dB) for random sliders: the max and the mean over trials.
fn centre_error(l: &Layout, warp: bool) -> (f32, f32, f32) {
    let mut rng = Lcg(0x5EED_0043);
    let (mut worst, mut total, mut max_g) = (0f32, 0f64, 0f32);
    for _ in 0..TRIALS {
        let t = rng.sliders();
        let g = if warp { prewarp(l, &t) } else { t };
        max_g = max_g.max(g.iter().fold(0f32, |m, v| m.max(v.abs())));
        for i in 0..EQ_BANDS {
            let err = (t[i] - l.response_db(&g, l.centres[i])).abs();
            worst = worst.max(err);
            total += err as f64;
        }
    }
    (worst, (total / (TRIALS * EQ_BANDS) as f64) as f32, max_g)
}

#[test]
fn current_layout_matches_the_shipped_bands() {
    for i in 0..EQ_BANDS {
        for g in [-15.0, -3.0, 0.0, 6.0, 15.0] {
            assert_eq!(CURRENT.coeffs(i, g), eq_band(SR, i, g), "band {i} at {g} dB");
        }
    }
}

#[test]
fn summed_error_at_the_centres() {
    eprintln!("\n-- summed response at the centres vs the slider, {TRIALS} random sets --");
    eprintln!("{:<26} {:>10} {:>10} {:>10} {:>10} {:>10}", "layout", "raw max", "raw mean", "warp max", "warp mean", "warp |g|");
    for l in LAYOUTS {
        let (rmax, rmean, _) = centre_error(&l, false);
        let (wmax, wmean, wg) = centre_error(&l, true);
        eprintln!("{:<26} {:>9.2}dB {:>9.2}dB {:>9.3}dB {:>9.3}dB {:>8.1}dB", l.name, rmax, rmean, wmax, wmean, wg);
        if l.centres != CURRENT.centres {
            assert!(wmax < 0.1, "{}: pre-warp leaves {wmax} dB", l.name);
        }
    }
    // How much slider range the pre-warp needs: the same sets with the limit lifted.
    eprintln!("-- pre-warp with the slider limit lifted (residual max over the same sets) --");
    for l in LAYOUTS {
        for limit in [30.0f32, 45.0, 60.0] {
            let mut rng = Lcg(0x5EED_0043);
            let mut worst = 0f32;
            let mut max_g = 0f32;
            for _ in 0..TRIALS {
                let t = rng.sliders();
                let g = prewarp_limited(&l, &t, limit);
                max_g = max_g.max(g.iter().fold(0f32, |m, v| m.max(v.abs())));
                for i in 0..EQ_BANDS {
                    worst = worst.max((t[i] - l.response_db(&g, l.centres[i])).abs());
                }
            }
            eprintln!("{:<26} limit {:>4.0} dB: residual max {:>7.3} dB, |g| used {:>5.1} dB", l.name, limit, worst, max_g);
        }
    }
}

#[test]
fn low_end_tracking_to_25_hz() {
    eprintln!("\n-- lowest band only, gain in dB at 25 / 30 / 40 / 50 Hz --");
    for l in LAYOUTS {
        let lowest = l.centres[0];
        for gain in [15.0f32, -15.0] {
            let mut g = [0.0; EQ_BANDS];
            g[0] = gain;
            let at = |f: f32| l.response_db(&g, f);
            eprintln!(
                "{:<26} centre {:>5.0} Hz {:>+5.0} dB: {:>+6.2} {:>+6.2} {:>+6.2} {:>+6.2}",
                l.name, lowest, gain, at(25.0), at(30.0), at(40.0), at(50.0)
            );
        }
    }
}

#[test]
fn full_boost_and_cut_headroom() {
    eprintln!("\n-- every slider at +15 / -15: summed response extremes over 20 Hz..20 kHz --");
    for l in LAYOUTS {
        let up = [EQ_RANGE_DB; EQ_BANDS];
        let down = [-EQ_RANGE_DB; EQ_BANDS];
        let peak_up = grid().map(|f| (l.response_db(&up, f), f)).fold((f32::MIN, 0.0), |a, b| if b.0 > a.0 { b } else { a });
        let min_down = grid().map(|f| (l.response_db(&down, f), f)).fold((f32::MAX, 0.0), |a, b| if b.0 < a.0 { b } else { a });
        eprintln!(
            "{:<26} +15 all: peak {:>+6.2} dB at {:>6.0} Hz | -15 all: trough {:>+6.2} dB at {:>6.0} Hz",
            l.name, peak_up.0, peak_up.1, min_down.0, min_down.1
        );
    }
}

#[test]
fn neighbouring_boosts_add_up() {
    eprintln!("\n-- two neighbouring bands at +15 vs one band at +15 (peak over 20 Hz..20 kHz) --");
    let cases: [(&str, Layout, usize, usize); 3] = [
        ("current: 400 alone", CURRENT, 2, 2),
        ("current: 400 + 500", CURRENT, 2, 3),
        ("bass: 100 + 250", BASS_Q14, 1, 2),
    ];
    for (name, l, a, b) in cases {
        let mut g = [0.0; EQ_BANDS];
        g[a] = EQ_RANGE_DB;
        g[b] = EQ_RANGE_DB;
        let (peak, at) = grid().map(|f| (l.response_db(&g, f), f)).fold((f32::MIN, 0.0), |acc, v| if v.0 > acc.0 { v } else { acc });
        eprintln!("{name:<22} peak {peak:>+6.2} dB at {at:>6.0} Hz");
    }
}

#[test]
fn gyrator_core_harmonics() {
    eprintln!("\n-- 50 Hz tone at 0.25 (-12 dBFS) through a +15 dB 50 Hz band, 3rd-harmonic ratio --");
    let n = SR as usize;
    let mut x: Vec<f32> = (0..n).map(|i| 0.25 * (TAU * 50.0 * i as f32 / SR).sin()).collect();
    let mut g = [0.0; EQ_BANDS];
    g[0] = EQ_RANGE_DB;
    let mut thd = Vec::new();
    for drive in [0.0f32, 2.0, 1.0, 0.5] {
        let mut bands = CURRENT.bands(&g);
        let mut y = x.clone();
        run_in_place(&mut bands, drive, &mut y);
        let window = &y[n / 2..];
        let fund = tone_amp(window, 50.0);
        let third = tone_amp(window, 150.0);
        let ratio = third / fund;
        eprintln!("drive {drive:>4.1}: fundamental {fund:.3}, 3rd {third:.5}, 3rd/fund {:.2} %", ratio * 100.0);
        thd.push(ratio);
    }
    x.clear();
    assert!(thd[0] < 1e-3, "the linear bands make no harmonics");
    assert!(thd[3] > thd[1], "a tighter knee makes more harmonics");
}

#[test]
fn cost_per_sample_and_per_change() {
    // Times are only meaningful in release builds.
    let n = 480_000;
    let mut rng = Lcg(7);
    let noise: Vec<f32> = (0..n).map(|_| rng.next() * 0.5 - 0.25).collect();
    let g = [6.0, -3.0, 0.0, 2.0, 0.0, -4.0, 1.0];
    let mut bands = CURRENT.bands(&g);
    let mut buf = noise.clone();
    let t = Instant::now();
    for _ in 0..2 {
        run_in_place(&mut bands, 0.0, &mut buf);
    }
    let per_sample = t.elapsed().as_secs_f64() * 1e9 / (2 * n) as f64;
    // Coefficients for seven bands, recomputed once per 64-sample block (what a proportional-Q band needs).
    let t = Instant::now();
    let mut acc = 0.0f32;
    for k in 0..20_000 {
        let l = &BASS_PROP;
        let gk = -15.0 + (k % 31) as f32;
        for i in 0..EQ_BANDS {
            acc += l.coeffs(i, gk).magnitude_db(SR, 100.0);
        }
    }
    let per_block_set = t.elapsed().as_secs_f64() * 1e9 / 20_000.0;
    // A pre-warp is solved only when a slider moves.
    let t = Instant::now();
    let mut sink = 0.0f32;
    for k in 0..200 {
        let targets = [k as f32 % 15.0; EQ_BANDS];
        sink += prewarp(&BASS_Q14, &targets)[0];
    }
    let per_warp = t.elapsed().as_secs_f64() * 1e6 / 200.0;
    eprintln!("\n-- cost (release only): 7 bands x 2 channels, {:.2} ns per sample per channel", per_sample / 2.0);
    eprintln!("   proportional-Q set of 7 peaking coefficients + magnitude probe: {:.0} ns, per 64-sample block {:.1} ns/sample", per_block_set, per_block_set / 64.0);
    eprintln!("   pre-warp solve (24 sweeps max): {:.1} us per slider change", per_warp);
    // Keep the optimiser from removing the loops.
    assert!(acc.is_finite() && sink.is_finite() && buf.iter().all(|v| v.is_finite()));
}
