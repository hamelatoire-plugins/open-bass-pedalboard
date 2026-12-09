//! Test-only research for ADR 0054 (chain order and the starting board). Nothing here is
//! built into the plugin: it runs the real `Board` with a few orders and prints what each one
//! does to a bass note. Run with
//! `cargo test --lib chain_order_research -- --nocapture --test-threads=1`.

use std::f32::consts::TAU;

use crate::chain::{Layout, Pedal, SLOTS};
use crate::pedals::{Board, Settings};

const SR: f32 = 48_000.0;

/// A board with `order` in its first slots, the rest empty (the tuner in a slot is an empty slot).
fn board(order: &[Pedal], s: &Settings) -> Board {
    let mut slots = [Pedal::Tuner; SLOTS];
    for (i, p) in order.iter().enumerate() {
        slots[i] = *p;
    }
    let mut b = Board::new(SR);
    b.set_block(s);
    b.set_order(&Layout::from(slots));
    b
}

/// Runs `x` through the board, mono. Returns the output and the readout after each sample.
fn run(order: &[Pedal], s: &Settings, x: &[f32]) -> (Vec<f32>, Vec<crate::pedals::Readout>) {
    let mut b = board(order, s);
    let mut out = Vec::with_capacity(x.len());
    let mut reads = Vec::with_capacity(x.len());
    for &v in x {
        let mut f = [v];
        b.process(&mut f);
        out.push(f[0]);
        reads.push(b.readout());
    }
    (out, reads)
}

fn sine(hz: f32, amp: f32, seconds: f32) -> Vec<f32> {
    (0..(seconds * SR) as usize).map(|i| amp * (TAU * hz * i as f32 / SR).sin()).collect()
}

/// Two levels of the same note: 1 s soft, 1 s loud, 1 s soft again, 24 dB apart.
fn two_levels(hz: f32) -> Vec<f32> {
    let mut x = sine(hz, 0.02, 1.0);
    x.extend(sine(hz, 0.3, 1.0));
    x.extend(sine(hz, 0.02, 1.0));
    x
}

/// A plucked bass note: the fundamental with a second and third harmonic, decaying with  s.
fn pluck(hz: f32, amp: f32, seconds: f32, tau: f32) -> Vec<f32> {
    (0..(seconds * SR) as usize)
        .map(|i| {
            let t = i as f32 / SR;
            let p = TAU * hz * t;
            amp * (-t / tau).exp() * ((p).sin() + 0.5 * (2.0 * p).sin() + 0.3 * (3.0 * p).sin())
        })
        .collect()
}

fn rms_db(x: &[f32]) -> f32 {
    let r = (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt();
    20.0 * r.max(1e-9).log10()
}

fn peak_db(x: &[f32]) -> f32 {
    20.0 * x.iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1e-9).log10()
}

/// Rising zero crossings give the frequency of a clean-ish window.
fn zc_hz(x: &[f32]) -> Option<f32> {
    let mut ups = Vec::new();
    for i in 1..x.len() {
        let (a, b) = (x[i - 1] as f64, x[i] as f64);
        if a < 0.0 && b >= 0.0 {
            ups.push(i as f64 - 1.0 + (-a) / (b - a));
        }
    }
    if ups.len() < 3 {
        return None;
    }
    let span = ups[ups.len() - 1] - ups[0];
    Some(((ups.len() - 1) as f64 * SR as f64 / span) as f32)
}

fn cents(a: f32, b: f32) -> f32 {
    1200.0 * (a / b).log2()
}

/// Tracking of the octaver's output: median cents off `target` over 200 ms windows from 1 s to 3 s,
/// and the share of windows within 25 cents.
fn oct_tracking(out: &[f32], target: f32) -> (f32, f32) {
    let mut errs = Vec::new();
    for w in out[SR as usize..(3.0 * SR) as usize].chunks(9_600) {
        if let Some(hz) = zc_hz(w) {
            errs.push(cents(hz, target).abs());
        } else {
            errs.push(1200.0);
        }
    }
    errs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = errs[errs.len() / 2];
    let ok = errs.iter().filter(|e| **e <= 25.0).count() as f32 / errs.len() as f32;
    (median, ok)
}

/// Octaver tracking after or before a fuzz and compressor. Sub-octave only (dry 0).
#[test]
fn research_octaver_tracking_by_position() {
    let mut s = Settings::default();
    s.oct.on = true;
    s.oct.sub = 1.0;
    s.oct.dry = 0.0;
    s.oct.up = 0.0;
    s.oct.sub2 = 0.0;
    s.fuzz.on = true;
    s.fuzz.fuzz = 0.9;
    s.comp.on = true;
    let orders: [(&str, Vec<Pedal>); 5] = [
        ("Oct alone", vec![Pedal::Oct]),
        ("Comp, Oct", vec![Pedal::Comp, Pedal::Oct]),
        ("Oct, Comp", vec![Pedal::Oct, Pedal::Comp]),
        ("Fuzz, Oct", vec![Pedal::Fuzz, Pedal::Oct]),
        ("Oct, Fuzz", vec![Pedal::Oct, Pedal::Fuzz]),
    ];
    println!("\noctaver tracking, sub-octave only, 0.2 s windows, 1 s to 3 s");
    println!("{:<12} {:>6} {:>10} {:>10}", "order", "note", "median c", "within 25c");
    for hz in [41.2f32, 55.0, 82.4] {
        for (name, order) in &orders {
            let x = pluck(hz, 0.2, 3.0, 2.5);
            let (out, _) = run(order, &s, &x);
            let (med, ok) = oct_tracking(&out, hz / 2.0);
            println!("{:<12} {:>6.1} {:>10.1} {:>9.0}%", name, hz, med, ok * 100.0);
            assert!(out.iter().all(|v| v.is_finite()));
        }
    }
}

/// Synth tracking (its readout's detected note) before and after a fuzz, with the synth sound only.
#[test]
fn research_synth_tracking_by_position() {
    let mut s = Settings::default();
    s.synth.on = true;
    s.synth.dry = 0.0;
    s.synth.synth = 1.0;
    s.fuzz.on = true;
    s.fuzz.fuzz = 0.6;
    let orders: [(&str, Vec<Pedal>); 3] = [
        ("Synth alone", vec![Pedal::Synth]),
        ("Fuzz, Synth", vec![Pedal::Fuzz, Pedal::Synth]),
        ("Synth, Fuzz", vec![Pedal::Synth, Pedal::Fuzz]),
    ];
    println!("\nsynth detected note on a 55 Hz sine, from the readout after 1 s");
    for (name, order) in &orders {
        let x = sine(55.0, 0.15, 3.0);
        let (_, reads) = run(order, &s, &x);
        let tail: Vec<f32> = reads[SR as usize..].iter().map(|r| r.synth_hz).filter(|h| *h > 0.0).collect();
        let med = if tail.is_empty() {
            0.0
        } else {
            let mut t = tail.clone();
            t.sort_by(|a, b| a.partial_cmp(b).unwrap());
            t[t.len() / 2]
        };
        println!("{:<12} median detected {:>7.2} Hz ({:+.0} cents from 55 Hz), {} readings", name, med, cents(med.max(1e-3), 55.0), tail.len());
    }
}

/// Compressor before or after drive, judged on the output level span of the two-level input
/// (the input span is 23.5 dB) and the output's peak in the loud part.
#[test]
fn research_compressor_and_drive_order() {
    let mut s = Settings::default();
    s.comp.on = true;
    s.drive.on = true;
    s.drive.drive = 0.7;
    let x = two_levels(55.0);
    let orders: [(&str, Vec<Pedal>); 4] = [
        ("Comp alone", vec![Pedal::Comp]),
        ("Drive alone", vec![Pedal::Drive]),
        ("Comp, Drive", vec![Pedal::Comp, Pedal::Drive]),
        ("Drive, Comp", vec![Pedal::Drive, Pedal::Comp]),
    ];
    println!("\ncompressor and drive, 55 Hz, soft (-34 dBFS) then loud (-10 dBFS) then soft");
    println!("{:<12} {:>12} {:>12} {:>10} {:>12}", "order", "span dB", "loud dBFS", "soft dBFS", "peak loud");
    for (name, order) in &orders {
        let (out, _) = run(order, &s, &x);
        let soft = rms_db(&out[(0.5 * SR) as usize..SR as usize]);
        let loud = rms_db(&out[(1.5 * SR) as usize..(2.0 * SR) as usize]);
        let peak = peak_db(&out[(1.0 * SR) as usize..(2.0 * SR) as usize]);
        println!("{:<12} {:>12.1} {:>12.1} {:>10.1} {:>12.1}", name, loud - soft, loud, soft, peak);
    }
}

/// Envelope filter cutoff span, in octaves, between the soft and loud parts of the two-level note,
/// with the compressor before or after it, and with drive before or after it.
#[test]
fn research_envelope_filter_order() {
    let mut s = Settings::default();
    s.filter.on = true;
    s.comp.on = true;
    s.drive.on = true;
    s.drive.drive = 0.7;
    let x = two_levels(55.0);
    let orders: [(&str, Vec<Pedal>); 6] = [
        ("Filter alone", vec![Pedal::Filter]),
        ("Comp, Filter", vec![Pedal::Comp, Pedal::Filter]),
        ("Filter, Comp", vec![Pedal::Filter, Pedal::Comp]),
        ("Drive, Filter", vec![Pedal::Drive, Pedal::Filter]),
        ("Filter, Drive", vec![Pedal::Filter, Pedal::Drive]),
        ("Comp, Drive, Filter", vec![Pedal::Comp, Pedal::Drive, Pedal::Filter]),
    ];
    println!("\nenvelope filter cutoff, 55 Hz two-level note (span = log2 of loud peak over soft peak)");
    println!("{:<22} {:>10} {:>12} {:>12}", "order", "span oct", "soft Hz", "loud Hz");
    for (name, order) in &orders {
        let (_, reads) = run(order, &s, &x);
        let peak = |a: usize, b: usize| reads[a..b].iter().map(|r| r.filter_cutoff_hz).fold(0.0f32, f32::max);
        let soft = peak((0.5 * SR) as usize, SR as usize);
        let loud = peak((1.5 * SR) as usize, (2.0 * SR) as usize);
        let span = (loud.max(1e-3) / soft.max(1e-3)).log2();
        println!("{:<22} {:>10.2} {:>12.0} {:>12.0}", name, span, soft, loud);
    }
}

/// Bass note sent through a compressor first, then the octaver: the octaver's tracking.
#[test]
fn research_summary_is_finite() {
    let s = Settings::default();
    let (out, _) = run(&[Pedal::Comp, Pedal::Oct, Pedal::Drive, Pedal::Filter, Pedal::Chorus, Pedal::Delay, Pedal::Eq], &s, &sine(55.0, 0.2, 0.5));
    assert!(out.iter().all(|v| v.is_finite()));
}
