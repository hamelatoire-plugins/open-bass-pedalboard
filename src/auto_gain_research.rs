//! Auto gain research (ADR 0050): test-only. Nothing here is part of the plugin.
//!
//! Auto gain is open loop: its gain never feeds back into what it measures, because the input is
//! measured after Input and the output before Output. So the board can be run once with auto gain
//! off, the input and the pre-Output signal recorded, and any gain law replayed on the recording.
//! That lets the shipped law and the prototypes be compared on the same signal, sample for sample.
//!
//! Run the table with: `cargo test --lib auto_gain_research::tests::research_table -- --nocapture`

use crate::amp::CHUNK;
use crate::auto_gain::{AutoGain, AUTO_GAIN_RANGE_DB};
use crate::chain::{Layout, Pedal as P};
use crate::dsp::{db_to_gain, flush, one_pole};
use crate::pedals::{Board, Settings, MAX_CHANNELS};
use std::f32::consts::TAU;
use std::time::Instant;

const SR: f32 = 48_000.0;

/// How the loudness is measured before the mean square.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Weight {
    /// Plain RMS, as shipped.
    Flat,
    /// A bass band: 30 Hz to 1 kHz (2nd-order each side), so fuzz and drive harmonics above it
    /// stop raising the reading and the sub-bass rumble of a bad cable doesn't either.
    Bass,
    /// The same band reaching down to 20 Hz, so a sub-octave at 27.5 Hz is counted.
    Bass20,
    /// BS.1770 K-weighting (an RBJ approximation of the two stages at 48 kHz): a +4 dB high shelf
    /// at 1.68 kHz, then a 38 Hz high-pass.
    KWeight,
}

/// One gain law: the shipped constants, with one thing changed per prototype.
#[derive(Clone, Copy, Debug)]
struct Proto {
    name: &'static str,
    weight: Weight,
    measure_s: f32,
    quick_s: f32,
    follow_s: f32,
    cut_db_s: f32,
    boost_db_s: f32,
    range_db: f32,
}

const SHIPPED: Proto = Proto {
    name: "A shipped (flat RMS)",
    weight: Weight::Flat,
    measure_s: 0.4,
    quick_s: 0.05,
    follow_s: 0.25,
    cut_db_s: 24.0,
    boost_db_s: 3.0,
    range_db: AUTO_GAIN_RANGE_DB,
};

const VARIANTS: [Proto; 7] = [
    SHIPPED,
    Proto { name: "B bass band 30Hz-1kHz", weight: Weight::Bass, ..SHIPPED },
    Proto { name: "C K-weighted", weight: Weight::KWeight, ..SHIPPED },
    Proto { name: "D shipped, 200ms quick", quick_s: 0.2, ..SHIPPED },
    Proto { name: "E shipped, boost 6dB/s", boost_db_s: 6.0, ..SHIPPED },
    Proto { name: "F bass band 20Hz-1kHz", weight: Weight::Bass20, ..SHIPPED },
    Proto { name: "G D + E (200ms, 6dB/s)", quick_s: 0.2, boost_db_s: 6.0, ..SHIPPED },
];

// ---- filters -------------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Bq {
    b: [f32; 3],
    a: [f32; 2],
    x: [f32; 2],
    y: [f32; 2],
}

impl Bq {
    fn new(b0: f32, b1: f32, b2: f32, a0: f32, a1: f32, a2: f32) -> Self {
        Self { b: [b0 / a0, b1 / a0, b2 / a0], a: [a1 / a0, a2 / a0], x: [0.0; 2], y: [0.0; 2] }
    }
    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.b[1] * self.x[0] + self.b[2] * self.x[1] - self.a[0] * self.y[0] - self.a[1] * self.y[1];
        self.x = [x, self.x[0]];
        self.y = [flush(y), self.y[0]];
        self.y[0]
    }
}

fn high_pass(fc: f32, q: f32) -> Bq {
    let w = TAU * fc / SR;
    let (c, al) = (w.cos(), w.sin() / (2.0 * q));
    Bq::new((1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0, 1.0 + al, -2.0 * c, 1.0 - al)
}

fn low_pass(fc: f32, q: f32) -> Bq {
    let w = TAU * fc / SR;
    let (c, al) = (w.cos(), w.sin() / (2.0 * q));
    Bq::new((1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0, 1.0 + al, -2.0 * c, 1.0 - al)
}

/// RBJ high shelf with slope S = 1.
fn high_shelf(fc: f32, db: f32) -> Bq {
    let a = 10f32.powf(db / 40.0);
    let w = TAU * fc / SR;
    let (c, s) = (w.cos(), w.sin());
    let beta = 2.0 * a.sqrt() * (s / 2.0 * 2f32.sqrt());
    Bq::new(
        a * ((a + 1.0) + (a - 1.0) * c + beta),
        -2.0 * a * ((a - 1.0) + (a + 1.0) * c),
        a * ((a + 1.0) + (a - 1.0) * c - beta),
        (a + 1.0) - (a - 1.0) * c + beta,
        2.0 * ((a - 1.0) - (a + 1.0) * c),
        (a + 1.0) - (a - 1.0) * c - beta,
    )
}

struct Weigher {
    stages: Vec<Bq>,
}

impl Weigher {
    fn new(w: Weight) -> Self {
        let stages = match w {
            Weight::Flat => vec![],
            Weight::Bass => vec![high_pass(30.0, 0.707), low_pass(1_000.0, 0.707)],
            Weight::Bass20 => vec![high_pass(20.0, 0.707), low_pass(1_000.0, 0.707)],
            Weight::KWeight => vec![high_shelf(1_681.97, 4.0), high_pass(38.13, 0.5)],
        };
        Self { stages }
    }
    #[inline]
    fn run(&mut self, x: f32) -> f32 {
        self.stages.iter_mut().fold(x, |v, s| s.run(v))
    }
}

// ---- gain laws -----------------------------------------------------------------------------

/// The gain law of `AutoGain`, with the parameters of `p`, replayed on recorded signals. Returns
/// the linear gain applied to each sample. The gating is the shipped gating, unchanged.
fn simulate(p: &Proto, ins: &[f32], outs: &[f32]) -> Vec<f32> {
    let measure = one_pole(SR, p.measure_s);
    let quick = one_pole(SR, p.quick_s);
    let follow = one_pole(SR, p.follow_s);
    let (max_cut, max_boost) = (p.cut_db_s / SR, p.boost_db_s / SR);
    let (mut wi, mut wo) = (Weigher::new(p.weight), Weigher::new(p.weight));
    let (mut in_ms, mut out_ms, mut in_q, mut out_q) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    let mut gain_db = 0.0f32;
    let mut gains = Vec::with_capacity(ins.len());
    for (&i, &o) in ins.iter().zip(outs) {
        let xi = wi.run(i);
        let xo = wo.run(o);
        let (mi, mo) = (xi * xi, xo * xo);
        in_ms = flush(in_ms + measure * (mi - in_ms));
        in_q = flush(in_q + quick * (mi - in_q));
        out_ms = flush(out_ms + measure * (mo - out_ms));
        out_q = flush(out_q + quick * (mo - out_q));
        let playing = in_q > 1e-5;
        let muted = out_q < in_q * 1e-4;
        let falling = in_q < in_ms * 0.25 || out_q < out_ms * 0.25;
        if playing && !muted && !falling {
            let target = (10.0 * (in_q / out_q).log10()).clamp(-p.range_db, p.range_db);
            gain_db += ((target - gain_db) * follow).clamp(-max_cut, max_boost);
        }
        gains.push(db_to_gain(gain_db));
    }
    gains
}

/// The shipped `AutoGain` struct, run on the recording one sample at a time.
fn shipped(ins: &[f32], outs: &[f32]) -> Vec<f32> {
    let mut ag = AutoGain::new(SR);
    ag.set(true);
    ins.iter().zip(outs).map(|(&i, &o)| {
        ag.listen_in(&[i]);
        ag.listen_out(&[o])
    }).collect()
}

// ---- recording -----------------------------------------------------------------------------

fn at(t: f32) -> usize {
    (t * SR) as usize
}

/// Runs the board with auto gain off, switching settings at the given sample ends, and records
/// the input and the board's output before Output and auto gain (Output is 0 dB).
fn record(layout: &Layout, phases: &[(usize, Settings)], input: fn(usize) -> f32) -> (Vec<f32>, Vec<f32>) {
    let total = phases.last().map_or(0, |p| p.0);
    let mut board = Board::new(SR);
    board.set_order(layout);
    let (mut ins, mut outs) = (Vec::with_capacity(total), Vec::with_capacity(total));
    let mut start = 0;
    for (end, settings) in phases {
        board.set_block(settings);
        while start < *end {
            let len = CHUNK.min(*end - start);
            let mut frames = [[0.0f32; MAX_CHANNELS]; CHUNK];
            for (t, f) in frames[..len].iter_mut().enumerate() {
                f[0] = input(start + t);
                ins.push(f[0]);
            }
            board.process_chunk(&mut frames[..len], 1);
            outs.extend(frames[..len].iter().map(|f| f[0]));
            start += len;
        }
    }
    (ins, outs)
}

// ---- inputs --------------------------------------------------------------------------------

/// A sustained low E and its octave.
fn note(i: usize) -> f32 {
    0.2 * (TAU * 55.0 * i as f32 / SR).sin() + 0.08 * (TAU * 110.0 * i as f32 / SR).sin()
}

/// A pluck every 0.6 s, each decaying with a 0.5 s time constant.
fn pluck(i: usize) -> f32 {
    let t = (i % 28_800) as f32 / SR;
    let env = (-t / 0.5).exp();
    0.25 * env * (TAU * 55.0 * t).sin() + 0.1 * env * (TAU * 110.0 * t).sin()
}

/// The sustained note, with a gap of silence from 12 s to 16 s.
fn note_gap(i: usize) -> f32 {
    let t = i as f32 / SR;
    if (12.0..16.0).contains(&t) { 0.0 } else { note(i) }
}

// ---- settings and layouts ------------------------------------------------------------------

fn base() -> Settings {
    let mut s = Settings::default();
    s.output_db = 0.0;
    s.auto_gain = false;
    s
}

fn drive_on() -> Settings {
    let mut s = base();
    s.drive.on = true;
    s.drive.drive = 0.7;
    s.drive.level_db = 6.0;
    s
}

fn fuzz_on() -> Settings {
    let mut s = base();
    s.fuzz.on = true;
    s.fuzz.fuzz = 0.8;
    s
}

fn oct_on() -> Settings {
    let mut s = base();
    s.oct.on = true;
    s.oct.dry = 0.0;
    s.oct.sub = 1.0;
    s.oct.up = 0.0;
    s.oct.sub2 = 0.0;
    s
}

fn reverb_on() -> Settings {
    let mut s = base();
    s.reverb.on = true;
    s.reverb.decay = 0.9;
    s.reverb.mix = 0.9;
    s
}

fn comp_on() -> Settings {
    let mut s = base();
    s.comp.on = true;
    s.comp.ratio = 8.0;
    s
}

/// A realistic cut: the EQ's output level 8 dB down (a -15 dB cut is past the range, see ADR 0050).
fn eq_cut() -> Settings {
    let mut s = base();
    s.eq.on = true;
    s.eq.level_db = -8.0;
    s
}

/// The effect in slot one, the rest of the board off (order filled from the other pedals).
fn layout_with(p: P) -> Layout {
    let mut v = vec![p];
    for q in [P::Eq, P::Delay, P::Chorus, P::Filter, P::Oct, P::Comp, P::Drive, P::Fuzz] {
        if q != p && v.len() < 7 {
            v.push(q);
        }
    }
    let arr: [P; 7] = v.try_into().expect("seven pedals");
    Layout::from(arr)
}

/// An effect on from 4 s to 14 s, off before and after, a 24 s recording.
struct Case {
    name: &'static str,
    layout: Layout,
    input: fn(usize) -> f32,
    phases: Vec<(usize, Settings)>,
}

fn effect_case(name: &'static str, p: P, on: fn() -> Settings, input: fn(usize) -> f32) -> Case {
    Case { name, layout: layout_with(p), input, phases: vec![(at(4.0), base()), (at(14.0), on()), (at(24.0), base())] }
}

fn cases() -> Vec<Case> {
    vec![
        effect_case("overdrive, sustained note", P::Drive, drive_on, note),
        effect_case("fuzz, sustained note", P::Fuzz, fuzz_on, note),
        effect_case("octave down, sustained note", P::Oct, oct_on, note),
        effect_case("compressor 8:1, sustained note", P::Comp, comp_on, note),
        effect_case("EQ -15 dB, sustained note", P::Eq, eq_cut, note),
        effect_case("overdrive, plucked notes", P::Drive, drive_on, pluck),
        effect_case("reverb 50%, plucked notes", P::Reverb, reverb_on, pluck),
    ]
}

// ---- metrics -------------------------------------------------------------------------------

fn db(g: f32) -> f32 {
    20.0 * g.log10()
}

fn win(v: &[f32], a: f32, b: f32) -> &[f32] {
    &v[at(a)..at(b)]
}

fn mean(x: &[f32]) -> f32 {
    x.iter().sum::<f32>() / x.len().max(1) as f32
}

fn ms(x: &[f32]) -> f32 {
    x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32
}

fn sd(x: &[f32]) -> f32 {
    let m = mean(x);
    (x.iter().map(|v| (v - m) * (v - m)).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn range(x: &[f32]) -> f32 {
    let (lo, hi) = x.iter().fold((f32::MAX, f32::MIN), |(l, h), &v| (l.min(v), h.max(v)));
    hi - lo
}

fn ratio_db(out: &[f32], inp: &[f32]) -> f32 {
    10.0 * (ms(out) / ms(inp).max(1e-12)).log10()
}

/// Seconds from `from` until the gain first sits within 1 dB of `target`, or infinity.
fn settle(gdb: &[f32], from: f32, to: f32, target: f32) -> f32 {
    (at(from)..at(to)).find(|&i| (gdb[i] - target).abs() < 1.0).map_or(f32::INFINITY, |i| (i - at(from)) as f32 / SR)
}

#[derive(Debug, Clone, Copy)]
struct Row {
    rise_s: f32,
    fall_s: f32,
    err_db: f32,
    ripple_db: f32,
    sd_db: f32,
    err_off_db: f32,
}

fn effect_row(ins: &[f32], outs: &[f32], gains: &[f32]) -> Row {
    let gdb: Vec<f32> = gains.iter().map(|&g| db(g)).collect();
    let og: Vec<f32> = outs.iter().zip(gains).map(|(o, g)| o * g).collect();
    let g_on = mean(win(&gdb, 12.0, 14.0));
    let g_off = mean(win(&gdb, 22.0, 24.0));
    Row {
        rise_s: settle(&gdb, 4.0, 14.0, g_on),
        fall_s: settle(&gdb, 14.0, 24.0, g_off),
        err_db: ratio_db(win(&og, 12.0, 14.0), win(ins, 12.0, 14.0)),
        ripple_db: range(win(&gdb, 12.0, 14.0)),
        sd_db: sd(win(&gdb, 12.0, 14.0)),
        err_off_db: ratio_db(win(&og, 22.0, 24.0), win(ins, 22.0, 24.0)),
    }
}

/// Gap row: (largest gain move during the gap, seconds to return to the level before it, error after).
fn gap_row(ins: &[f32], outs: &[f32], gains: &[f32]) -> (f32, f32, f32) {
    let gdb: Vec<f32> = gains.iter().map(|&g| db(g)).collect();
    let og: Vec<f32> = outs.iter().zip(gains).map(|(o, g)| o * g).collect();
    let before = mean(win(&gdb, 11.0, 12.0));
    let drift = win(&gdb, 12.0, 16.0).iter().map(|v| (v - before).abs()).fold(0.0, f32::max);
    (drift, settle(&gdb, 16.0, 24.0, before), ratio_db(win(&og, 22.0, 24.0), win(ins, 22.0, 24.0)))
}

// ---- tests ---------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    /// The replay of the shipped law must match the shipped struct, so the prototypes are compared
    /// against the real thing.
    #[test]
    fn replay_of_the_shipped_law_matches_the_struct() {
        let c = &cases()[0];
        let (ins, outs) = record(&c.layout, &c.phases, c.input);
        let a = simulate(&SHIPPED, &ins, &outs);
        let b = shipped(&ins, &outs);
        let worst = a.iter().zip(&b).map(|(x, y)| (db(*x) - db(*y)).abs()).fold(0.0, f32::max);
        assert!(worst < 0.01, "replay differs from the struct by {worst} dB");
    }

    /// The board, run with auto gain on, reports the same gain as the offline replay.
    #[test]
    fn offline_replay_matches_the_board() {
        let c = &cases()[0];
        let (ins, outs) = record(&c.layout, &c.phases, c.input);
        let gains = shipped(&ins, &outs);
        // The same schedule, with auto gain on: the board's own readout after each chunk.
        let mut board = Board::new(SR);
        board.set_order(&c.layout);
        let mut worst = 0.0f32;
        let mut start = 0;
        for (end, settings) in &c.phases {
            let mut s = settings.clone();
            s.auto_gain = true;
            board.set_block(&s);
            while start < *end {
                let len = CHUNK.min(*end - start);
                let mut frames = [[0.0f32; MAX_CHANNELS]; CHUNK];
                for (t, f) in frames[..len].iter_mut().enumerate() {
                    f[0] = (c.input)(start + t);
                }
                board.process_chunk(&mut frames[..len], 1);
                start += len;
                let on_board = board.readout().auto_gain_db;
                worst = worst.max((on_board - db(gains[start - 1])).abs());
            }
        }
        assert!(worst < 0.05, "board and replay differ by {worst} dB");
    }

    /// The printed comparison: every prototype on every case, plus silence, the tuner mute and CPU.
    #[test]
    fn research_table() {
        println!("\n== Effects (rise/fall = seconds to within 1 dB; err = output vs input level, dB) ==");
        for c in cases() {
            let (ins, outs) = record(&c.layout, &c.phases, c.input);
            println!("\n-- {}", c.name);
            println!("{:<26} {:>6} {:>6} {:>7} {:>7} {:>6} {:>8}", "law", "rise", "fall", "err", "ripple", "sd", "err_off");
            for p in VARIANTS {
                let g = simulate(&p, &ins, &outs);
                let r = effect_row(&ins, &outs, &g);
                println!(
                    "{:<26} {:>6.2} {:>6.2} {:>7.2} {:>7.2} {:>6.2} {:>8.2}",
                    p.name, r.rise_s, r.fall_s, r.err_db, r.ripple_db, r.sd_db, r.err_off_db
                );
            }
        }

        println!("\n== Silence (overdrive, note 0-12 s, silence 12-16 s, note 16-24 s) ==");
        let drive_all = Layout::from([P::Drive, P::Eq, P::Delay, P::Chorus, P::Filter, P::Oct, P::Comp]);
        let (ins, outs) = record(&drive_all, &[(at(24.0), drive_on())], note_gap);
        println!("{:<26} {:>12} {:>14} {:>10}", "law", "gap move dB", "recover s", "err after");
        for p in VARIANTS {
            let g = simulate(&p, &ins, &outs);
            let (d, rec, err) = gap_row(&ins, &outs, &g);
            println!("{:<26} {:>12.2} {:>14.2} {:>10.2}", p.name, d, rec, err);
        }

        println!("\n== Tuner mute (overdrive, note throughout, tuner mutes 12-16 s) ==");
        let mut tuner_on = drive_on();
        tuner_on.tuner.on = true;
        let mut tuner_mute = tuner_on.clone();
        tuner_mute.tuner.mute = true;
        let tuner_layout = Layout::from([P::Tuner, P::Drive, P::Eq, P::Delay, P::Chorus, P::Filter, P::Oct]);
        let (ins, outs) = record(&tuner_layout, &[(at(12.0), tuner_on), (at(16.0), tuner_mute.clone()), (at(24.0), tuner_mute)], note);
        println!("{:<26} {:>12} {:>14}", "law", "drift dB", "recover s");
        for p in VARIANTS {
            let g = simulate(&p, &ins, &outs);
            let (d, rec, _) = gap_row(&ins, &outs, &g);
            println!("{:<26} {:>12.2} {:>14.2}", p.name, d, rec);
        }

        println!("\n== CPU (debug build, one 24 s mono run of the gain law alone) ==");
        let c = &cases()[0];
        let (ins, outs) = record(&c.layout, &c.phases, c.input);
        for p in VARIANTS {
            let t = Instant::now();
            let g = simulate(&p, &ins, &outs);
            let ns = t.elapsed().as_nanos() as f32 / ins.len() as f32;
            println!("{:<26} {:>8.1} ns/sample", p.name, ns);
            assert!(g.iter().all(|x| x.is_finite()));
        }
        let t = Instant::now();
        let g = shipped(&ins, &outs);
        println!("{:<26} {:>8.1} ns/sample (struct)", "shipped AutoGain", t.elapsed().as_nanos() as f32 / ins.len() as f32);
        assert!(g.iter().all(|x| x.is_finite()));
    }
}
