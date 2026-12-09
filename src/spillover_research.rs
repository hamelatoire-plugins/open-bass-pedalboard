//! Test-only research for ADR 0062 (spillover, or trails): measures what a pedal's tail does
//! today when its footswitch goes off, when the order changes, and when it comes back on.
//! Nothing here runs in the plugin; the measurements print with `--nocapture`.

use crate::chain::{moved, Layout, Pedal, DEFAULT_ORDER};
use crate::pedals::{Board, Settings};
use std::f32::consts::TAU;

const SR: f32 = 48_000.0;
/// The input plays a 110 Hz tone for half a second, then goes silent.
const BURST: usize = 24_000;
/// The footswitch goes off here, the moment the input stops, so the tail is at its loudest.
const OFF_AT: usize = BURST;
/// The pedal comes back on here, two seconds after it went off.
const ON_AT: usize = OFF_AT + 96_000;
const TOTAL: usize = ON_AT + 48_000;

/// Milliseconds after the switch, as sample ranges, for the windows the ADR reports.
const WINDOWS_MS: [(f32, f32); 4] = [(0.0, 10.0), (10.0, 100.0), (100.0, 500.0), (500.0, 2000.0)];

fn source(i: usize) -> f32 {
    if i < BURST {
        let t = i as f32 / SR;
        0.4 * (TAU * 110.0 * t).sin()
    } else {
        0.0
    }
}

fn window(start: usize, from_ms: f32, to_ms: f32) -> std::ops::Range<usize> {
    let a = start + (from_ms * 0.001 * SR) as usize;
    let b = start + (to_ms * 0.001 * SR) as usize;
    a..b
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

fn db(ratio: f32) -> f32 {
    20.0 * ratio.max(1e-9).log10()
}

/// The chain with only `pedal` in slot 0; the other slots are empty (the Tuner, ADR 0026).
fn only(pedal: &str) -> Layout {
    let p = match pedal {
        "delay" => Pedal::Delay,
        "reverb" => Pedal::Reverb,
        "chorus" => Pedal::Chorus,
        "freeze" => Pedal::Freeze,
        _ => unreachable!(),
    };
    let mut order = [Pedal::Tuner; 7];
    order[0] = p;
    Layout::from(order)
}

/// Runs the board with `first` settings, switching to `second` at `at`, for `total` samples.
fn trace(pedal: &str, first: &Settings, second: &Settings, at: usize, total: usize) -> Vec<f32> {
    let mut board = Board::new(SR);
    board.set_order(&only(pedal));
    board.set_block(first);
    let mut out = Vec::with_capacity(total);
    for i in 0..total {
        if i == at {
            board.set_block(second);
        }
        let mut x = [source(i)];
        board.process(&mut x);
        out.push(x[0]);
    }
    out
}

fn with_pedal(pedal: &str) -> Settings {
    let mut s = Settings::default();
    match pedal {
        "delay" => {
            s.delay.on = true;
            s.delay.time_ms = 300.0;
            s.delay.feedback = 0.6;
            s.delay.mix = 0.5;
        }
        "reverb" => {
            s.reverb.on = true;
            s.reverb.mix = 0.5;
            s.reverb.decay = 0.8;
        }
        "chorus" => {
            s.chorus.on = true;
        }
        "freeze" => {
            s.freeze.on = true;
            s.freeze.level = 1.0;
            s.freeze.dry = 0.0;
        }
        _ => unreachable!(),
    }
    s
}

fn off(s: &Settings, pedal: &str) -> Settings {
    let mut o = *s;
    match pedal {
        "delay" => o.delay.on = false,
        "reverb" => o.reverb.on = false,
        "chorus" => o.chorus.on = false,
        "freeze" => o.freeze.on = false,
        _ => unreachable!(),
    }
    o
}

/// Retained level after a switch-off, per window, against a board whose pedal stays on.
#[test]
fn switch_off_cuts_the_tail_today() {
    // Freeze is left out: its loop is captured when it switches on, so with the input silent
    // there's no sound to cut. Its switch-off case needs a capture-while-playing setup (not built).
    for pedal in ["delay", "reverb", "chorus"] {
        let on = with_pedal(pedal);
        let reference = trace(pedal, &on, &on, OFF_AT, TOTAL);
        let switched = trace(pedal, &on, &off(&on, pedal), OFF_AT, TOTAL);
        let mut line = format!("switch off {pedal:>7}: ");
        for (from, to) in WINDOWS_MS {
            let r = window(OFF_AT, from, to);
            let ref_rms = rms(&reference[r.clone()]);
            let sw_rms = rms(&switched[r]);
            line += &format!("[{from:>4}-{to:<4} ms] ref {ref_rms:.2e} vs {:+.1} dB  ", db(sw_rms / ref_rms.max(1e-12)));
        }
        eprintln!("{line}");
        assert!(switched.iter().all(|v| v.is_finite()));
    }
}

/// What a pedal does when it comes back on after a long gap: the old buffer can replay.
#[test]
fn coming_back_on_replays_the_old_tail() {
    for pedal in ["delay", "reverb"] {
        let on = with_pedal(pedal);
        let off_s = off(&on, pedal);
        let mut board = Board::new(SR);
        board.set_order(&only(pedal));
        board.set_block(&on);
        let mut out = Vec::with_capacity(TOTAL);
        for i in 0..TOTAL {
            if i == OFF_AT {
                board.set_block(&off_s);
            }
            if i == ON_AT {
                board.set_block(&on);
            }
            let mut x = [source(i)];
            board.process(&mut x);
            out.push(x[0]);
        }
        let reference = trace(pedal, &on, &on, OFF_AT, TOTAL);
        let r = ON_AT..ON_AT + 24_000;
        eprintln!(
            "back on {pedal:>7}: first 500 ms after re-enable: switched {:.2e} vs always-on {:.2e} (rms)",
            rms(&out[r.clone()]),
            rms(&reference[r])
        );
        assert!(out.iter().all(|v| v.is_finite()));
    }
}

/// An order change fades the whole output through silence (SWAP_FADE_MS), which cuts a tail.
#[test]
fn order_change_gap_is_measured() {
    let on = with_pedal("delay");
    let mut board = Board::new(SR);
    board.set_order(&only("delay"));
    board.set_block(&on);
    let layout: Layout = moved(&DEFAULT_ORDER.into(), 5, 0);
    let mut out = Vec::new();
    for i in 0..TOTAL {
        if i == OFF_AT {
            board.set_order(&layout);
        }
        let mut x = [source(i)];
        board.process(&mut x);
        out.push(x[0]);
    }
    let reference = trace("delay", &on, &on, OFF_AT, TOTAL);
    let r = window(OFF_AT, 0.0, 100.0);
    let silent = out[r.clone()].iter().filter(|v| v.abs() < 1e-6).count();
    let silent_ref = reference[r.clone()].iter().filter(|v| v.abs() < 1e-6).count();
    eprintln!(
        "order change (delay to front) in first 100 ms: {silent} samples under 1e-6 vs {silent_ref} with no change; rms {:.2e} vs {:.2e}",
        rms(&out[r.clone()]),
        rms(&reference[r])
    );
    assert!(out.iter().all(|v| v.is_finite()));
}
