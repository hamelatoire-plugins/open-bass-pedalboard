//! Research prototypes for the flanger (ADR 0038). Test-only: nothing here is compiled into the
//! plugin, and `effects::Flanger` is not changed.
//!
//! The prototypes are one struct, `Proto`, with the options the ADR compares:
//! - the board's flanger (copied, and checked against `effects::Flanger` below);
//! - a bucket-brigade model: a 1024-stage clock-driven sample-and-hold, an input anti-alias,
//!   the reconstruction tone, and a loop with a low-pass and a soft saturation;
//! - an exponential (log-time) sweep;
//! - through-zero: the swept tap against a fixed reference tap, with zero latency;
//! - negative feedback;
//! - three interpolators for the delay line (linear, Hermite, 6-point Lagrange).
//!
//! The measurements print their tables. Run them with
//! `cargo test --lib flanger_research -- --nocapture`. The before-and-after renders are written
//! with `RENDER_DIR=<folder> cargo test --release --lib flanger_research_render -- --ignored`,
//! and the CPU check with `cargo test --release --lib flanger_research_cpu -- --ignored --nocapture`.

use crate::analogue::BBD_TONE_HZ;
use crate::dsp::{Biquad, Coeffs};
use realfft::RealFftPlanner;
use std::f32::consts::TAU;

const SR: f32 = 48_000.0;
/// The stages of a 1024-stage BBD (MN3207 family). Its sample rate is `STAGES / delay`.
const STAGES: f32 = 1024.0;
const BBD_AA_HZ: f32 = 9_000.0;
const LOOP_LP_HZ: f32 = 4_500.0;
const WET_HP_HZ: f32 = 150.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interp {
    Linear,
    Hermite,
    Lagrange6,
}

#[derive(Clone, Copy, Debug)]
pub struct Cfg {
    /// The bottom and top of the sweep, in ms.
    pub min_ms: f32,
    pub max_ms: f32,
    /// Log-time sweep (`min * (max/min)^lfo`) instead of the board's linear one.
    pub exp: bool,
    pub feedback: f32,
    /// As the board: the output is `dry + mix * wet`.
    pub mix: f32,
    pub rate_hz: f32,
    pub interp: Interp,
    /// The BBD path: anti-alias, sample-and-hold at the clock, reconstruction, and a saturating loop.
    pub bbd: bool,
    /// Through-zero: the swept tap against a fixed reference tap, with this polarity (1 or -1).
    /// The output is then `(1 - mix) * dry + mix * wet`, so the dry signal never enters the comb.
    pub through_zero: Option<f32>,
    /// The reference tap's delay; `None` is the middle of the sweep.
    pub ref_ms: Option<f32>,
}

impl Cfg {
    /// The board's flanger at its default knobs (depth 0.6, regen 0.5, mix 0.6, rate 0.25 Hz).
    pub fn board_default() -> Self {
        Self {
            min_ms: 0.5,
            max_ms: 0.5 + 0.6 * 7.0,
            exp: false,
            feedback: 0.5,
            mix: 0.6,
            rate_hz: 0.25,
            interp: Interp::Linear,
            bbd: false,
            through_zero: None,
            ref_ms: None,
        }
    }

    /// A fixed delay (no sweep) with full wet, for measuring one comb.
    pub fn fixed(delay_ms: f32, feedback: f32) -> Self {
        Self { min_ms: delay_ms, max_ms: delay_ms, feedback, mix: 1.0, rate_hz: 0.0, ..Self::board_default() }
    }
}

/// A history of the input: `at(1)` is the newest sample, `at(n)` the one `n` samples ago.
struct Ring {
    buf: Vec<f32>,
    w: usize,
}

impl Ring {
    fn new(len: usize) -> Self {
        Self { buf: vec![0.0; len.next_power_of_two()], w: 0 }
    }

    #[inline]
    fn push(&mut self, x: f32) {
        self.buf[self.w] = x;
        self.w = (self.w + 1) & (self.buf.len() - 1);
    }

    #[inline]
    fn at(&self, n: usize) -> f32 {
        self.buf[self.w.wrapping_sub(n) & (self.buf.len() - 1)]
    }
}

/// The delay line read at `delay` samples (the newest sample is 1 sample back, as in `dsp`).
#[inline]
fn read(ring: &Ring, delay: f32, interp: Interp) -> f32 {
    match interp {
        Interp::Linear => {
            let d = delay.max(1.0);
            let i = d.floor();
            let t = d - i;
            let i = i as usize;
            ring.at(i) * (1.0 - t) + ring.at(i + 1) * t
        }
        Interp::Hermite => {
            let d = delay.max(2.0);
            let i = d.floor();
            let t = d - i;
            let i = i as usize;
            let (xm1, x0, x1, x2) = (ring.at(i - 1), ring.at(i), ring.at(i + 1), ring.at(i + 2));
            let c1 = 0.5 * (x1 - xm1);
            let c2 = xm1 - 2.5 * x0 + 2.0 * x1 - 0.5 * x2;
            let c3 = 0.5 * (x2 - xm1) + 1.5 * (x0 - x1);
            ((c3 * t + c2) * t + c1) * t + x0
        }
        Interp::Lagrange6 => {
            // Nodes at offsets -2..=3 around `i`; t in [0, 1] lies between nodes 0 and 1.
            let d = delay.max(3.0);
            let i = d.floor();
            let t = d - i;
            let i = i as isize;
            let mut y = 0.0;
            for k in -2..=3isize {
                let mut l = 1.0;
                for m in -2..=3isize {
                    if m != k {
                        l *= (t - m as f32) / (k - m) as f32;
                    }
                }
                y += l * ring.at((i + k) as usize);
            }
            y
        }
    }
}

pub struct Proto {
    cfg: Cfg,
    ring: Ring,
    phase: f32,
    aa: Biquad,
    recon: Biquad,
    hp: Biquad,
    loop_coef: f32,
    loop_state: f32,
    loop_lp: f32,
    hold: f32,
    tick: f32,
}

impl Proto {
    pub fn new(cfg: Cfg) -> Self {
        let aa = Biquad::new(Coeffs::lowpass(SR, BBD_AA_HZ, 0.707));
        Self {
            cfg,
            ring: Ring::new(4096),
            phase: 0.0,
            aa,
            recon: Biquad::new(Coeffs::lowpass(SR, BBD_TONE_HZ, 0.707)),
            hp: Biquad::new(Coeffs::highpass(SR, WET_HP_HZ, 0.707)),
            loop_coef: 1.0 - (-TAU * LOOP_LP_HZ / SR).exp(),
            loop_state: 0.0,
            loop_lp: 0.0,
            hold: 0.0,
            tick: 0.0,
        }
    }

    /// One sample: returns (output, wet). Both are read before the sample goes in, as in the board.
    pub fn step(&mut self, x: f32) -> (f32, f32) {
        let c = self.cfg;
        self.phase = (self.phase + c.rate_hz / SR).fract();
        let lfo = 0.5 + 0.5 * (TAU * self.phase).sin();
        let ms = if c.exp { c.min_ms * (c.max_ms / c.min_ms).powf(lfo) } else { c.min_ms + (c.max_ms - c.min_ms) * lfo };
        let d = ms * 0.001 * SR;
        let tap = read(&self.ring, d, c.interp);
        let reference = match c.through_zero {
            Some(_) => {
                let r_ms = c.ref_ms.unwrap_or(0.5 * (c.min_ms + c.max_ms));
                read(&self.ring, r_ms * 0.001 * SR, c.interp)
            }
            None => 0.0,
        };
        let fs_bbd = STAGES / (ms * 0.001);
        let (x_in, y) = if c.bbd {
            self.aa.set(Coeffs::lowpass(SR, BBD_AA_HZ.min(0.45 * fs_bbd), 0.707));
            let x_in = self.aa.process(x);
            // Sample-and-hold at the clock: the BBD's output only changes at its clock ticks.
            if fs_bbd >= SR {
                self.hold = tap;
            } else {
                self.tick += fs_bbd / SR;
                if self.tick >= 1.0 {
                    self.tick -= 1.0;
                    self.hold = tap;
                }
            }
            let y = self.recon.process(self.hold);
            self.loop_lp += self.loop_coef * (y - self.loop_lp);
            self.loop_state = (1.5 * self.loop_lp).tanh() / 1.5;
            (x_in, y)
        } else {
            (x, tap)
        };
        let fed = if c.bbd { self.loop_state } else { tap };
        self.ring.push(x_in + c.feedback * fed);
        match c.through_zero {
            Some(pol) => {
                let raw = 0.5 * (reference + pol * y);
                let wet = self.hp.process(raw);
                ((1.0 - c.mix) * x + c.mix * wet, wet)
            }
            None => {
                let wet = self.hp.process(y);
                (x + c.mix * wet, wet)
            }
        }
    }
}

/// Runs a mono signal through a fresh prototype: (output, wet).
pub fn run(cfg: Cfg, input: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let mut p = Proto::new(cfg);
    input.iter().map(|&x| p.step(x)).unzip()
}

// ------------------------------------------------------------------ measurements

/// The magnitude response in dB, from an impulse response of length `n` (a power of two).
fn magnitude_db(ir: &[f32]) -> Vec<f32> {
    let n = ir.len();
    let mut planner = RealFftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(n);
    let mut input = ir.to_vec();
    let mut spectrum = fft.make_output_vec();
    fft.process(&mut input, &mut spectrum).unwrap();
    spectrum.iter().map(|c| 20.0 * c.norm().max(1e-12).log10()).collect()
}

fn bin_hz(k: usize, n: usize) -> f32 {
    k as f32 * SR / n as f32
}

/// The impulse response of `cfg` (fixed-delay configs make a comb), its magnitude and the
/// response's features: deepest null, mean level 100 Hz to 2 kHz, and the notch frequencies.
pub struct CombReport {
    pub null_db: f32,
    pub null_hz: f32,
    pub mean_db: f32,
    pub notches_hz: Vec<f32>,
    pub db_at: [(f32, f32); 4],
}

pub fn comb_report(cfg: Cfg) -> CombReport {
    const N: usize = 1 << 16;
    let mut ir = vec![0.0f32; N];
    ir[0] = 1.0;
    let (out, _) = run(cfg, &ir);
    let db = magnitude_db(&out);
    let mut null = (f32::MAX, 0.0);
    let (mut sum, mut cnt) = (0.0f32, 0usize);
    let mut notches = Vec::new();
    for k in 2..N / 2 {
        let f = bin_hz(k, N);
        if (40.0..=1000.0).contains(&f) && db[k] < null.0 {
            null = (db[k], f);
        }
        if (100.0..=2000.0).contains(&f) {
            sum += db[k];
            cnt += 1;
        }
        if (40.0..=2000.0).contains(&f) && db[k] < db[k - 1] && db[k] <= db[k + 1] && db[k] < -6.0 {
            notches.push(f);
        }
    }
    let at = |f: f32| db[(f * N as f32 / SR).round() as usize];
    CombReport {
        null_db: null.0,
        null_hz: null.1,
        mean_db: sum / cnt as f32,
        notches_hz: notches,
        db_at: [(1_000.0, at(1_000.0)), (5_000.0, at(5_000.0)), (8_000.0, at(8_000.0)), (12_000.0, at(12_000.0))],
    }
}

/// How long a feedback tail takes to fall 60 dB (ms), and how peaky the response is over
/// 100 Hz to 2 kHz (the highest peak above the mean, in dB).
pub fn ring_report(cfg: Cfg) -> (f32, f32) {
    const N: usize = 1 << 17;
    let mut ir = vec![0.0f32; N];
    ir[0] = 1.0;
    let (out, _) = run(cfg, &ir);
    // Peak per 1 ms window, to find the last window above -60 dB.
    let win = (SR / 1000.0) as usize;
    let last = out.chunks(win).rposition(|w| w.iter().any(|v| v.abs() > 1e-3)).unwrap_or(0);
    let decay_ms = (last + 1) as f32;
    let db = magnitude_db(&out);
    let band: Vec<f32> = (0..N / 2).filter(|&k| (100.0..=2000.0).contains(&bin_hz(k, N))).map(|k| db[k]).collect();
    let mean = band.iter().sum::<f32>() / band.len() as f32;
    let peak = band.iter().cloned().fold(f32::MIN, f32::max);
    (decay_ms, peak - mean)
}

/// The share of the wet signal's energy in each band, against the dry signal's, for a bass note.
pub fn band_shares(dry: &[f32], wet: &[f32]) -> [(f32, f32); 5] {
    let edges = [0.0f32, 100.0, 400.0, 1_000.0, 5_000.0, SR];
    let share = |x: &[f32]| {
        let n = x.len().next_power_of_two();
        let mut buf = x.to_vec();
        buf.resize(n, 0.0);
        let mut planner = RealFftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(n);
        let mut spec = fft.make_output_vec();
        fft.process(&mut buf, &mut spec).unwrap();
        let mut bands = [0.0f32; 5];
        for (k, c) in spec.iter().enumerate() {
            let f = bin_hz(k, n);
            let b = (0..5).find(|&b| f < edges[b + 1]).unwrap_or(4);
            bands[b] += c.norm_sqr();
        }
        let total: f32 = bands.iter().sum();
        bands.map(|b| b / total)
    };
    let (d, w) = (share(dry), share(wet));
    std::array::from_fn(|i| (100.0 * d[i], 100.0 * w[i]))
}

/// A bass note: a band-limited sawtooth at `hz`, decaying over `seconds`.
pub fn bass_note(hz: f32, seconds: f32, decay: f32) -> Vec<f32> {
    let n = (seconds * SR) as usize;
    let harmonics = (1..).take_while(|&k| k as f32 * hz < 8_000.0).count();
    (0..n)
        .map(|i| {
            let t = i as f32 / SR;
            let s: f32 = (1..=harmonics).map(|k| (TAU * k as f32 * hz * t).sin() / k as f32).sum();
            0.3 * (2.0 / std::f32::consts::PI) * s * (-decay * t).exp()
        })
        .collect()
}

/// The fractional-delay error of an interpolator for a sine at `hz`, in dB against the ideal.
pub fn interp_error_db(interp: Interp, delay: f32, hz: f32) -> f32 {
    let w = TAU * hz / SR;
    let mut ring = Ring::new(256);
    let (mut err, mut ideal) = (0.0f64, 0.0f64);
    for n in 0..2_000usize {
        ring.push((w * n as f32).sin());
        if n >= 200 {
            let y = read(&ring, delay, interp);
            let want = (w * (n as f32 + 1.0 - delay)).sin();
            err += ((y - want) as f64).powi(2);
            ideal += (want as f64).powi(2);
        }
    }
    (10.0 * (err / ideal).log10()) as f32
}

/// How fast the sweep moves through octaves of delay per unit of the LFO's range, at `lfo` (0 is
/// the bottom of the sweep, 1 the top). A comb's notches sit at odd multiples of 1 / (2 delay), so
/// this is how fast they move through log frequency, per LFO unit.
pub fn octaves_per_lfo_unit(exp: bool, min_ms: f32, max_ms: f32, lfo: f32) -> f32 {
    let ms = |l: f32| if exp { min_ms * (max_ms / min_ms).powf(l) } else { min_ms + (max_ms - min_ms) * l };
    let dl = 1e-3;
    ((ms(lfo + dl).log2() - ms(lfo - dl).log2()) / (2.0 * dl)).abs()
}

/// The BBD's sample rate (stages per delay): `STAGES / delay`.
pub fn bbd_sample_rate(delay_ms: f32) -> f32 {
    STAGES / (delay_ms * 0.001)
}

// ------------------------------------------------------------------ tests

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(len: usize, seed: u32) -> Vec<f32> {
        let mut s = seed.max(1);
        (0..len)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                (s >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
            })
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    /// The copy of the board's flanger used for comparisons matches `effects::Flanger` once its
    /// footswitch fade has finished, so the prototypes start from the board's real behaviour.
    #[test]
    fn the_board_copy_matches_effects_flanger() {
        use crate::effects::{Flanger, FlangerSettings};
        let mut board = Flanger::new(SR);
        board.set(&FlangerSettings { on: true, rate_hz: 0.25, depth: 0.6, feedback: 0.5, mix: 0.6 });
        let mut copy = Proto::new(Cfg::board_default());
        let input = noise(SR as usize * 2, 7);
        let mut worst = 0.0f32;
        for (i, &x) in input.iter().enumerate() {
            let mut frame = [x, 0.0];
            board.process(&mut frame, 1);
            let (y, _) = copy.step(x);
            if i > SR as usize {
                worst = worst.max((frame[0] - y).abs());
            }
        }
        assert!(worst < 1e-4, "{worst}");
    }

    /// Through-zero cancels a tap against an equal reference: the wet signal is silent there.
    #[test]
    fn through_zero_cancels_at_the_zero_point() {
        let cfg = Cfg { through_zero: Some(-1.0), ref_ms: Some(2.5), ..Cfg::fixed(2.5, 0.0) };
        let input = noise(SR as usize / 2, 3);
        let (_, wet) = run(cfg, &input);
        assert!(rms(&wet[4_800..]) < 1e-6, "{}", rms(&wet[4_800..]));
    }

    #[test]
    fn interpolators_track_a_bass_fundamental_and_differ_at_high_frequencies() {
        for &d in &[24.25f32, 60.5, 120.37] {
            let lin = interp_error_db(Interp::Linear, d, 1_000.0);
            let her = interp_error_db(Interp::Hermite, d, 1_000.0);
            let lag = interp_error_db(Interp::Lagrange6, d, 1_000.0);
            assert!(her < lin && lag < lin, "{d}: lin {lin} her {her} lag {lag}");
        }
    }

    #[test]
    fn research_report() {
        println!("\n== Comb responses (fixed delay, impulse response, full wet) ==");
        println!("  delay  feedback  interp     null dB @ Hz      mean 100-2k dB   dB@1k  dB@5k  dB@8k  dB@12k  first notches (Hz)");
        for &(ms, fb) in &[(1.01f32, 0.0f32), (2.53, 0.0), (5.07, 0.0), (7.49, 0.0), (2.53, 0.7)] {
            for interp in [Interp::Linear, Interp::Hermite, Interp::Lagrange6] {
                let cfg = Cfg { interp, ..Cfg::fixed(ms, fb) };
                let r = comb_report(cfg);
                let notches: Vec<String> = r.notches_hz.iter().take(4).map(|f| format!("{f:.0}")).collect();
                println!(
                    "  {ms:>4.1}ms  {fb:>8.1}  {:<9?}  {:>7.1} @ {:>5.0}  {:>10.1}   {:>6.1} {:>6.1} {:>6.1} {:>6.1}   {}",
                    interp, r.null_db, r.null_hz, r.mean_db, r.db_at[0].1, r.db_at[1].1, r.db_at[2].1, r.db_at[3].1, notches.join(" ")
                );
            }
        }

        println!("\n== Feedback tail and peakiness (2.5 ms, fixed) ==");
        for &fb in &[0.5f32, 0.7, 0.9, -0.5, -0.7] {
            let linear = ring_report(Cfg::fixed(2.5, fb));
            let bbd = ring_report(Cfg { bbd: true, ..Cfg::fixed(2.5, fb) });
            println!("  feedback {fb:>5.2}: linear loop  -60 dB after {:>6.0} ms, peak over mean {:>5.1} dB", linear.0, linear.1);
            println!("                    BBD loop     -60 dB after {:>6.0} ms, peak over mean {:>5.1} dB", bbd.0, bbd.1);
        }

        println!("\n== Sweep: octaves of delay per LFO unit, board range 0.5 to 4.7 ms ==");
        for lfo in [0.1f32, 0.5, 0.9] {
            let lin = octaves_per_lfo_unit(false, 0.5, 4.7, lfo);
            let log = octaves_per_lfo_unit(true, 0.5, 4.7, lfo);
            println!("  at LFO {lfo:.1} (delay {:.2} ms): linear {lin:.2} oct, log-time {log:.2} oct", 0.5 + 4.2 * lfo);
        }
        println!("\n== Interpolation error for a fractional delay, dB against the ideal sine ==");
        for &d in &[24.25f32, 60.5, 120.37] {
            println!("  {:.2} ms:", d / SR * 1000.0);
            for &hz in &[1_000.0f32, 4_000.0, 8_000.0, 12_000.0] {
                println!(
                    "     {:>5.0} Hz  linear {:>6.1}  Hermite {:>6.1}  Lagrange6 {:>6.1}",
                    hz,
                    interp_error_db(Interp::Linear, d, hz),
                    interp_error_db(Interp::Hermite, d, hz),
                    interp_error_db(Interp::Lagrange6, d, hz)
                );
            }
        }
        println!("\n== BBD sample rate, STAGES / delay (1024 stages) ==");
        for ms in [0.5f32, 2.5, 7.5, 25.0, 51.2] {
            println!("  {ms:>5.1} ms: {:>8.1} kHz", bbd_sample_rate(ms) / 1000.0);
        }

        println!("\n== Wet spectrum on a 41.2 Hz sawtooth (board default knobs, 2.7 s), % of energy per band ==");
        let input = bass_note(41.2, 2.7, 0.0);
        let bands = ["<100 Hz", "100-400", "400-1k", "1k-5k", ">5k"];
        let protos: [(&str, Cfg); 4] = [
            ("board default", Cfg::board_default()),
            ("BBD loop + stages", Cfg { bbd: true, exp: true, ..Cfg::board_default() }),
            ("through-zero (mix 1)", Cfg { through_zero: Some(-1.0), mix: 1.0, ..Cfg::board_default() }),
            ("negative regen -0.5", Cfg { feedback: -0.5, ..Cfg::board_default() }),
        ];
        for (name, cfg) in protos {
            let (_, wet) = run(cfg, &input);
            let shares = band_shares(&input, &wet);
            let row: Vec<String> = shares.iter().zip(bands).map(|((d, w), b)| format!("{b} {d:.1}->{w:.1}")).collect();
            println!("  {name:<22} dry->wet: {}", row.join(", "));
        }
        assert!(run(Cfg::board_default(), &input).0.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn bbd_stage_stays_bounded_at_high_regen() {
        let cfg = Cfg { bbd: true, exp: true, feedback: 0.95, ..Cfg::board_default() };
        let input = bass_note(55.0, 3.0, 1.0);
        let (out, _) = run(cfg, &input);
        assert!(out.iter().all(|v| v.is_finite() && v.abs() < 4.0));
    }
}

/// Before-and-after renders for listening, written to `RENDER_DIR`. Not committed.
#[test]
#[ignore]
fn flanger_research_render() {
    let Ok(dir) = std::env::var("RENDER_DIR") else { return };
    let dir = std::path::PathBuf::from(dir);
    let mut phrase = Vec::new();
    for hz in [41.2f32, 55.0, 82.4, 110.0] {
        phrase.extend(bass_note(hz, 1.6, 2.0));
    }
    write_wav(&dir.join("00_dry_bass.wav"), &phrase, SR as u32);
    let cases: [(&str, Cfg); 5] = [
        ("01_board_flanger", Cfg::board_default()),
        ("02_bbd_exp_sweep_loop", Cfg { bbd: true, exp: true, ..Cfg::board_default() }),
        ("03_through_zero_two_tap", Cfg { through_zero: Some(-1.0), ..Cfg::board_default() }),
        ("04_negative_regen", Cfg { feedback: -0.5, ..Cfg::board_default() }),
        ("05_hermite_instead_of_linear", Cfg { interp: Interp::Hermite, ..Cfg::board_default() }),
    ];
    for (name, cfg) in cases {
        let (out, _) = run(cfg, &phrase);
        write_wav(&dir.join(format!("{name}.wav")), &out, SR as u32);
    }
    println!("wrote renders to {}", dir.display());
}

/// CPU per second of audio for each prototype, in release. Not a test of the sound.
#[test]
#[ignore]
fn flanger_research_cpu() {
    let input = noise_for_cpu(20 * SR as usize);
    let cases: [(&str, Cfg); 4] = [
        ("board copy (linear)", Cfg::board_default()),
        ("BBD stages + loop", Cfg { bbd: true, exp: true, ..Cfg::board_default() }),
        ("through-zero", Cfg { through_zero: Some(-1.0), ..Cfg::board_default() }),
        ("Hermite", Cfg { interp: Interp::Hermite, ..Cfg::board_default() }),
    ];
    for (name, cfg) in cases {
        let t = std::time::Instant::now();
        let (out, _) = run(cfg, &input);
        let secs = t.elapsed().as_secs_f32();
        println!("{name:<22} {:>6.2} ms of CPU per second of audio (checksum {:.3})", secs * 1000.0 / 20.0, out.iter().sum::<f32>());
    }
}

fn noise_for_cpu(len: usize) -> Vec<f32> {
    (0..len).map(|i| ((i as u32).wrapping_mul(2_654_435_761) >> 8) as f32 / (1u32 << 24) as f32 * 0.6 - 0.3).collect()
}

fn write_wav(path: &std::path::Path, x: &[f32], sr: u32) {
    let mut out = Vec::with_capacity(44 + x.len() * 4);
    let data = (x.len() * 4) as u32;
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&3u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&sr.to_le_bytes());
    out.extend_from_slice(&(sr * 4).to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for v in x {
        out.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(path, out).unwrap();
}
