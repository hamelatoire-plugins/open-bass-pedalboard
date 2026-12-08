//! Research prototypes for the Split and Merge pedals (ADR 0019, proposed ADR 0046). Test-only:
//! nothing here is wired into the plugin, and `pedals::Board` and its splitter and merger are
//! untouched.
//!
//! Every measurement is a steady sine, run for two seconds, with the last second measured. The
//! frequencies are whole hertz at 48 kHz, so each measured second holds whole cycles and the
//! correlations need no window.
//!
//! Run the report with `cargo test --lib split_research -- --nocapture`.

use crate::chain::{Layout, Pedal};
use crate::dsp::{Biquad, Coeffs};
use crate::pedals::{Board, Settings};
use std::f64::consts::{FRAC_1_SQRT_2, PI, TAU};

const SR: f32 = 48_000.0;
const SR64: f64 = 48_000.0;
/// Two seconds per run; the last `WIN` samples are measured.
const RUN: usize = 96_000;
const WIN: usize = 48_000;
/// The crossover frequency the plugin uses today (ADR 0019).
const FC: f32 = 120.0;
/// Input level for the measurements: -6 dBFS, a loud bass note.
const AMP: f32 = 0.5;

/// A soft clipper that stands in for a drive on one path. Unity gain at small levels.
fn clip(v: f32) -> f32 {
    (6.0 * v).tanh() / 6.0
}

// ------------------------------------------------------------------ the prototypes

const FIR_TAPS: usize = 255;
/// A symmetric FIR delays its output by half its length: 127 samples, 2.6 ms at 48 kHz.
const FIR_DELAY: usize = FIR_TAPS / 2;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    /// Complementary LP and HP bands, each its own IIR chain (today's Linkwitz-Riley split).
    Lr,
    /// The lows come from an IIR low-pass, and the highs are whatever is left: `b = x - a`.
    Sub,
    /// Both paths get the whole signal at half level (today's "Both" mode).
    Both,
    /// A linear-phase FIR low-pass, with the highs as the delayed input less the lows.
    Fir,
}

/// One crossover option: how it splits `x` into paths `a` and `b`, with the merge summing them.
struct Xo {
    name: &'static str,
    mode: Mode,
    a: Vec<Biquad>,
    b: Vec<Biquad>,
    taps: Vec<f32>,
    ring: Vec<f32>,
    pos: usize,
}

fn fold(stages: &mut [Biquad], x: f32) -> f32 {
    stages.iter_mut().fold(x, |v, s| s.process(v))
}

impl Xo {
    fn iir(name: &'static str, mode: Mode, a: &[Coeffs], b: &[Coeffs]) -> Self {
        Self {
            name,
            mode,
            a: a.iter().map(|&c| Biquad::new(c)).collect(),
            b: b.iter().map(|&c| Biquad::new(c)).collect(),
            taps: Vec::new(),
            ring: Vec::new(),
            pos: 0,
        }
    }

    fn fir(name: &'static str, fc: f64) -> Self {
        Self {
            name,
            mode: Mode::Fir,
            a: Vec::new(),
            b: Vec::new(),
            taps: fir_taps(fc),
            ring: vec![0.0; FIR_TAPS],
            pos: 0,
        }
    }

    fn process(&mut self, x: f32) -> (f32, f32) {
        match self.mode {
            Mode::Lr => (fold(&mut self.a, x), fold(&mut self.b, x)),
            Mode::Sub => {
                let a = fold(&mut self.a, x);
                (a, x - a)
            }
            Mode::Both => (x * 0.5, x * 0.5),
            Mode::Fir => {
                let n = FIR_TAPS;
                self.ring[self.pos] = x;
                let newest = self.pos;
                self.pos = (self.pos + 1) % n;
                let mut a = 0.0f32;
                for k in 0..n {
                    a += self.taps[k] * self.ring[(newest + n - k) % n];
                }
                let delayed = self.ring[(newest + n - FIR_DELAY) % n];
                (a, delayed - a)
            }
        }
    }

    /// Multiply-adds per sample per channel, counting a biquad as five.
    fn ops(&self) -> usize {
        match self.mode {
            Mode::Lr => 5 * (self.a.len() + self.b.len()),
            Mode::Sub => 5 * self.a.len() + 1,
            Mode::Both => 2,
            Mode::Fir => FIR_TAPS + 1,
        }
    }

    fn latency(&self) -> usize {
        if self.mode == Mode::Fir {
            FIR_DELAY
        } else {
            0
        }
    }
}

/// A Blackman-windowed sinc low-pass, normalised to unity at DC.
fn fir_taps(fc: f64) -> Vec<f32> {
    let n = FIR_TAPS;
    let wc = 2.0 * fc / SR64;
    let h: Vec<f64> = (0..n)
        .map(|k| {
            let m = k as f64 - FIR_DELAY as f64;
            let sinc = if m == 0.0 { wc } else { (PI * wc * m).sin() / (PI * m) };
            let p = TAU * k as f64 / (n - 1) as f64;
            sinc * (0.42 - 0.5 * p.cos() + 0.08 * (2.0 * p).cos())
        })
        .collect();
    let sum: f64 = h.iter().sum();
    h.iter().map(|v| (v / sum) as f32).collect()
}

/// The options under test, all at `FC`.
fn options() -> Vec<Xo> {
    let fc = FC;
    let lp4 = Coeffs::lowpass(SR, fc, FRAC_1_SQRT_2 as f32);
    let hp4 = Coeffs::highpass(SR, fc, FRAC_1_SQRT_2 as f32);
    let lp2 = Coeffs::lowpass(SR, fc, 0.5);
    let hp2 = Coeffs::highpass(SR, fc, 0.5);
    vec![
        Xo::iir("LR4 (today)", Mode::Lr, &[lp4, lp4], &[hp4, hp4]),
        Xo::iir("LR2 (12 dB/oct)", Mode::Lr, &[lp2], &[hp2]),
        Xo::iir("Subtractive, 2nd order", Mode::Sub, &[lp4], &[]),
        Xo::iir("Subtractive, LR4 lows", Mode::Sub, &[lp4, lp4], &[]),
        Xo::fir("Linear-phase FIR 255", fc as f64),
        Xo::iir("Both (dry/wet, half level)", Mode::Both, &[], &[]),
    ]
}

/// Builds a fresh option by name, so each measurement starts from clean filter state.
fn fresh(name: &str) -> Xo {
    options().into_iter().find(|o| o.name == name).expect("known option")
}

// ------------------------------------------------------------------ measurement

fn tone(f: f64, amp: f32) -> Vec<f32> {
    (0..RUN).map(|t| amp * (TAU * f * t as f64 / SR64).sin() as f32).collect()
}

/// The amplitude and phase (radians, against the input's sine) of a whole-Hz tone in the last
/// second of `y`.
fn project(y: &[f32], f: f64) -> (f64, f64) {
    let w = TAU * f / SR64;
    let (mut s, mut c) = (0.0f64, 0.0f64);
    for t in (RUN - WIN)..RUN {
        let v = y[t] as f64;
        let p = w * t as f64;
        s += v * p.sin();
        c += v * p.cos();
    }
    (2.0 * s.hypot(c) / WIN as f64, c.atan2(s))
}

/// The gain in dB of `y` at `f` against the input's amplitude.
fn gain_db(y: &[f32], f: f64) -> f64 {
    20.0 * (project(y, f).0 / AMP as f64).max(1e-12).log10()
}

/// The group delay in milliseconds at `f`, from the phase at `f` and `f + 1`. `out(f)` runs the
/// system on a tone at `f`, so each phase is measured against its own input.
fn group_delay_ms(out: impl Fn(f64) -> Vec<f32>, f: f64) -> f64 {
    let p0 = project(&out(f), f).1;
    let p1 = project(&out(f + 1.0), f + 1.0).1;
    let d = (p1 - p0 + PI).rem_euclid(TAU) - PI;
    -d / TAU * 1000.0
}

/// The total harmonic distortion of `y` at `f`, to the sixth harmonic, in percent.
fn thd_percent(y: &[f32], f: f64) -> f64 {
    let fund = project(y, f).0;
    let mut sum = 0.0;
    for k in 2..=6 {
        let a = project(y, f * k as f64).0;
        sum += a * a;
    }
    100.0 * sum.sqrt() / fund
}

/// The gain range of a response over `freqs`, in dB: largest minus smallest.
fn ripple(gains: &[f64]) -> f64 {
    let max = gains.iter().cloned().fold(f64::MIN, f64::max);
    let min = gains.iter().cloned().fold(f64::MAX, f64::min);
    max - min
}

const SWEEP: [f64; 10] = [25.0, 41.0, 60.0, 82.0, 120.0, 180.0, 250.0, 500.0, 1000.0, 2000.0];

/// Runs one option over `x`, returning its two paths.
fn streams(xo: &mut Xo, x: &[f32]) -> (Vec<f32>, Vec<f32>) {
    x.iter().map(|&v| xo.process(v)).unzip()
}

/// The sum of a split at unity merge levels, and with B flipped, over `x`.
fn merged(a: &[f32], b: &[f32], flip: bool) -> Vec<f32> {
    let s = if flip { -1.0 } else { 1.0 };
    a.iter().zip(b).map(|(&p, &q)| p + s * q).collect()
}

/// A board run of `x` through `layout` with `s`, mono.
fn board_run(s: &Settings, layout: Layout, x: &[f32]) -> Vec<f32> {
    let mut board = Board::new(SR);
    board.set_block(s);
    board.set_order(&layout);
    x.iter()
        .map(|&v| {
            let mut frame = [v];
            board.process(&mut frame);
            frame[0]
        })
        .collect()
}

/// A layout with the Split and Merge around a Drive on path B (slot 1), and three effects off.
fn drive_on_b() -> Layout {
    let order: [Pedal; 7] = [Pedal::Split, Pedal::Drive, Pedal::Merge, Pedal::Comp, Pedal::Oct, Pedal::Eq, Pedal::Delay];
    let mut layout: Layout = order.into();
    layout.path_b[1] = true;
    layout
}

fn split_settings(crossover: bool) -> Settings {
    let mut s = Settings::default();
    s.split.on = true;
    s.split.crossover = crossover;
    s.split.freq_hz = FC;
    s.drive.on = true;
    s
}

// ------------------------------------------------------------------ baseline: the real board

/// Today's Split and Merge with nothing on the paths: the sum flatness, group delay, the B flip
/// and the latency. These are the numbers the options are judged against.
#[test]
fn split_research_baseline_sum_phase_and_flip() {
    let mut s = Settings::default();
    s.split.on = true;
    s.split.crossover = true;
    s.split.freq_hz = FC;
    let order: [Pedal; 7] = [Pedal::Split, Pedal::Merge, Pedal::Comp, Pedal::Oct, Pedal::Eq, Pedal::Delay, Pedal::Chorus];
    let layout: Layout = order.into();

    let mut gains = Vec::new();
    for &f in &SWEEP {
        let y = board_run(&s, layout, &tone(f, AMP));
        gains.push(gain_db(&y, f));
    }
    println!("baseline LR4 sum (Merge at 0 dB, unity):");
    for (f, g) in SWEEP.iter().zip(&gains) {
        println!("  {:>5} Hz  {:+.3} dB", f, g);
    }
    let r = ripple(&gains);
    println!("  ripple 25-2000 Hz: {:.3} dB", r);
    assert!(r < 0.1, "the LR4 sum should be flat: {r} dB");

    for f in [41.0, 120.0, 250.0] {
        println!("  group delay at {f} Hz: {:.3} ms", group_delay_ms(|g| board_run(&s, layout, &tone(g, AMP)), f));
    }

    // B flipped: the two bands cancel where they meet. The Merge's footswitch is its fade, so it
    // has to be on for the flip to apply.
    let mut flipped = s;
    flipped.merge.on = true;
    flipped.merge.flip_b = true;
    println!("baseline LR4 with B flipped:");
    for f in [41.0, 80.0, 120.0, 180.0, 250.0] {
        let y = board_run(&flipped, layout, &tone(f, AMP));
        println!("  {:>5} Hz  {:+.1} dB", f, gain_db(&y, f));
    }
    let notch = gain_db(&board_run(&flipped, layout, &tone(120.0, AMP)), 120.0);
    assert!(notch < -30.0, "a flipped B should notch the crossover: {notch} dB");

    // Both mode with B flipped: the two half-level paths are the same signal, so they cancel.
    let mut both = Settings::default();
    both.split.on = true;
    both.split.crossover = false;
    both.merge.on = true;
    both.merge.flip_b = true;
    let order_both: [Pedal; 7] = [Pedal::Split, Pedal::Merge, Pedal::Comp, Pedal::Oct, Pedal::Eq, Pedal::Delay, Pedal::Chorus];
    let mut layout_b: Layout = order_both.into();
    layout_b.path_b[0] = false;
    let y = board_run(&both, layout_b, &tone(41.0, AMP));
    let rms = (y[RUN - WIN..].iter().map(|v| (v * v) as f64).sum::<f64>() / WIN as f64).sqrt();
    println!("Both mode, B flipped, 41 Hz: output rms {rms:.2e} (input rms {:.3})", AMP as f64 / 2f64.sqrt());
    assert!(rms < 1e-4, "both paths flipped against each other should cancel");

    println!("latency with the split on, no NAM: {} samples", Board::new(SR).latency());
    assert_eq!(Board::new(SR).latency(), 0);
}

/// Bi-amping with the real board: how much 41, 82 and 220 Hz distort on each route. Each row is
/// THD in percent of the fundamental, at a 0.3 input.
#[test]
fn split_research_baseline_bass_distortion_on_the_board() {
    let x41 = |f: f64| tone(f, 0.3);
    let mut none = Settings::default();
    none.drive.on = true;
    let mut layout_all: Layout = [Pedal::Drive, Pedal::Merge, Pedal::Comp, Pedal::Oct, Pedal::Eq, Pedal::Delay, Pedal::Chorus].into();
    layout_all.path_b[0] = false;

    println!("THD % on the board, Drive on the whole signal and on one path:");
    for f in [41.0, 82.0, 220.0] {
        let whole = thd_percent(&board_run(&none, layout_all, &x41(f)), f);
        let lows_dirty = thd_percent(&board_run(&split_settings(true), {
            let mut l = drive_on_b();
            l.path_b[1] = false;
            l
        }, &x41(f)), f);
        let highs_dirty = thd_percent(&board_run(&split_settings(true), drive_on_b(), &x41(f)), f);
        let both_dry_wet = thd_percent(&board_run(&split_settings(false), drive_on_b(), &x41(f)), f);
        println!("  {f:>5} Hz: whole board {whole:6.2}  |  LR4, drive on A (lows) {lows_dirty:6.2}  |  LR4, drive on B (highs) {highs_dirty:6.2}  |  Both, drive on B {both_dry_wet:6.2}");
    }
}

// ------------------------------------------------------------------ options

/// Each option measured the same way: the sum's flatness and group delay, the leakage of 41 Hz
/// into the path that gets the drive, the sum with the path flipped, the THD of the drive path,
/// the latency, and the cost.
#[test]
fn split_research_option_table() {
    let names: Vec<&'static str> = options().iter().map(|o| o.name).collect();
    println!("option                          ripple dB  GD41 ms  GD120 ms  B@41 dB  flip@120 dB  THD41 %  THD220 %  lat  ops");
    for name in names {
        let ops = fresh(name).ops();
        let latency = fresh(name).latency();
        let mut gains = Vec::new();
        for &f in &SWEEP {
            let (a, b) = streams(&mut fresh(name), &tone(f, AMP));
            gains.push(gain_db(&merged(&a, &b, false), f));
        }
        let ripple_db = ripple(&gains);

        let sum_at = |g: f64| {
            let (a, b) = streams(&mut fresh(name), &tone(g, AMP));
            merged(&a, &b, false)
        };
        let gd41 = group_delay_ms(sum_at, 41.0);
        let gd120 = group_delay_ms(sum_at, 120.0);

        let x41 = tone(41.0, AMP);
        let (_, b41) = streams(&mut fresh(name), &x41);
        let b_at_41 = gain_db(&b41, 41.0);

        let x120 = tone(120.0, AMP);
        let (a120, b120) = streams(&mut fresh(name), &x120);
        let flip120 = gain_db(&merged(&a120, &b120, true), 120.0);

        // The drive proxy goes on path B; path A stays clean. Both mode puts the drive on half
        // the signal, the same as a Both split does.
        let thd = |f: f64| {
            let x = tone(f, 0.3);
            let (a, b) = streams(&mut fresh(name), &x);
            let y: Vec<f32> = a.iter().zip(&b).map(|(&p, &q)| p + clip(q)).collect();
            thd_percent(&y, f)
        };
        let t41 = thd(41.0);
        let t220 = thd(220.0);
        println!(
            "{:<31} {:>9.3} {:>8.3} {:>9.3} {:>8.1} {:>12.1} {:>8.2} {:>9.2} {:>4} {:>4}",
            name, ripple_db, gd41, gd120, b_at_41, flip120, t41, t220, latency, ops
        );
    }
    let reference = {
        let x = tone(41.0, 0.3);
        thd_percent(&x.iter().map(|&v| clip(v)).collect::<Vec<f32>>(), 41.0)
    };
    println!("reference: the drive proxy on the whole signal, no split, THD41 {reference:.2} %");
}

/// What each path passes, per option, at the crossover and around it: the lows' and highs'
/// gains in dB. This shows how wide each option's transition band is.
#[test]
fn split_research_band_gains() {
    let freqs = [41.0, 60.0, 120.0, 180.0, 220.0, 300.0, 500.0, 1000.0];
    print!("option                          ");
    for f in freqs {
        print!("{:>13}", format!("A/B {f} Hz"));
    }
    println!();
    for name in ["LR4 (today)", "LR2 (12 dB/oct)", "Subtractive, 2nd order", "Linear-phase FIR 255"] {
        print!("{name:<31}");
        for f in freqs {
            let (a, b) = streams(&mut fresh(name), &tone(f, AMP));
            print!("{:>13}", format!("{:+.0}/{:+.0}", gain_db(&a, f), gain_db(&b, f)));
        }
        println!();
    }
}

/// The two exact options: the subtractive split adds back to the input bit for bit, and the
/// FIR adds back to the input delayed by its 127 samples, both at any frequency.
#[test]
fn split_research_exact_sums() {
    let x: Vec<f32> = (0..RUN).map(|t| {
        let t = t as f64;
        (0.3 * (TAU * 37.0 * t / SR64).sin() + 0.2 * (TAU * 1300.0 * t / SR64).sin()) as f32
    }).collect();

    let (a, b) = streams(&mut fresh("Subtractive, 2nd order"), &x);
    let worst_sub = x.iter().zip(merged(&a, &b, false)).map(|(p, q)| (p - q).abs()).fold(0.0f32, f32::max);
    println!("subtractive 2nd order: worst |a + b - x| = {worst_sub:.2e}");
    assert!(worst_sub < 1e-6);

    let (a, b) = streams(&mut fresh("Linear-phase FIR 255"), &x);
    let sum = merged(&a, &b, false);
    let worst_fir = (FIR_DELAY..RUN)
        .map(|t| (sum[t] - x[t - FIR_DELAY]).abs())
        .fold(0.0f32, f32::max);
    println!("linear-phase FIR: worst |a + b - x delayed {FIR_DELAY}| = {worst_fir:.2e}");
    assert!(worst_fir < 1e-4);
}

/// Latency on one path without alignment: path A is the whole signal delayed by 127 samples (what
/// a linear-phase effect on A does), merged with path B. Undelayed, the two comb-filter the
/// bass. Delaying B by the same 127 samples removes it.
#[test]
fn split_research_latency_needs_alignment() {
    let mut comb = Vec::new();
    let mut aligned = Vec::new();
    for &f in &[41.0, 120.0, 189.0, 250.0, 378.0, 567.0] {
        let x = tone(f, AMP);
        let a: Vec<f32> = (0..RUN).map(|t| if t >= FIR_DELAY { x[t - FIR_DELAY] } else { 0.0 }).collect();
        let undelayed: Vec<f32> = a.iter().zip(&x).map(|(&p, &q)| p + q).collect();
        let delayed: Vec<f32> = a.iter().enumerate().map(|(t, &p)| p + if t >= FIR_DELAY { x[t - FIR_DELAY] } else { 0.0 }).collect();
        comb.push((f, gain_db(&undelayed, f)));
        aligned.push((f, gain_db(&delayed, f)));
    }
    println!("path A delayed 127 samples, merged with B:");
    for ((f, u), (_, al)) in comb.iter().zip(&aligned) {
        println!("  {:>5} Hz  unaligned {:+7.2} dB   aligned {:+7.2} dB", f, u, al);
    }
    // 48000 / (2 * 127) = 189 Hz is the first comb null.
    assert!(comb[2].1 < -40.0, "unaligned, 189 Hz should null: {} dB", comb[2].1);
    assert!(aligned[2].1 > -0.5, "aligned, 189 Hz should not null: {} dB", aligned[2].1);
}

/// The bass route on the options: with the drive on path B, how much 41 Hz reaches B (the
/// leakage that gets distorted), and whether the lows stay clean at 41 Hz in the output.
#[test]
fn split_research_bass_stays_clean_with_crossover_on_b() {
    let x = tone(41.0, 0.3);
    let mut thds = Vec::new();
    for name in ["LR4 (today)", "LR2 (12 dB/oct)", "Subtractive, 2nd order", "Linear-phase FIR 255", "Both (dry/wet, half level)"] {
        let (a, b) = streams(&mut fresh(name), &x);
        let y: Vec<f32> = a.iter().zip(&b).map(|(&p, &q)| p + clip(q)).collect();
        let t = thd_percent(&y, 41.0);
        println!("{name:<28} THD41 {t:7.3} %");
        thds.push((name, t));
    }
    let lr4 = thds[0].1;
    let both = thds[4].1;
    assert!(lr4 * 5.0 < both, "the LR4 crossover should keep the lows far cleaner than Both: {lr4} vs {both}");
}

/// Keeps the research's constants honest: the crossover sits where the plugin puts it, and the
/// FIR's delay is the number the table reports.
#[test]
fn split_research_constants_match_the_plugin() {
    assert_eq!(FC, 120.0);
    assert_eq!(FIR_DELAY, 127);
    assert_eq!(Settings::default().split.freq_hz, FC);
}
