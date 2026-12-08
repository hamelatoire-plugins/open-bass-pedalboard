//! Research prototype for the compressor (ADR 0026). Test-only: nothing here is wired into the
//! plugin, and the plugin's `Compressor` in `pedals.rs` is unchanged.
//!
//! Each variant is a per-sample mono compressor built from the same parts as the plugin's
//! (`comp_gain_db`, the same input, output and threshold), so the variants differ one step at a
//! time. The baseline is checked against the real `Board` by `baseline_matches_the_board`.
//!
//! Run the report with `cargo test --lib compressor_research -- --ignored --nocapture`. Set
//! `COMP_RESEARCH_DIR` to write before-and-after WAVs there.

use crate::pedals::{comp_gain_db, Board, Settings};
use std::f32::consts::TAU;

const SR: f32 = 48_000.0;

fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

fn coeff(ms: f32) -> f32 {
    if ms <= 0.0 {
        0.0
    } else {
        (-1.0 / (ms * 0.001 * SR)).exp()
    }
}

/// One variant. The plugin's compressor is `BASE`.
#[derive(Clone, Copy, Debug)]
struct Cfg {
    name: &'static str,
    /// Detect the mean square over `rms_ms` (RMS) instead of each sample's peak.
    rms: bool,
    rms_ms: f32,
    /// Sidechain high-pass in Hz (0 for none), so the detector ignores the fundamental.
    hp_hz: f32,
    /// Smooth the gain reduction in dB after the gain computer (Open Compressor ADR 0003), not
    /// the linear level before it, as the plugin does today.
    decoupled: bool,
    /// Program-dependent release: a fast stage at the Release time and a slow stage at 4x
    /// (Open Compressor ADR 0004: a 400 ms build-up with the attack time).
    two_stage: bool,
    /// 0 is the same level with no compression, 1 is fully compressed (parallel mix).
    blend: f32,
    /// Two-stage only: the fast stage's release in ms (0 for the Release time).
    fast_ms: f32,
    /// Two-stage only: the slow stage's release in ms (0 for 4 x the Release time).
    slow_ms: f32,
    input_db: f32,
    ratio: f32,
    output_db: f32,
    attack_ms: f32,
    release_ms: f32,
}

const BASE: Cfg = Cfg {
    name: "A baseline (plugin today)",
    rms: false,
    rms_ms: 0.0,
    hp_hz: 0.0,
    decoupled: false,
    two_stage: false,
    blend: 1.0,
    fast_ms: 0.0,
    slow_ms: 0.0,
    input_db: 6.0,
    ratio: 4.0,
    output_db: 6.0,
    attack_ms: 5.0,
    release_ms: 200.0,
};

fn variants() -> Vec<Cfg> {
    let b = BASE;
    let c = Cfg {
        name: "C RMS 20 ms, smoothed",
        rms: true,
        rms_ms: 20.0,
        decoupled: true,
        ..b
    };
    let g = Cfg {
        name: "G C + sidechain HP 25 Hz",
        hp_hz: 25.0,
        ..c
    };
    // Two-stage release, with the fast stage at the Release time (E), at 50 ms (H), and the slow
    // stage at the Release time with the fast stage at 50 ms (I).
    let e = Cfg {
        name: "E G + two stages (fast = Release)",
        two_stage: true,
        ..g
    };
    let h = Cfg {
        name: "H G + two stages (fast 50 ms)",
        two_stage: true,
        fast_ms: 50.0,
        ..g
    };
    let i = Cfg {
        name: "I G + two stages (fast 50, slow = Release)",
        two_stage: true,
        fast_ms: 50.0,
        slow_ms: 200.0,
        ..g
    };
    vec![
        b,
        Cfg {
            name: "B peak, gain reduction smoothed",
            decoupled: true,
            ..b
        },
        c,
        Cfg {
            name: "D C + sidechain HP 60 Hz",
            hp_hz: 60.0,
            ..c
        },
        g,
        e,
        h,
        i,
        Cfg {
            name: "F H + 50 % parallel blend",
            blend: 0.5,
            ..h
        },
    ]
}

/// A RBJ high-pass, Q = 1/sqrt(2), for the sidechain.
#[derive(Default)]
struct Hp {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Hp {
    fn new(hz: f32) -> Self {
        if hz <= 0.0 {
            return Self::default();
        }
        let w = TAU * hz / SR;
        let (cos, alpha) = (w.cos(), w.sin() / (2.0 * std::f32::consts::FRAC_1_SQRT_2));
        let a0 = 1.0 + alpha;
        let b0 = (1.0 + cos) / 2.0 / a0;
        Self {
            b0,
            b1: -(1.0 + cos) / a0,
            b2: b0,
            a1: -2.0 * cos / a0,
            a2: (1.0 - alpha) / a0,
            ..Self::default()
        }
    }

    fn run(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2
            - self.a1 * self.y1
            - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

struct Proto {
    cfg: Cfg,
    hp: Hp,
    /// Baseline: the smoothed linear level.
    env: f32,
    /// RMS: the running mean square.
    ms: f32,
    /// Smoothed gain reduction in dB (fast stage, and the slow stage's input with two stages).
    fast: f32,
    slow: f32,
    att: f32,
    rel: f32,
    ms_c: f32,
    slow_att: f32,
    slow_rel: f32,
    input: f32,
    out: f32,
}

impl Proto {
    fn new(cfg: Cfg) -> Self {
        Self {
            cfg,
            hp: Hp::new(cfg.hp_hz),
            env: 0.0,
            ms: 0.0,
            fast: 0.0,
            slow: 0.0,
            att: coeff(cfg.attack_ms),
            rel: coeff(if cfg.fast_ms > 0.0 {
                cfg.fast_ms
            } else {
                cfg.release_ms
            }),
            ms_c: coeff(cfg.rms_ms),
            slow_att: coeff(400.0),
            slow_rel: coeff(if cfg.slow_ms > 0.0 {
                cfg.slow_ms
            } else {
                4.0 * cfg.release_ms
            }),
            input: db_to_gain(cfg.input_db),
            out: db_to_gain(cfg.output_db),
        }
    }

    /// One sample in, `(output, gain reduction in dB)` out.
    fn step(&mut self, x: f32) -> (f32, f32) {
        let c = self.cfg;
        let sc = if c.hp_hz > 0.0 { self.hp.run(x) } else { x } * self.input;
        let gr = if !c.decoupled {
            let k = if sc.abs() > self.env {
                self.att
            } else {
                self.rel
            };
            self.env = sc.abs() + k * (self.env - sc.abs());
            comp_gain_db(20.0 * self.env.max(1e-6).log10(), c.ratio)
        } else {
            let level_db = if c.rms {
                self.ms = sc * sc + self.ms_c * (self.ms - sc * sc);
                10.0 * self.ms.max(1e-12).log10()
            } else {
                20.0 * sc.abs().max(1e-6).log10()
            };
            self.ballistics(comp_gain_db(level_db, c.ratio))
        };
        let y = x * self.input * self.out * ((1.0 - c.blend) + c.blend * db_to_gain(gr));
        (y, gr)
    }

    fn ballistics(&mut self, target: f32) -> f32 {
        let k = if target < self.fast {
            self.att
        } else {
            self.rel
        };
        self.fast = target + k * (self.fast - target);
        if !self.cfg.two_stage {
            return self.fast;
        }
        let k = if self.fast < self.slow {
            self.slow_att
        } else {
            self.slow_rel
        };
        self.slow = self.fast + k * (self.slow - self.fast);
        self.fast.min(self.slow)
    }
}

fn run(cfg: Cfg, x: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let mut p = Proto::new(cfg);
    x.iter().map(|&s| p.step(s)).unzip()
}

/// A bass note's harmonics, `count` of them, falling off as `h^-tilt`, normalised to |x| <= 1.
fn stack(t: f32, f0: f32, tilt: f32, count: usize) -> f32 {
    let (mut sum, mut norm) = (0.0, 0.0);
    for h in 1..=count {
        let a = (h as f32).powf(-tilt);
        sum += a * (TAU * h as f32 * f0 * t).sin();
        norm += a;
    }
    sum / norm
}

const E1: f32 = 41.2;

fn sustained(seconds: f32, amp: f32) -> Vec<f32> {
    (0..(seconds * SR) as usize)
        .map(|i| amp * stack(i as f32 / SR, E1, 1.0, 8))
        .collect()
}

/// A plucked low E: a decay of 0.6 s.
fn plucked(seconds: f32, amp: f32) -> Vec<f32> {
    (0..(seconds * SR) as usize)
        .map(|i| {
            let t = i as f32 / SR;
            amp * (-t / 0.6).exp() * stack(t, E1, 1.0, 6)
        })
        .collect()
}

/// Slaps: a 98 Hz stack with a fast onset, 80 ms decay and a 3 kHz click, five times, 0.25 s apart.
fn slap(seconds: f32) -> (Vec<f32>, Vec<usize>) {
    let n = (seconds * SR) as usize;
    let mut x = vec![0.0; n];
    let hits: Vec<usize> = (0..5).map(|k| (k as f32 * 0.25 * SR) as usize).collect();
    for &h in &hits {
        for i in 0..((0.5 * SR) as usize).min(n - h) {
            let t = i as f32 / SR;
            let ramp = (t / 0.002).min(1.0);
            let click = 0.3 * (-t / 0.002).exp() * (TAU * 3000.0 * t).sin();
            x[h + i] += 0.5 * ramp * (-t / 0.08).exp() * stack(t, 98.0, 0.5, 12) + click;
        }
    }
    (x, hits)
}

fn gain_at(gr: &[f32], from: f32, to: f32) -> f32 {
    let (a, b) = ((from * SR) as usize, (to * SR) as usize);
    gr[a..b].iter().sum::<f32>() / (b - a) as f32
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

fn db(ratio: f32) -> f32 {
    20.0 * ratio.max(1e-9).log10()
}

/// M1: gain-reduction ripple on a sustained low E (after settling), in dB peak to peak.
fn ripple(cfg: Cfg) -> (f32, f32) {
    let (_, gr) = run(cfg, &sustained(4.0, 0.1));
    let w = &gr[(2.0 * SR) as usize..(3.5 * SR) as usize];
    let (lo, hi) = w
        .iter()
        .fold((f32::MAX, f32::MIN), |(lo, hi), &g| (lo.min(g), hi.max(g)));
    (hi - lo, gain_at(&gr, 2.0, 3.5))
}

/// M2: how much the gain reduction moves from 10 ms block to block through a plucked note, in
/// dB per block (mean absolute change), and the reduction at 0.1 s, 1 s and 2.5 s.
fn pluck_roughness(cfg: Cfg) -> (f32, [f32; 3]) {
    let (_, gr) = run(cfg, &plucked(3.0, 0.3));
    let block = (0.010 * SR) as usize;
    let means: Vec<f32> = gr[(0.05 * SR) as usize..(2.5 * SR) as usize]
        .chunks(block)
        .map(|c| c.iter().sum::<f32>() / c.len() as f32)
        .collect();
    let rough =
        means.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f32>() / (means.len() - 1) as f32;
    (
        rough,
        [
            gain_at(&gr, 0.09, 0.11),
            gain_at(&gr, 0.95, 1.05),
            gain_at(&gr, 2.45, 2.55),
        ],
    )
}

/// M3: slap transient retention, averaged over the slaps after the first, against the same
/// settings' dry signal (the input and output gains with no compression). `snap` is the peak in
/// the first 5 ms, in dB relative to dry: how much of the attack the compressor removes. `crest`
/// is the change in peak-to-RMS ratio over the 0.2 s after each hit: negative is a squashed hit.
fn slap_contrast(cfg: Cfg) -> (f32, f32) {
    let (x, hits) = slap(1.4);
    let (y, _) = run(cfg, &x);
    let dry: Vec<f32> = x
        .iter()
        .map(|v| v * db_to_gain(cfg.input_db) * db_to_gain(cfg.output_db))
        .collect();
    let (mut snap_sum, mut crest_sum, mut n) = (0.0, 0.0, 0.0);
    for &h in &hits[1..] {
        let win = |v: &[f32], from: f32, to: f32| {
            v[h + (from * SR) as usize..h + (to * SR) as usize].to_vec()
        };
        snap_sum += db(peak(&win(&y, 0.0, 0.005)) / peak(&win(&dry, 0.0, 0.005)));
        let crest = |v: &[f32]| db(peak(v) / rms(v).max(1e-9));
        crest_sum += crest(&win(&y, 0.0, 0.2)) - crest(&win(&dry, 0.0, 0.2));
        n += 1.0;
    }
    (snap_sum / n, crest_sum / n)
}

/// M4: time from the end of a burst until the reduction is back within 1 dB, for a 50 ms and a
/// 1 s burst, and the ratio of the two (1 for program-independent release).
fn release_times(cfg: Cfg) -> (f32, f32) {
    let time = |burst: f32| {
        let mut x = sustained(burst, 0.25);
        x.extend(std::iter::repeat(0.0).take((2.5 * SR) as usize));
        let (_, gr) = run(cfg, &x);
        let end = (burst * SR) as usize;
        let back = gr[end..]
            .iter()
            .position(|&g| g > -1.0)
            .unwrap_or(gr.len() - end);
        back as f32 / SR * 1000.0
    };
    (time(0.05), time(1.0))
}

/// M5: steady gain reduction for a bass-like stack at four peak levels (the plugin's curve,
/// seen through each detector).
fn static_curve(cfg: Cfg) -> Vec<f32> {
    [0.03, 0.06, 0.12, 0.25]
        .iter()
        .map(|&a| {
            let x: Vec<f32> = (0..(2.0 * SR) as usize)
                .map(|i| a * stack(i as f32 / SR, E1, 1.0, 8))
                .collect();
            let (_, gr) = run(cfg, &x);
            gain_at(&gr, 1.0, 2.0)
        })
        .collect()
}

fn write_wav(path: &std::path::Path, samples: &[f32], scale: f32) {
    let data_len = samples.len() * 2;
    let mut b = Vec::with_capacity(44 + data_len);
    b.extend_from_slice(b"RIFF");
    b.extend(((36 + data_len) as u32).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend(1u16.to_le_bytes());
    b.extend((SR as u32).to_le_bytes());
    b.extend((SR as u32 * 2).to_le_bytes());
    b.extend(2u16.to_le_bytes());
    b.extend(16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend((data_len as u32).to_le_bytes());
    for &s in samples {
        let v = ((s * scale).clamp(-1.0, 1.0) * 32767.0).round() as i16;
        b.extend(v.to_le_bytes());
    }
    std::fs::write(path, b).expect("write wav");
}

/// Writes dry and each variant's render of one scenario, all at one shared gain so the
/// levels compare.
fn render(dir: &std::path::Path, name: &str, x: &[f32]) {
    let mut outs: Vec<(String, Vec<f32>)> = vec![("dry".into(), x.to_vec())];
    for cfg in variants() {
        // The first letter of the variant's name, A to F.
        outs.push((cfg.name[..1].to_string(), run(cfg, x).0));
    }
    let peak_all = outs.iter().map(|(_, y)| peak(y)).fold(0.0f32, f32::max);
    let scale = 0.89 / peak_all.max(1e-9);
    for (tag, y) in outs {
        write_wav(&dir.join(format!("{name}_{tag}.wav")), &y, scale);
    }
}

/// The baseline here must match the plugin's `Board` on a steady note, or the comparison is void.
#[test]
fn baseline_matches_the_board() {
    let mut s = Settings::default();
    s.comp.on = true;
    s.comp.input_db = 6.0;
    s.comp.ratio = 4.0;
    s.comp.output_db = 6.0;
    let mut board = Board::new(SR);
    board.set_block(&s);
    let x = sustained(2.0, 0.1);
    for &v in &x {
        board.process(&mut [v]);
    }
    let (_, gr) = run(BASE, &x);
    let proto = gr[gr.len() - 1];
    let real = board.readout().comp_reduction_db;
    assert!(
        (proto - real).abs() < 0.3,
        "prototype {proto} dB, board {real} dB"
    );
}

#[test]
#[ignore]
fn compressor_research_report() {
    println!("\n== M1 ripple: peak-to-peak GR on a sustained E1, 2-3.5 s. M2 pluck: mean block-to-block GR change, GR at 0.1/1/2.5 s.");
    println!("   M3 slap: snap = peak change in the first 5 ms, crest = peak/RMS change over 0.2 s (dB, vs dry). M4: release to within 1 dB after a 50 ms / 1 s burst.");
    println!("   M5: steady GR at four peak levels of the E1 stack (-30/-24/-18/-12 dBFS). All GR in dB, 0 is none.");
    println!("{:<30} | {:>7} {:>7} | {:>6} {:>6} {:>6} {:>6} | {:>6} {:>6} | {:>6} {:>6} | {:>6} {:>6} {:>6} {:>6}",
        "variant", "ripple", "meanGR", "rough", "gr.1", "gr1", "gr2.5", "snap", "crest", "50ms", "1s", "-30", "-24", "-18", "-12");
    for cfg in variants() {
        let (ripple_db, mean_gr) = ripple(cfg);
        let (rough, grs) = pluck_roughness(cfg);
        let (snap, crest) = slap_contrast(cfg);
        let (short, long) = release_times(cfg);
        let curve = static_curve(cfg);
        println!(
            "{:<30} | {:>7.2} {:>7.2} | {:>6.3} {:>6.2} {:>6.2} {:>6.2} | {:>+6.2} {:>+6.2} | {:>4.0}ms {:>4.0}ms | {:>6.2} {:>6.2} {:>6.2} {:>6.2}",
            cfg.name, ripple_db, mean_gr, rough, grs[0], grs[1], grs[2], snap, crest, short, long,
            curve[0], curve[1], curve[2], curve[3]
        );
    }

    if let Some(dir) = std::env::var_os("COMP_RESEARCH_DIR") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).expect("render dir");
        render(&dir, "pluck_E1", &plucked(3.0, 0.3));
        let (slap_x, _) = slap(1.4);
        render(&dir, "slap_E1", &slap_x);
        render(&dir, "sustain_E1", &sustained(4.0, 0.1));
        println!("WAVs written to {}", dir.display());
    }
}
