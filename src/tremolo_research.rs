//! Tremolo research prototype (ADR 0044). Test-only: nothing here is wired into the plugin, and
//! the shipped `Tremolo` in `effects.rs` is unchanged. It measures the shipped tremolo (sine and
//! square, with the envelope of a bass tone and a top tone), then prototypes an optical (LDR)
//! response with an asymmetric rise and recovery, a bass-safe split at a crossover (lows steady,
//! pulsing, or opposite: the harmonic tremolo), a stereo phase offset (auto-pan), tempo-synced
//! rates, the phase accumulation's drift, and the cost of each option.
//! Run with `cargo test --lib tremolo_research -- --nocapture`.
#![cfg(test)]

use crate::dsp::{one_pole, Biquad, Coeffs};
use crate::effects::{tremolo_gain, Tremolo, TremoloSettings};
use std::f32::consts::TAU;
use std::time::Instant;

const SR: f32 = 48_000.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    Sine,
    Square,
    /// An LED drive through an LDR: the light rises fast (`attack_s`) and falls back slowly (`release_s`).
    Optical { attack_s: f32, release_s: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Low {
    /// The lows pulse with the top (what the split does today when it's left out).
    Pulse,
    /// The lows stay steady and only the top pulses.
    Steady,
    /// The lows pulse against the top: the harmonic tremolo.
    Opposite,
}

#[derive(Clone, Copy, Debug)]
struct Cfg {
    shape: Shape,
    rate_hz: f32,
    depth: f32,
    /// Crossover of the split (a low-pass, the highs are the input minus it), or None for full band.
    split_hz: Option<f32>,
    /// Fourth-order (two cascaded Butterworth sections) instead of second-order.
    fourth: bool,
    /// Linkwitz-Riley 4th-order: the low-pass and the high-pass are each filtered separately, so the
    /// two bands sum to a flat magnitude with no leak of the bass into the top band.
    lr4: bool,
    low: Low,
    /// Phase of the right channel in LFO cycles: 0 is mono, 0.5 is opposite (auto-pan).
    r_phase: f32,
}

const BASE: Cfg = Cfg { shape: Shape::Sine, rate_hz: 4.0, depth: 0.6, split_hz: None, fourth: false, lr4: false, low: Low::Pulse, r_phase: 0.0 };

/// The prototype. Its sine and square match `effects::tremolo_gain` (checked below); the optical
/// shape has an LDR state per channel. With a split, the input is low-passed; the highs are the
/// input minus the low band, so at unit gains the output equals the input exactly.
struct Trem {
    cfg: Cfg,
    phase: f32,
    light: [f32; 2],
    attack: f32,
    release: f32,
    lp: [Vec<Biquad>; 2],
    hp: [Vec<Biquad>; 2],
}

impl Trem {
    fn new(cfg: Cfg) -> Self {
        let (attack, release) = match cfg.shape {
            Shape::Optical { attack_s, release_s } => (one_pole(SR, attack_s), one_pole(SR, release_s)),
            _ => (1.0, 1.0),
        };
        let qs: &[f32] = match (cfg.lr4, cfg.fourth) {
            (true, _) => &[0.7071, 0.7071],
            (false, true) => &[0.5412, 1.3066],
            _ => &[0.7071],
        };
        let lp = || -> Vec<Biquad> {
            match cfg.split_hz {
                Some(fc) => qs.iter().map(|&q| Biquad::new(Coeffs::lowpass(SR, fc, q))).collect(),
                None => Vec::new(),
            }
        };
        let hp = || -> Vec<Biquad> {
            match cfg.split_hz {
                Some(fc) if cfg.lr4 => qs.iter().map(|&q| Biquad::new(Coeffs::highpass(SR, fc, q))).collect(),
                _ => Vec::new(),
            }
        };
        Self { cfg, phase: 0.0, light: [0.0; 2], attack, release, lp: [lp(), lp()], hp: [hp(), hp()] }
    }

    /// Advances the LFO and returns each channel's dip amount `m` (0 = no dip, 1 = the full depth).
    fn tick(&mut self) -> [f32; 2] {
        self.phase = (self.phase + self.cfg.rate_hz / SR).fract();
        let mut m = [0.0; 2];
        for ch in 0..2 {
            let p = (self.phase + if ch == 1 { self.cfg.r_phase } else { 0.0 }).fract();
            let sn = (TAU * p).sin();
            m[ch] = match self.cfg.shape {
                Shape::Sine => 0.5 + 0.5 * sn,
                Shape::Square => 0.5 + 0.5 * (6.0 * sn).tanh(),
                Shape::Optical { .. } => {
                    let target = 0.5 + 0.5 * sn;
                    let k = if target > self.light[ch] { self.attack } else { self.release };
                    self.light[ch] += k * (target - self.light[ch]);
                    self.light[ch]
                }
            };
        }
        m
    }

    fn process(&mut self, x: [f32; 2]) -> [f32; 2] {
        let m = self.tick();
        let mut out = [0.0; 2];
        for ch in 0..2 {
            let g_high = 1.0 - self.cfg.depth * m[ch];
            if self.lp[ch].is_empty() {
                out[ch] = x[ch] * g_high;
                continue;
            }
            let mut low = x[ch];
            for st in &mut self.lp[ch] {
                low = st.process(low);
            }
            let high = if self.cfg.lr4 {
                let mut h = x[ch];
                for st in &mut self.hp[ch] {
                    h = st.process(h);
                }
                h
            } else {
                x[ch] - low
            };
            let g_low = match self.cfg.low {
                Low::Steady => 1.0,
                Low::Pulse => g_high,
                Low::Opposite => 1.0 - self.cfg.depth * (1.0 - m[ch]),
            };
            out[ch] = low * g_low + high * g_high;
        }
        out
    }
}

fn tone(f: f32) -> impl Fn(usize) -> f32 {
    move |i| 0.5 * (TAU as f64 * f as f64 * i as f64 / SR as f64).sin() as f32
}

/// The prototype's left-channel output for `secs` of `input`.
fn run(cfg: Cfg, secs: f32, input: impl Fn(usize) -> f32) -> [Vec<f32>; 2] {
    let mut t = Trem::new(cfg);
    let n = (secs * SR) as usize;
    let (mut l, mut r) = (Vec::with_capacity(n), Vec::with_capacity(n));
    for i in 0..n {
        let x = input(i);
        let y = t.process([x, x]);
        l.push(y[0]);
        r.push(y[1]);
    }
    [l, r]
}

/// The shipped tremolo's left output for `secs` of `input`.
fn run_shipped(rate_hz: f32, depth: f32, square: bool, secs: f32, input: impl Fn(usize) -> f32) -> Vec<f32> {
    let mut t = Tremolo::new(SR);
    t.set(&TremoloSettings { on: true, rate_hz, depth, square });
    let n = (secs * SR) as usize;
    (0..n)
        .map(|i| {
            let x = input(i);
            let mut f = [x, x];
            t.process(&mut f, 1);
            f[0]
        })
        .collect()
}

/// The amplitude envelope of the tone at `f` in `y`: a sliding quadrature sum over one tone
/// cycle, so it follows the amplitude and not the phase. A longer window smears a 4 Hz LFO
/// (a 2-cycle window at 41 Hz read the -8 dB dip as -7.4 dB).
fn envelope(y: &[f32], f: f32) -> Vec<f32> {
    let n = ((SR / f).round() as usize).max(2);
    let w = TAU as f64 * f as f64 / SR as f64;
    let (mut c, mut s) = (0.0f64, 0.0f64);
    let mut out = vec![0.0f32; y.len()];
    for i in 0..y.len() {
        let v = y[i] as f64;
        c += v * (w * i as f64).cos();
        s += v * (w * i as f64).sin();
        if i >= n {
            let j = i - n;
            let vj = y[j] as f64;
            c -= vj * (w * j as f64).cos();
            s -= vj * (w * j as f64).sin();
        }
        out[i] = (2.0 / n as f64 * (c * c + s * s).sqrt()) as f32;
    }
    out
}

/// The envelope's min and max after 2 s of warm-up.
fn swing(y: &[f32], f: f32) -> (f32, f32) {
    let env = envelope(y, f);
    let s = &env[(2.0 * SR) as usize..];
    (s.iter().cloned().fold(f32::MAX, f32::min), s.iter().cloned().fold(f32::MIN, f32::max))
}

/// The envelope's swing in dB, 20 log10 (min / max): 0 is steady, -8 is the 0.6 depth.
fn swing_db(y: &[f32], f: f32) -> f32 {
    let (lo, hi) = swing(y, f);
    20.0 * (lo / hi).log10()
}

fn pearson(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len() as f32;
    let (ma, mb) = (a.iter().sum::<f32>() / n, b.iter().sum::<f32>() / n);
    let (mut sab, mut saa, mut sbb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        sab += (x - ma) * (y - mb);
        saa += (x - ma) * (x - ma);
        sbb += (y - mb) * (y - mb);
    }
    sab / (saa * sbb).sqrt()
}

/// Dip and recovery times, in ms, between 90 % and 10 % of the gain `g`, which holds at least
/// three cycles of `period` samples. The dip runs from the top of the gain to its bottom; the
/// recovery runs back up.
fn edge_ms(g: &[f32], period: usize) -> (f32, f32) {
    let win = &g[..3 * period];
    let lo = win.iter().cloned().fold(f32::MAX, f32::min);
    let hi = win.iter().cloned().fold(f32::MIN, f32::max);
    let u = |i: usize| (win[i] - lo) / (hi - lo);
    let argmin = |a: usize, b: usize| (a..b).min_by(|&i, &j| win[i].total_cmp(&win[j])).unwrap();
    let argmax = |a: usize, b: usize| (a..b).max_by(|&i, &j| win[i].total_cmp(&win[j])).unwrap();
    let bottom = argmin(0, period);
    let top = argmax(bottom, bottom + period);
    let bottom2 = argmin(top, top + period);
    let cross = |from: usize, level: f32, falling: bool| {
        (from..win.len())
            .find(|&i| if falling { u(i) <= level } else { u(i) >= level })
            .expect("the gain crosses the level within three cycles")
    };
    let d90 = cross(top, 0.9, true);
    let d10 = cross(d90, 0.1, true);
    let r10 = cross(bottom2, 0.1, false);
    let r90 = cross(r10, 0.9, false);
    let ms = |a: usize, b: usize| (b - a) as f32 / SR * 1000.0;
    (ms(d90, d10), ms(r10, r90))
}

/// The gain trace of a prototype: 1 - depth * dip, channel 0.
fn gain_trace(cfg: Cfg, secs: f32) -> Vec<f32> {
    let mut t = Trem::new(cfg);
    (0..(secs * SR) as usize).map(|_| 1.0 - cfg.depth * t.tick()[0]).collect()
}

#[test]
fn measure_the_shipped_tremolo() {
    println!("-- shipped tremolo, 4 Hz, default depth 0.6: swing of each tone's envelope --");
    for f in [41.2f32, 82.4, 1000.0] {
        let sine = run_shipped(4.0, 0.6, false, 6.0, tone(f));
        let square = run_shipped(4.0, 0.6, true, 6.0, tone(f));
        println!("{f:>7} Hz  sine {:+.2} dB   square {:+.2} dB", swing_db(&sine, f), swing_db(&square, f));
        // The default depth dips to 1 - 0.6 = 0.4, which is -7.96 dB.
        assert!((swing_db(&sine, f) + 7.96).abs() < 0.2);
    }
    let full = run_shipped(4.0, 1.0, false, 6.0, tone(41.2));
    let (lo, hi) = swing(&full, 41.2);
    println!("depth 1.0: envelope min {lo:.4}, max {hi:.4} (a full chop)");
}

#[test]
fn the_prototype_matches_the_shipped_shapes() {
    for &(shape, square) in &[(Shape::Sine, false), (Shape::Square, true)] {
        let cfg = Cfg { shape, ..BASE };
        let mut t = Trem::new(cfg);
        let mut worst = 0.0f32;
        for i in 0..(2.0 * SR) as usize {
            let m = t.tick()[0];
            let expected = tremolo_gain(t.phase, 0.6, square);
            worst = worst.max((1.0 - 0.6 * m - expected).abs());
            let _ = i;
        }
        println!("{shape:?}: worst difference from tremolo_gain {worst:e}");
        assert!(worst < 1e-5);
    }
}

#[test]
fn shapes_and_the_optical_asymmetry() {
    let period = (SR / 4.0) as usize;
    let cases = [
        ("sine", Cfg { shape: Shape::Sine, ..BASE }),
        ("square", Cfg { shape: Shape::Square, ..BASE }),
        ("optical 10 ms / 150 ms", Cfg { shape: Shape::Optical { attack_s: 0.010, release_s: 0.150 }, ..BASE }),
        ("optical 5 ms / 50 ms", Cfg { shape: Shape::Optical { attack_s: 0.005, release_s: 0.050 }, ..BASE }),
        ("optical 20 ms / 300 ms", Cfg { shape: Shape::Optical { attack_s: 0.020, release_s: 0.300 }, ..BASE }),
    ];
    println!("-- gain shapes at 4 Hz, depth 0.6: dip and recovery, 90 %-10 % --");
    for (name, cfg) in cases {
        let g = gain_trace(cfg, 4.0);
        let steady = &g[2 * SR as usize..];
        let gmin = steady.iter().cloned().fold(f32::MAX, f32::min);
        let gmax = steady.iter().cloned().fold(f32::MIN, f32::max);
        let max_step = steady.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        let (dip, rec) = edge_ms(steady, period);
        println!(
            "{name:<24} gain {gmin:.3}..{gmax:.3} ({:+.2} dB)  dip {dip:6.1} ms  recovery {rec:6.1} ms  max step {max_step:.5}/sample",
            20.0 * (gmin / gmax).log10()
        );
    }
    // A square with its edges rounded by a one-pole at 1 ms: the same shape, no steps.
    let sq = gain_trace(Cfg { shape: Shape::Square, ..BASE }, 4.0);
    let a = one_pole(SR, 0.001);
    let mut y = sq[0];
    let smooth: Vec<f32> = sq
        .iter()
        .map(|&g| {
            y += a * (g - y);
            y
        })
        .collect();
    let steady = &smooth[2 * SR as usize..];
    let max_step = steady.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
    let (dip, rec) = edge_ms(steady, period);
    println!("square + 1 ms edge smoothing: dip {dip:.1} ms  recovery {rec:.1} ms  max step {max_step:.5}/sample");
    // The optical release is slower than its attack, so the recovery is the longer edge.
    let (dip, rec) = edge_ms(&gain_trace(cases[2].1, 4.0)[2 * SR as usize..], period);
    assert!(rec > dip, "optical recovery {rec} ms should be slower than its dip {dip} ms");
    // The sine is symmetric.
    let (dip, rec) = edge_ms(&gain_trace(cases[0].1, 4.0)[2 * SR as usize..], period);
    assert!((dip - rec).abs() < 1.0, "sine dip {dip} and recovery {rec}");
}

#[test]
fn split_keeps_the_bass_steady_and_pulses_the_top() {
    let cases: [(&str, Cfg); 10] = [
        ("full band (shipped)", BASE),
        ("split 250 Hz 2nd, lows steady", Cfg { split_hz: Some(250.0), low: Low::Steady, ..BASE }),
        ("split 150 Hz 2nd, lows steady", Cfg { split_hz: Some(150.0), low: Low::Steady, ..BASE }),
        ("split 500 Hz 2nd, lows steady", Cfg { split_hz: Some(500.0), low: Low::Steady, ..BASE }),
        ("split 250 Hz 4th, lows steady", Cfg { split_hz: Some(250.0), fourth: true, low: Low::Steady, ..BASE }),
        ("split 250 Hz 2nd, lows pulse", Cfg { split_hz: Some(250.0), low: Low::Pulse, ..BASE }),
        ("split 250 Hz 2nd, lows opposite", Cfg { split_hz: Some(250.0), low: Low::Opposite, ..BASE }),
        ("split 250 Hz LR4, lows steady", Cfg { split_hz: Some(250.0), lr4: true, low: Low::Steady, ..BASE }),
        ("split 150 Hz LR4, lows steady", Cfg { split_hz: Some(150.0), lr4: true, low: Low::Steady, ..BASE }),
        ("split 250 Hz LR4, lows opposite", Cfg { split_hz: Some(250.0), lr4: true, low: Low::Opposite, ..BASE }),
    ];
    println!("-- split options, swing of the envelope in dB (41.2 / 82.4 / 1000 Hz) --");
    let mut results = Vec::new();
    for (name, cfg) in cases {
        let mut row = Vec::new();
        for f in [41.2f32, 82.4, 1000.0] {
            let y = run(cfg, 6.0, tone(f));
            row.push(swing_db(&y[0], f));
        }
        println!("{name:<34} {:+6.2}  {:+6.2}  {:+6.2}", row[0], row[1], row[2]);
        results.push(row);
    }
    // Steady lows with the Linkwitz-Riley split: the bass tones hardly move, and the top takes
    // the full dip. (The second-order complement leaks the bass into the top: its 1 kHz dip is
    // deeper than the depth sets, row 1.)
    let lr = &results[7];
    assert!(lr[0].abs() < 0.5, "41.2 Hz moved {} dB", lr[0]);
    assert!(lr[1].abs() < 0.5, "82.4 Hz moved {} dB", lr[1]);
    assert!((lr[2] + 7.96).abs() < 0.3, "1000 Hz swing {} dB", lr[2]);
    // Pulsing lows through the same split match the full-band tremolo.
    assert!((results[5][0] - results[0][0]).abs() < 0.3);
    assert!((results[5][2] - results[0][2]).abs() < 0.3);
}

#[test]
fn harmonic_mode_pulses_the_bass_against_the_top() {
    let cfg = Cfg { split_hz: Some(250.0), lr4: true, low: Low::Opposite, ..BASE };
    let low = run(cfg, 6.0, tone(41.2));
    let high = run(cfg, 6.0, tone(1000.0));
    let s = 2 * SR as usize;
    let e_low = envelope(&low[0], 41.2);
    let e_high = envelope(&high[0], 1000.0);
    let r = pearson(&e_low[s..], &e_high[s..]);
    println!("harmonic (LR4, lows opposite): envelope correlation of 41.2 Hz and 1000 Hz = {r:.3}");
    // Not -1: the 41 Hz envelope is a one-cycle window (24 ms), a tenth of the LFO period.
    assert!(r < -0.95, "{r}");
}

#[test]
fn split_is_transparent_at_zero_depth() {
    let cfg = Cfg { depth: 0.0, split_hz: Some(250.0), low: Low::Steady, ..BASE };
    let x = tone(82.4);
    let y = run(cfg, 1.0, &x);
    let worst = (0..y[0].len()).map(|i| (y[0][i] - x(i)).abs()).fold(0.0f32, f32::max);
    println!("split at zero depth: worst error {worst:e}");
    assert!(worst < 1e-5);
}

#[test]
fn stereo_offset_and_the_mono_sum() {
    println!("-- stereo: right channel phase vs left, mono sum (L+R)/2 swing at 1000 Hz --");
    for r in [0.0f32, 0.25, 0.5] {
        let y = run(Cfg { r_phase: r, ..BASE }, 6.0, tone(1000.0));
        let mono: Vec<f32> = y[0].iter().zip(&y[1]).map(|(a, b)| 0.5 * (a + b)).collect();
        println!("r_phase {r:.2}: left {:+.2} dB, mono sum {:+.2} dB", swing_db(&y[0], 1000.0), swing_db(&mono, 1000.0));
        if r == 0.5 {
            // The gains add to a constant (2 - depth), so the mono sum doesn't move.
            assert!(swing_db(&mono, 1000.0) > -0.1);
        }
    }
}

#[test]
fn tempo_sync_rates() {
    // One LFO cycle per division note: rate = bpm / 60 / beats-per-cycle.
    let divisions = [("1/1", 4.0f32), ("1/2", 2.0), ("1/4", 1.0), ("1/4 dotted", 1.5), ("1/8", 0.5), ("1/8 triplet", 1.0 / 3.0), ("1/16", 0.25)];
    println!("-- tempo-synced rate in Hz (the shipped range is 0.5 to 15 Hz) --");
    for bpm in [60.0f32, 90.0, 120.0, 140.0, 180.0, 240.0] {
        let row: Vec<String> = divisions
            .iter()
            .map(|&(name, beats)| {
                let hz = bpm / 60.0 / beats;
                let flag = if (0.5..=15.0).contains(&hz) { "" } else { "*" };
                format!("{name} {hz:.3}{flag}")
            })
            .collect();
        println!("{bpm:>5} BPM: {}", row.join("  "));
    }
    assert!((120.0 / 60.0 / 1.0 - 2.0f32).abs() < 1e-6);
}

#[test]
fn phase_accumulation_drift_f32_against_f64() {
    println!("-- LFO phase: f32 accumulation as shipped against an exact f64 phase --");
    for rate in [0.5f32, 8.0, 15.0] {
        for secs in [60.0f64, 600.0] {
            let n = (secs * SR as f64) as usize;
            let inc = rate / SR;
            let mut p32 = 0.0f32;
            for _ in 0..n {
                p32 = (p32 + inc).fract();
            }
            let exact = (rate as f64 * secs).fract();
            let mut err = (p32 as f64 - exact).abs();
            if err > 0.5 {
                err = 1.0 - err;
            }
            println!("rate {rate:>5} Hz, {secs:>5} s: f32 phase error {err:.6} cycles");
        }
    }
}

#[test]
fn cpu_cost_of_each_option() {
    let secs = 10.0;
    let input = tone(220.0);
    let frames = (secs * SR) as f64;
    let time = |label: &str, f: &dyn Fn() -> f32| {
        let t0 = Instant::now();
        let sink = f();
        let ns = t0.elapsed().as_nanos() as f64 / frames;
        println!("{label:<34} {ns:6.1} ns per frame (sink {sink:e})");
    };
    println!("-- cost per stereo frame, 10 s (debug build: compare, don't quote as absolute) --");
    time("shipped tremolo", &|| run_shipped(4.0, 0.6, false, secs, &input).iter().sum());
    time("prototype sine, full band", &|| run(BASE, secs, &input)[0].iter().sum());
    time("prototype square", &|| run(Cfg { shape: Shape::Square, ..BASE }, secs, &input)[0].iter().sum());
    time("prototype optical", &|| run(Cfg { shape: Shape::Optical { attack_s: 0.01, release_s: 0.15 }, ..BASE }, secs, &input)[0].iter().sum());
    time("split 2nd, lows steady", &|| run(Cfg { split_hz: Some(250.0), low: Low::Steady, ..BASE }, secs, &input)[0].iter().sum());
    time("split 4th, lows steady", &|| run(Cfg { split_hz: Some(250.0), fourth: true, low: Low::Steady, ..BASE }, secs, &input)[0].iter().sum());
    time("split LR4, lows steady", &|| run(Cfg { split_hz: Some(250.0), lr4: true, low: Low::Steady, ..BASE }, secs, &input)[0].iter().sum());
}
