//! Research prototype for the bitcrusher for bass guitar (ADR 0048). Test-only: nothing here is
//! wired into the plugin, and the Bitcrusher in `effects.rs` and the `crusher.rs` DSP are unchanged.
//!
//! The shipped pedal (ADR 0025) splits the bass at 200 Hz with a 2nd-order low pass, crushes the
//! rest, and adds the low band back at the Lows amount. The crushed rest is the input minus that
//! low pass, so it keeps the low pass's leakage. The crusher then holds samples through a 4th-order
//! anti-alias low pass at 0.45 of the hold rate and quantizes mid-tread with no dither. This file
//! rebuilds that chain as a small `Line` with the knobs the research question asks about, so each
//! option is measured against the shipped one:
//!
//! - **Split:** the shipped subtraction (`Subtract2`), or a true high pass on the crushed band
//!   (`Highpass2`), or a 4th-order Linkwitz-Riley pair (`Highpass4`), at 100, 200 or 300 Hz.
//! - **Aliasing:** an extra 8th-order Butterworth anti-alias ahead of the crusher's own 4th.
//! - **Noise floor on decays:** mid-tread (shipped), mid-rise, TPDF dither, and a gate that closes
//!   on the input's envelope once a decay has fallen away.
//!
//! The `Line` with the shipped settings is checked against `effects::Bitcrusher`, so the numbers
//! here describe the shipped pedal and not a copy of it.
//!
//! Run the checks and the printed tables with `cargo test --lib crusher_research -- --nocapture`.
//! Run the timing with `cargo test --release --lib crusher_research -- --ignored --nocapture`.

use crate::crusher::{period_for_hz, Crusher, Settings as CrusherSettings};
use crate::dsp::{Biquad, Coeffs};
use crate::effects::{Bitcrusher, BitcrusherSettings, CRUSH_LOWS_HZ};
use crate::pedals::MAX_CHANNELS;
use crate::quantize::QuantizeMode;
use std::f32::consts::TAU;

const SR: f32 = 48_000.0;

/// The Butterworth Qs of an 8th-order low pass's four sections.
const BW8_Q: [f32; 4] = [0.509_796, 0.601_345, 0.899_976, 2.562_916];

/// How the bass is split between the clean low band and the crushed rest.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Split {
    /// Shipped: the crushed rest is the input minus a 2nd-order low pass (leaks the bass).
    Subtract2,
    /// The crushed rest is a true 2nd-order high pass; the clean band a 2nd-order low pass.
    Highpass2,
    /// Linkwitz-Riley 4th order: two Butterworth sections each side, a true high pass crushed.
    Highpass4,
}

/// One option set for the crusher chain.
#[derive(Clone, Copy, Debug)]
struct Crush {
    /// The split frequency in hertz.
    cross_hz: f32,
    /// 0 crushes the whole bass, 1 leaves the band under `cross_hz` clean.
    lows: f32,
    split: Split,
    /// An extra 8th-order anti-alias ahead of the crusher's own 4th-order filter.
    aa8: bool,
    bits: f32,
    rate_hz: f32,
    mode: QuantizeMode,
    dither: bool,
    /// The crusher's DC blocker, on the crushed signal.
    dc: bool,
    /// Closes the output when the input's envelope falls below this level, in dBFS.
    gate_db: Option<f32>,
}

impl Crush {
    /// The shipped pedal's defaults (`pedals.rs`): 6 bits, 6 kHz, Lows at 50 %, 200 Hz split.
    fn shipped() -> Self {
        Self {
            cross_hz: CRUSH_LOWS_HZ,
            lows: 0.5,
            split: Split::Subtract2,
            aa8: false,
            bits: 6.0,
            rate_hz: 6_000.0,
            mode: QuantizeMode::MidTread,
            dither: false,
            dc: false,
            gate_db: None,
        }
    }
}

/// One mono channel of the chain: the split, the optional extra anti-alias, the shipped crusher,
/// and the optional gate.
struct Line {
    cfg: Crush,
    lp: [Biquad; 2],
    hp: [Biquad; 2],
    aa: [Biquad; 4],
    crusher: Crusher,
    settings: CrusherSettings,
    env: f32,
    gate_gain: f32,
    gate_step: f32,
    release: f32,
}

impl Line {
    fn new(cfg: Crush) -> Self {
        let settings = CrusherSettings {
            bits: cfg.bits,
            fractional: true,
            period: period_for_hz(cfg.rate_hz as f64, SR as f64),
            pre_filter: true,
            post_filter: false,
            dc_blocker: cfg.dc,
            mode: cfg.mode,
            dither: cfg.dither,
            mix: 1.0,
            output: 1.0,
            ..CrusherSettings::default()
        };
        // Butterworth Q of each 2nd-order section; two of them at Q 0.707 make Linkwitz-Riley 4.
        let lp = Biquad::new(Coeffs::lowpass(SR, cfg.cross_hz, 0.707));
        let hp = Biquad::new(Coeffs::highpass(SR, cfg.cross_hz, 0.707));
        let aa = BW8_Q.map(|q| Biquad::new(Coeffs::lowpass(SR, 0.45 * cfg.rate_hz, q)));
        Self {
            cfg,
            lp: [lp; 2],
            hp: [hp; 2],
            aa,
            crusher: Crusher::new(SR, &settings),
            settings,
            env: 0.0,
            gate_gain: 1.0,
            gate_step: 1.0 / (0.002 * SR),
            release: (-1.0 / (0.05 * SR)).exp(),
        }
    }

    fn step(&mut self, x: f32) -> f32 {
        self.step_pair(x).0
    }

    /// The wet output, and the dry signal as the split sees it: for the 4th-order split the low
    /// and high bands sum to an allpass of x, so the dry signal can take the same phase and a Mix
    /// below 100 % doesn't comb the fundamental. Elsewhere the dry is x itself.
    fn step_pair(&mut self, x: f32) -> (f32, f32) {
        let mut low = self.lp[0].process(x);
        let mut dry = x;
        let mut high = match self.cfg.split {
            Split::Subtract2 => x - low,
            Split::Highpass2 => self.hp[0].process(x),
            Split::Highpass4 => {
                low = self.lp[1].process(low);
                let h = self.hp[0].process(x);
                let h = self.hp[1].process(h);
                dry = low + h;
                h
            }
        };
        let lows = self.cfg.lows;
        high += (1.0 - lows) * low;
        if self.cfg.aa8 {
            for s in &mut self.aa {
                high = s.process(high);
            }
        }
        let mut frame = [high];
        self.crusher.process(&self.settings, &mut frame);
        let mut y = frame[0] + lows * low;
        if let Some(db) = self.cfg.gate_db {
            self.env = x.abs().max(self.env * self.release);
            let target = if self.env > 10f32.powf(db / 20.0) { 1.0 } else { 0.0 };
            self.gate_gain += (target - self.gate_gain).clamp(-self.gate_step, self.gate_step);
            y *= self.gate_gain;
        }
        (y, dry)
    }
}

fn run(cfg: Crush, input: &[f32]) -> Vec<f32> {
    let mut line = Line::new(cfg);
    input.iter().map(|&x| line.step(x)).collect()
}

fn tone(hz: f32, amp: f32, n: usize) -> Vec<f32> {
    (0..n).map(|i| amp * (TAU * hz * i as f32 / SR).sin()).collect()
}

/// The last second of a two-second run, so the filters have settled and the window holds a whole
/// number of cycles of every integer frequency used here.
fn window(x: &[f32]) -> &[f32] {
    &x[x.len() - SR as usize..]
}

/// Amplitude of the sine at `hz` in a one-second window: a single-bin DFT, exact for integer hertz.
fn amp_at(x: &[f32], hz: f32) -> f32 {
    let (mut re, mut im) = (0f64, 0f64);
    for (i, &v) in x.iter().enumerate() {
        let p = TAU as f64 * hz as f64 * i as f64 / SR as f64;
        re += v as f64 * p.cos();
        im += v as f64 * p.sin();
    }
    (2.0 * (re * re + im * im).sqrt() / x.len() as f64) as f32
}

fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|&v| (v as f64) * (v as f64)).sum::<f64>() / x.len().max(1) as f64).sqrt()
}

fn db(x: f64) -> f64 {
    20.0 * x.max(1e-9).log10()
}

/// How the output of a pure tone at `hz` differs from the tone. The best-fit sine at `hz` gives the
/// gain and phase; what's left over is the crusher's own error (distortion, aliasing, leakage).
/// Phase is kept apart from the residual, since a split's allpass phase isn't damage to the bass.
struct Fit {
    gain_db: f64,
    phase_deg: f64,
    residual_db: f64,
}

fn fit(out: &[f32], hz: f32) -> Fit {
    let n = out.len() as f64;
    let (mut sc, mut ss) = (0f64, 0f64);
    for (i, &v) in out.iter().enumerate() {
        let p = TAU as f64 * hz as f64 * i as f64 / SR as f64;
        sc += v as f64 * p.cos();
        ss += v as f64 * p.sin();
    }
    let (a, b) = (2.0 * sc / n, 2.0 * ss / n);
    let mut e2 = 0f64;
    for (i, &v) in out.iter().enumerate() {
        let p = TAU as f64 * hz as f64 * i as f64 / SR as f64;
        let r = v as f64 - (a * p.cos() + b * p.sin());
        e2 += r * r;
    }
    let tone_rms = 0.5 / 2f64.sqrt();
    Fit {
        gain_db: db((a * a + b * b).sqrt() / 0.5),
        phase_deg: (-b).atan2(a).to_degrees(),
        residual_db: db((e2 / n).sqrt() / tone_rms),
    }
}

fn fit_of(cfg: Crush, hz: f32) -> Fit {
    let out = run(cfg, &tone(hz, 0.5, 2 * SR as usize));
    fit(window(&out), hz)
}

/// The level of the alias: a 4.7 kHz tone held at 6 kHz folds to 1.3 kHz. Run at 16 bits so
/// the quantizer's own noise doesn't mask it.
fn alias_db(cfg: Crush) -> f64 {
    let cfg = Crush { bits: 16.0, ..cfg };
    let input = tone(4_700.0, 0.5, 2 * SR as usize);
    let out = run(cfg, &input);
    db(amp_at(window(&out), 1_300.0) as f64 / 0.5)
}

/// A decaying bass note: 0.5 at 41 Hz, falling 70 dB over two seconds.
fn decay_input() -> Vec<f32> {
    (0..2 * SR as usize)
        .map(|i| {
            let t = i as f32 / SR;
            0.5 * 10f32.powf(-70.0 * t / 40.0) * (TAU * 41.0 * t).sin()
        })
        .collect()
}

struct Decay {
    tail_floor_db: f64,
    zero_fraction: f64,
    levels: usize,
    last_nonzero_s: f64,
}

fn decay(cfg: Crush) -> Decay {
    let out = run(cfg, &decay_input());
    let tail = &out[out.len() - (0.3 * SR) as usize..];
    let mut levels: Vec<u32> = tail.iter().map(|v| v.to_bits()).collect();
    levels.sort_unstable();
    levels.dedup();
    let last_nonzero = out.iter().rposition(|&v| v != 0.0).unwrap_or(0);
    Decay {
        tail_floor_db: db(rms(tail)),
        zero_fraction: tail.iter().filter(|&&v| v == 0.0).count() as f64 / tail.len() as f64,
        levels: levels.len(),
        last_nonzero_s: last_nonzero as f64 / SR as f64,
    }
}

fn describe(cfg: Crush) -> String {
    let split = match cfg.split {
        Split::Subtract2 => "shipped sub-2nd",
        Split::Highpass2 => "HP 2nd",
        Split::Highpass4 => "LR4 HP 4th",
    };
    format!(
        "{:>3.0} Hz {:<14} Lows {:.1}{} {}{}",
        cfg.cross_hz,
        split,
        cfg.lows,
        if cfg.aa8 { " AA8" } else { "    " },
        match cfg.mode {
            QuantizeMode::MidTread => "mid-tread",
            QuantizeMode::MidRise => "mid-rise",
        },
        if cfg.dither { " +TPDF" } else { "" }
    )
}

#[test]
fn prototype_matches_the_shipped_pedal() {
    // The Line must match the shipped Bitcrusher, so the options below are measured on the same
    // chain as the plugin. The shipped Bitcrusher fades in over 10 ms, so compare after that.
    let bc_settings = BitcrusherSettings {
        on: true,
        bits: 6.0,
        rate_hz: 6_000.0,
        mix: 1.0,
        lows: 0.5,
        level_db: 0.0,
    };
    let mut bc = Bitcrusher::new(SR);
    bc.set(&bc_settings);
    let input = tone(41.0, 0.5, 2 * SR as usize);
    let mut shipped = Vec::with_capacity(input.len());
    for &x in &input {
        let mut frame = [x; MAX_CHANNELS];
        bc.process(&mut frame, 1);
        shipped.push(frame[0]);
    }
    let ours = run(Crush::shipped(), &input);
    let from = SR as usize / 10;
    let err: Vec<f32> = shipped[from..].iter().zip(&ours[from..]).map(|(a, b)| a - b).collect();
    let mismatch = rms(&err) / rms(&shipped[from..]).max(1e-12);
    println!("shipped vs prototype: relative mismatch {mismatch:e}");
    assert!(mismatch < 1e-3, "prototype drifted from the shipped pedal: {mismatch}");
}

/// Gain of a Mix of 50 % wet against the dry, at `hz`, with the dry either plain or taken from the
/// split's own allpass sum. A split that shifts phase combs the fundamental against a plain dry.
fn mix_gain_db(cfg: Crush, hz: f32, aligned: bool) -> f64 {
    let input = tone(hz, 0.5, 2 * SR as usize);
    let mut line = Line::new(cfg);
    let mixed: Vec<f32> = input
        .iter()
        .map(|&x| {
            let (wet, dry) = line.step_pair(x);
            0.5 * wet + 0.5 * if aligned { dry } else { x }
        })
        .collect();
    fit(window(&mixed), hz).gain_db
}

#[test]
fn mix_at_half_combs_or_not() {
    let lr4 = Crush { split: Split::Highpass4, lows: 1.0, ..Crush::shipped() };
    let shipped = Crush { lows: 1.0, ..Crush::shipped() };
    println!("
== Mix 50 %, Lows 1: gain of the fundamental (dB) ==");
    println!("{:<44} {:>10} {:>10}", "option", "41 Hz", "100 Hz");
    for (name, cfg, aligned) in [
        ("shipped sub-2nd, plain dry", shipped, false),
        ("LR4 200 Hz, plain dry", lr4, false),
        ("LR4 200 Hz, dry from the split's allpass", lr4, true),
    ] {
        println!(
            "{:<44} {:>10.1} {:>10.1}",
            name,
            mix_gain_db(cfg, 41.0, aligned),
            mix_gain_db(cfg, 100.0, aligned)
        );
    }
    let plain = mix_gain_db(lr4, 100.0, false);
    let aligned = mix_gain_db(lr4, 100.0, true);
    assert!(aligned > plain + 1.5, "aligned dry should stop the comb: {plain} vs {aligned}");
}

#[test]
fn measure_options() {
    let base = Crush::shipped();

    println!("
== Bass tone through the chain (Lows as given; 6 bits, 6 kHz, mid-tread) ==");
    println!(
        "{:<44} {:>8} {:>8} {:>8} {:>8} {:>8} {:>8}",
        "option", "41 gain", "41 resid", "100 gain", "100 phs", "100 resid", "110 resid"
    );
    let mut rows = Vec::new();
    for lows in [0.0, 0.5, 1.0] {
        for cross in [100.0, 200.0, 300.0] {
            for split in [Split::Subtract2, Split::Highpass2, Split::Highpass4] {
                let cfg = Crush { lows, cross_hz: cross, split, ..base };
                let (f41, f100, f110) = (fit_of(cfg, 41.0), fit_of(cfg, 100.0), fit_of(cfg, 110.0));
                println!(
                    "{:<44} {:>8.1} {:>8.1} {:>8.1} {:>8.0} {:>8.1} {:>8.1}",
                    describe(cfg),
                    f41.gain_db,
                    f41.residual_db,
                    f100.gain_db,
                    f100.phase_deg,
                    f100.residual_db,
                    f110.residual_db
                );
                rows.push((cfg, f41.residual_db));
            }
        }
    }

    println!("
== Alias level: 4.7 kHz held at 6 kHz, 16 bits, dB re the input ==");
    for aa8 in [false, true] {
        let cfg = Crush { aa8, ..base };
        println!("{:<44} {:>8.1}", describe(cfg), alias_db(cfg));
    }

    println!("
== Decays: a 41 Hz note falling 70 dB in 2 s; tail = last 0.3 s ==");
    println!(
        "{:<44} {:>10} {:>8} {:>8} {:>12}",
        "option", "tail dBFS", "zero", "levels", "last nonzero"
    );
    let decays = [
        ("Lows 0.5, shipped (clean low band on)", base),
        ("Lows 0, shipped", Crush { lows: 0.0, ..base }),
        ("Lows 0, mid-rise", Crush { lows: 0.0, mode: QuantizeMode::MidRise, ..base }),
        (
            "Lows 0, mid-rise + DC blocker",
            Crush { lows: 0.0, mode: QuantizeMode::MidRise, dc: true, ..base },
        ),
        ("Lows 0, TPDF dither", Crush { lows: 0.0, dither: true, ..base }),
        ("Lows 0, gate at -50 dB", Crush { lows: 0.0, gate_db: Some(-50.0), ..base }),
        (
            "Lows 0, TPDF + gate at -50 dB",
            Crush { lows: 0.0, dither: true, gate_db: Some(-50.0), ..base },
        ),
    ];
    let mut decay_rows = Vec::new();
    for (name, cfg) in decays {
        let d = decay(cfg);
        println!(
            "{:<44} {:>10.1} {:>7.1}% {:>8} {:>10.2} s",
            name,
            d.tail_floor_db,
            d.zero_fraction * 100.0,
            d.levels,
            d.last_nonzero_s
        );
        decay_rows.push(d);
    }

    // What the option sets have to show. The true high pass must leak far less bass into the
    // crushed path than the shipped subtraction; the extra anti-alias must cut the alias; and the
    // gate with dither must put the tail floor well below dither alone.
    let shipped41 = rows
        .iter()
        .find(|(c, _)| c.split == Split::Subtract2 && c.lows == 1.0 && c.cross_hz == 200.0)
        .unwrap()
        .1;
    let lr4_41 = rows
        .iter()
        .find(|(c, _)| c.split == Split::Highpass4 && c.lows == 1.0 && c.cross_hz == 200.0)
        .unwrap()
        .1;
    println!("
41 Hz residual at Lows 1, 200 Hz: shipped {shipped41:.1} dB, LR4 {lr4_41:.1} dB");
    assert!(lr4_41 < shipped41 - 10.0, "LR4 should leak far less 41 Hz: {lr4_41} vs {shipped41}");
    assert!(alias_db(Crush { aa8: true, ..base }) < alias_db(base) - 6.0);
    assert!(decay_rows[6].tail_floor_db < decay_rows[4].tail_floor_db - 20.0);
}

/// Timing of one second of mono through the shipped chain and the variants, on the host. Run with
/// `--release --ignored`.
#[test]
#[ignore]
fn time_options() {
    let input = tone(41.0, 0.5, SR as usize);
    let variants = [
        ("shipped", Crush::shipped()),
        ("LR4 HP split", Crush { split: Split::Highpass4, ..Crush::shipped() }),
        ("8th-order AA", Crush { aa8: true, ..Crush::shipped() }),
        (
            "LR4 + AA8 + gate",
            Crush {
                split: Split::Highpass4,
                aa8: true,
                gate_db: Some(-50.0),
                ..Crush::shipped()
            },
        ),
    ];
    for (name, cfg) in variants {
        let start = std::time::Instant::now();
        let mut total = 0.0f32;
        for _ in 0..20 {
            let out = run(cfg, &input);
            total += out[out.len() / 2];
        }
        let ms = start.elapsed().as_secs_f64() * 1000.0 / 20.0;
        println!("{name:<18} {ms:.2} ms per second of mono audio (checksum {total:.3})");
    }
}
