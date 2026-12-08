//! Research prototypes for the octaver (ADR 0030, proposed). Test-only: nothing here is wired
//! into the plugin, and `Octaver` in `pedals.rs` is untouched.
//!
//! Three variants run on the same synthetic bass signals, all sub-octave only (dry, up and
//! sub2 off), mono, 48 kHz:
//! - `Board` with the current `Octaver` (the baseline, run through the public API);
//! - `FlipGated`: the same flip-flop on zero crossings, with a lock-out after each detected
//!   crossing (a dead time of 0.6 of the tracked period) and a level gate;
//! - `SinePll`: the same tracker, but the sub is a sine at half the tracked frequency whose
//!   phase is locked to the note's zero crossings, with the same level and gate.
//!
//! Run: `cargo test --lib octaver_research -- --nocapture`. Set `OCT_RENDER_DIR` to write
//! 32-bit float WAVs of every input and output.

use std::f32::consts::{PI, TAU};
use std::path::PathBuf;

use crate::dsp::{flush, Biquad, Coeffs};
use crate::pedals::{Board, OctSettings, Settings};

const SR: f32 = 48_000.0;
/// Dead time after a detected crossing, as a fraction of the tracked period.
const LOCK: f32 = 0.6;
/// The gate opens while the level is above this fraction of its slow peak (about -40 dB).
const GATE_RATIO: f32 = 0.01;
/// The slow peak falls to 1/e in about 2 s.
const PEAK_DECAY: f32 = 0.999_999_0;

// ------------------------------------------------------------------ signals

struct Lcg(u32);

impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
    }
}

#[derive(Clone)]
struct Note {
    start: f32,
    hz: f32,
    dur: f32,
    tau: f32,
    amp: f32,
    harm: [f32; 6],
}

/// Plucked notes: decaying harmonics, plus a 3 ms noise click at each onset, as a pick makes.
fn render(notes: &[Note], total_s: f32) -> Vec<f32> {
    let n = (total_s * SR) as usize;
    let mut out = vec![0.0; n];
    let mut rng = Lcg(12_345);
    for note in notes {
        let s0 = (note.start * SR) as usize;
        let len = (note.dur * SR) as usize;
        for k in 0..len {
            let i = s0 + k;
            if i >= n {
                break;
            }
            let t = k as f32 / SR;
            let env = (-t / note.tau).exp() * note.amp;
            let mut v = 0.0;
            for (h, a) in note.harm.iter().enumerate() {
                v += a * (TAU * note.hz * (h as f32 + 1.0) * t).sin();
            }
            out[i] += env * v / 2.5;
            if t < 0.003 {
                out[i] += 0.05 * rng.next() * (1.0 - t / 0.003);
            }
        }
    }
    out
}

const NORMAL: [f32; 6] = [1.0, 0.5, 0.3, 0.2, 0.1, 0.05];
const BRIGHT: [f32; 6] = [1.0, 0.9, 0.7, 0.5, 0.4, 0.3];

struct Scenario {
    name: &'static str,
    input: Vec<f32>,
    /// (start s, end s, note Hz): the Hz the sub should track in that span.
    segs: Vec<(f32, f32, f32)>,
    /// The onset of a single pluck, for the onset-time measure.
    onset: Option<f32>,
    /// Whether to measure the decay tail (a single long pluck).
    tail: bool,
}

fn pluck(name: &'static str, hz: f32, harm: [f32; 6]) -> Scenario {
    let dur = 3.0;
    let note = Note { start: 0.0, hz, dur, tau: 0.5, amp: 0.35, harm };
    Scenario { name, input: render(&[note], dur + 0.1), segs: vec![(0.0, dur, hz)], onset: Some(0.0), tail: true }
}

fn fast_passage() -> Scenario {
    let hzs = [41.2, 49.0, 55.0, 61.7, 82.4, 61.7, 55.0, 49.0];
    let step = 0.15;
    let notes: Vec<Note> = hzs
        .iter()
        .enumerate()
        .map(|(i, &hz)| Note { start: i as f32 * step, hz, dur: step, tau: 0.12, amp: 0.35, harm: NORMAL })
        .collect();
    let segs = hzs.iter().enumerate().map(|(i, &hz)| (i as f32 * step, (i + 1) as f32 * step, hz)).collect();
    Scenario { name: "fast passage (16ths)", input: render(&notes, 1.4), segs, onset: None, tail: false }
}

fn chord() -> Scenario {
    let notes = [
        Note { start: 0.0, hz: 41.2, dur: 2.0, tau: 1.0, amp: 0.35, harm: NORMAL },
        Note { start: 0.0, hz: 61.7, dur: 2.0, tau: 1.0, amp: 0.35, harm: NORMAL },
    ];
    // The lowest note is the one the octaver should follow.
    Scenario { name: "E1+B1 chord (follow E1)", input: render(&notes, 2.1), segs: vec![(0.0, 2.0, 41.2)], onset: None, tail: false }
}

fn scenarios() -> Vec<Scenario> {
    vec![
        pluck("E1 41.2 Hz pluck", 41.2, NORMAL),
        pluck("B0 30.9 Hz pluck (5-string low B)", 30.87, NORMAL),
        pluck("E1 41.2 Hz bright pluck", 41.2, BRIGHT),
        pluck("B1 61.7 Hz bright pluck", 61.74, BRIGHT),
        fast_passage(),
        chord(),
    ]
}

// ------------------------------------------------------------------ the variants

/// The current `Octaver`, sub only, through the public board API.
fn baseline(input: &[f32]) -> Vec<f32> {
    let mut s = Settings::default();
    s.oct = OctSettings { on: true, sub: 1.0, dry: 0.0, up: 0.0, sub2: 0.0 };
    let mut board = Board::new(SR);
    board.set_block(&s);
    // `Board::process` takes one frame at a time.
    input
        .iter()
        .map(|&x| {
            let mut frame = [x];
            board.process(&mut frame);
            frame[0]
        })
        .collect()
}

/// A zero-crossing tracker with hysteresis (as the current octaver) and a dead time.
struct Track {
    pre: [Biquad; 2],
    floor: f32,
    positive: bool,
    n: u64,
    seen: u64,
    last: u64,
    /// The tracked period in samples, 0 until two crossings have been accepted.
    t_est: f32,
}

impl Track {
    fn new() -> Self {
        let lp = Biquad::new(Coeffs::lowpass(SR, 260.0, 0.707));
        Self { pre: [lp, lp], floor: 0.0, positive: false, n: 0, seen: 0, last: 0, t_est: 0.0 }
    }

    /// Returns the 260 Hz-filtered note and whether an upward crossing was accepted.
    fn step(&mut self, x: f32) -> (f32, bool) {
        let first = self.pre[0].process(x);
        let low = self.pre[1].process(first);
        self.floor = flush(self.floor * 0.9995).max(low.abs() * 0.05);
        let h = self.floor + 1e-5;
        self.n += 1;
        let mut rise = false;
        if !self.positive && low > h {
            self.positive = true;
            let since_seen = (self.n - self.seen) as f32;
            self.seen = self.n;
            // A note that has stopped for more than two periods resets the tracker.
            if self.t_est > 0.0 && (self.n - self.last) as f32 > 2.0 * self.t_est {
                self.t_est = 0.0;
            }
            let blocked = self.t_est > 0.0 && since_seen < LOCK * self.t_est;
            if !blocked {
                if self.last > 0 {
                    let p = (self.n - self.last) as f32;
                    self.t_est = if self.t_est == 0.0 { p } else { 0.8 * self.t_est + 0.2 * p };
                }
                self.last = self.n;
                rise = true;
            }
        } else if self.positive && low < -h {
            self.positive = false;
        }
        (low, rise)
    }
}

/// The flip-flop octave, with a lock-out and a level gate.
struct FlipGated {
    t: Track,
    level: Biquad,
    post: Biquad,
    gate_lp: Biquad,
    flip: bool,
    peak: f32,
}

impl FlipGated {
    fn new() -> Self {
        Self {
            t: Track::new(),
            level: Biquad::new(Coeffs::lowpass(SR, 60.0, 0.707)),
            post: Biquad::new(Coeffs::lowpass(SR, 140.0, 0.707)),
            gate_lp: Biquad::new(Coeffs::lowpass(SR, 20.0, 0.707)),
            flip: false,
            peak: 0.0,
        }
    }

    fn process(&mut self, x: f32) -> f32 {
        let (low, rise) = self.t.step(x);
        if rise {
            self.flip = !self.flip;
        }
        let l = self.level.process(low.abs()) * 2.2;
        self.peak = l.max(self.peak * PEAK_DECAY);
        let target = if l > GATE_RATIO * self.peak { 1.0 } else { 0.0 };
        let g = self.gate_lp.process(target);
        let sq = if self.flip { 1.0 } else { -1.0 };
        self.post.process(sq * l) * 2.0 * g
    }
}

/// A sine at half the tracked frequency, its phase locked to the note's crossings.
struct SinePll {
    t: Track,
    level: Biquad,
    gate_lp: Biquad,
    peak: f32,
    phase: f32,
    parity: bool,
    pending: f32,
}

impl SinePll {
    fn new() -> Self {
        Self {
            t: Track::new(),
            level: Biquad::new(Coeffs::lowpass(SR, 60.0, 0.707)),
            gate_lp: Biquad::new(Coeffs::lowpass(SR, 20.0, 0.707)),
            peak: 0.0,
            phase: 0.0,
            parity: false,
            pending: 0.0,
        }
    }

    fn process(&mut self, x: f32) -> f32 {
        let (low, rise) = self.t.step(x);
        if rise {
            // The sub crosses zero upwards on every other note cycle and downwards on the others.
            self.parity = !self.parity;
            let target = if self.parity { PI } else { 0.0 };
            let err = (target - self.phase + PI).rem_euclid(TAU) - PI;
            self.pending += err;
        }
        let l = self.level.process(low.abs()) * 2.2;
        self.peak = l.max(self.peak * PEAK_DECAY);
        let target = if l > GATE_RATIO * self.peak { 1.0 } else { 0.0 };
        let g = self.gate_lp.process(target);
        if self.t.t_est == 0.0 {
            return 0.0;
        }
        let period = self.t.t_est;
        // Spread the phase correction over one note cycle so the sine doesn't click.
        let corr = self.pending / period;
        self.pending -= corr;
        self.phase += TAU / (2.0 * period) + corr;
        if self.phase > TAU {
            self.phase -= TAU;
        } else if self.phase < 0.0 {
            self.phase += TAU;
        }
        self.phase.sin() * 2.0 * l * g
    }
}

fn run_variant(input: &[f32], f: impl Fn(&[f32]) -> Vec<f32>) -> Vec<f32> {
    f(input)
}

fn flip_gated(input: &[f32]) -> Vec<f32> {
    let mut p = FlipGated::new();
    input.iter().map(|&x| p.process(x)).collect()
}

fn sine_pll(input: &[f32]) -> Vec<f32> {
    let mut p = SinePll::new();
    input.iter().map(|&x| p.process(x)).collect()
}

// ------------------------------------------------------------------ measures

#[derive(Default, Debug)]
struct Stats {
    /// Sub cycles judged against the note's expected octave-down pitch.
    cycles: usize,
    /// Cycles more than 50 cents from the expected sub pitch.
    off: usize,
    /// Cycles that sound at the note's own pitch (one octave up of the sub).
    wrong_up: usize,
    /// Cycles at a quarter of the note's pitch (one octave down of the sub).
    wrong_down: usize,
    /// RMS error, in cents, of the cycles within an octave of the expected pitch.
    rms_cents: f32,
    /// Milliseconds from the onset until the sub's 10 ms RMS reaches half its settled RMS.
    onset_ms: f32,
    /// Seconds from the onset until the sub's 10 ms RMS falls below -60 dBFS (0 if never).
    sub_gone_s: f32,
    /// The same for the note itself.
    note_gone_s: f32,
}

const SKIP: f32 = 0.04;

fn rms_range(x: &[f32], a: f32, b: f32) -> f32 {
    let s = (a * SR) as usize;
    let e = ((b * SR) as usize).min(x.len());
    let v = &x[s..e];
    (v.iter().map(|v| v * v).sum::<f32>() / v.len() as f32).sqrt()
}

fn analyse(sc: &Scenario, sub: &[f32]) -> Stats {
    let mut st = Stats::default();
    let rises: Vec<usize> = (1..sub.len()).filter(|&i| sub[i - 1] <= 0.0 && sub[i] > 0.0).collect();
    let (mut acc, mut nacc) = (0.0f32, 0usize);
    for w in rises.windows(2) {
        let (a, b) = (w[0], w[1]);
        let ts = a as f32 / SR;
        let Some(&(_, _, hz)) = sc.segs.iter().find(|(s, e, _)| ts >= s + SKIP && ts < *e) else {
            continue;
        };
        // Cycles below -60 dBFS are numerical tail, not sound.
        let peak = sub[a..b].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        if peak < 1e-3 {
            continue;
        }
        let f = SR / (b - a) as f32;
        let c = 1200.0 * (f / (hz / 2.0)).log2();
        st.cycles += 1;
        if c.abs() > 50.0 {
            st.off += 1;
        }
        if (c - 1200.0).abs() < 100.0 {
            st.wrong_up += 1;
        }
        if (c + 1200.0).abs() < 100.0 {
            st.wrong_down += 1;
        }
        if c.abs() <= 600.0 {
            acc += c * c;
            nacc += 1;
        }
    }
    st.rms_cents = if nacc > 0 { (acc / nacc as f32).sqrt() } else { 0.0 };


    if let Some(on) = sc.onset {
        let settled = rms_range(sub, on + 0.3, on + 0.5);
        let start = (on * SR) as usize;
        let win = 480;
        st.onset_ms = f32::NAN;
        for i in start + win..sub.len() {
            let r = (sub[i - win..i].iter().map(|v| v * v).sum::<f32>() / win as f32).sqrt();
            if r >= 0.5 * settled {
                st.onset_ms = (i - start) as f32 / SR * 1000.0;
                break;
            }
        }
    }
    if sc.tail {
        let gone = |x: &[f32]| {
            (20..(3.0 * SR) as usize / 480)
                .map(|k| k as f32 * 0.01)
                .find(|&t| rms_range(x, t, t + 0.01) < 1e-3)
                .unwrap_or(0.0)
        };
        st.sub_gone_s = gone(sub);
        st.note_gone_s = gone(&sc.input);
    }
    st
}

fn write_wav(path: &PathBuf, x: &[f32]) {
    let spec = hound::WavSpec { channels: 1, sample_rate: SR as u32, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
    let mut w = hound::WavWriter::create(path, spec).expect("create wav");
    for &v in x {
        w.write_sample(v).expect("write sample");
    }
    w.finalize().expect("finalize wav");
}

fn print_row(label: &str, st: &Stats) {
    let pct = |n: usize| if st.cycles > 0 { 100.0 * n as f32 / st.cycles as f32 } else { 0.0 };
    println!(
        "  {label:<10} cycles {:>4}  off {:>5.1}%  +1 oct {:>5.1}%  -1 oct {:>5.1}%  rms {:>6.1} c  onset {:>6.1} ms  sub gone {:>4.2} s  note gone {:>4.2} s",
        st.cycles,
        pct(st.off),
        pct(st.wrong_up),
        pct(st.wrong_down),
        st.rms_cents,
        st.onset_ms,
        st.sub_gone_s,
        st.note_gone_s,
    );
}

#[test]
fn octaver_research_measurements() {
    let out_dir = std::env::var("OCT_RENDER_DIR").ok().map(PathBuf::from);
    if let Some(d) = &out_dir {
        std::fs::create_dir_all(d).expect("render dir");
    }
    println!("\nOctaver research: sub only, 48 kHz mono, latency 0 samples for all three.");
    for (idx, sc) in scenarios().iter().enumerate() {
        println!("\n{}", sc.name);
        let base = run_variant(&sc.input, baseline);
        let p1 = run_variant(&sc.input, flip_gated);
        let p2 = run_variant(&sc.input, sine_pll);
        for (label, y) in [("baseline", &base), ("flip-gate", &p1), ("sine-pll", &p2)] {
            assert!(y.iter().all(|v| v.is_finite()), "{label} produced a non-finite sample");
            print_row(label, &analyse(sc, y));
        }
        if let Some(d) = &out_dir {
            let slug = format!("{idx}");
            write_wav(&d.join(format!("{slug}_input.wav")), &sc.input);
            write_wav(&d.join(format!("{slug}_baseline.wav")), &base);
            write_wav(&d.join(format!("{slug}_flip_gated.wav")), &p1);
            write_wav(&d.join(format!("{slug}_sine_pll.wav")), &p2);
        }
    }
}


