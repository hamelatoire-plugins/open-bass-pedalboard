//! A/B comparison research (ADR 0066). Test-only: nothing in the plugin uses this module.
//!
//! It answers three questions on synthetic bass signals at 48 kHz:
//! 1. How far apart are two board states in loudness, and does one static match hold for a
//!    sustained note and for a plucked, decaying one (the auto gain measure, ADR 0022/0050)?
//! 2. Which switch fade keeps the level flat: a linear crossfade, or an equal-power one, for
//!    correlated and for uncorrelated material?
//! 3. What does holding a second board state cost in memory (the `Settings` snapshot)?

use crate::dsp::db_to_gain;
use crate::pedals::Settings;
use std::f32::consts::PI;

const SR: f32 = 48_000.0;

/// A 55 Hz note with its octave, the sustained case from ADR 0050.
fn sustained(secs: f32) -> Vec<f32> {
    (0..(secs * SR) as usize)
        .map(|n| {
            let t = n as f32 / SR;
            0.5 * (2.0 * PI * 55.0 * t).sin() + 0.25 * (2.0 * PI * 110.0 * t).sin()
        })
        .collect()
}

/// A plucked 55 Hz note every 0.6 s, each decaying with a 0.5 s time constant (ADR 0050).
fn plucks(secs: f32) -> Vec<f32> {
    (0..(secs * SR) as usize)
        .map(|n| {
            let t = n as f32 / SR;
            let since = t % 0.6;
            0.6 * (-since / 0.5).exp() * (2.0 * PI * 55.0 * t).sin()
        })
        .collect()
}

/// A stand-in for a drive: a tanh clipper with the drive `g`, unity small-signal gain.
fn drive(x: &[f32], g: f32) -> Vec<f32> {
    x.iter().map(|s| (g * s).tanh() / g).collect()
}

fn mean_square(x: &[f32]) -> f32 {
    x.iter().map(|s| s * s).sum::<f32>() / x.len().max(1) as f32
}

fn db(ms: f32) -> f32 {
    10.0 * ms.max(1e-12).log10()
}

/// Mean-square level in dB over consecutive windows of `win` seconds.
fn window_db(x: &[f32], win: f32) -> Vec<f32> {
    let n = (win * SR) as usize;
    x.chunks(n).map(|c| db(mean_square(c))).collect()
}

/// The static match: the loudness difference (A minus B, dB) over the whole signal.
fn static_offset_db(a: &[f32], b: &[f32]) -> f32 {
    db(mean_square(a)) - db(mean_square(b))
}

/// Worst 200 ms window error (dB) after a static match, over windows where A is audible.
/// A window error is B's level plus the match minus A's level.
fn worst_error_after_match(a: &[f32], b: &[f32], offset_db: f32) -> f32 {
    let wa = window_db(a, 0.2);
    let wb = window_db(b, 0.2);
    wa.iter()
        .zip(wb.iter())
        .filter(|(la, _)| **la > -40.0)
        .map(|(la, lb)| (lb + offset_db - la).abs())
        .fold(0.0, f32::max)
}

/// A switch between two states: `a` fades out while `b` fades in over `fade_ms`, starting a
/// third of the way in. `equal_power` uses cos/sin gains, else linear.
fn crossfade(a: &[f32], b: &[f32], fade_ms: f32, equal_power: bool) -> Vec<f32> {
    let start = a.len() / 3;
    let len = (fade_ms * 0.001 * SR) as usize;
    a.iter()
        .zip(b.iter())
        .enumerate()
        .map(|(n, (x, y))| {
            let t = if n < start {
                0.0
            } else if n >= start + len {
                1.0
            } else {
                (n - start) as f32 / len as f32
            };
            let (ga, gb) = if equal_power {
                ((t * PI / 2.0).cos(), (t * PI / 2.0).sin())
            } else {
                (1.0 - t, t)
            };
            ga * x + gb * y
        })
        .collect()
}

/// The deepest dip (dB, negative) of a switch: each `win_ms` window of the mixed output against
/// `reference_db(start)`, over the fade and 20 ms after it.
fn worst_dip_db(mixed: &[f32], fade_ms: f32, win_ms: f32, reference_db: impl Fn(usize) -> f32) -> f32 {
    let start = mixed.len() / 3;
    let end = (start + (fade_ms * 0.001 * SR) as usize + (0.02 * SR) as usize).min(mixed.len());
    let win = (win_ms * 0.001 * SR) as usize;
    let mut worst = 0.0f32;
    let mut n = start;
    while n + win <= end {
        let d = db(mean_square(&mixed[n..n + win])) - reference_db(n);
        worst = worst.min(d);
        n += win / 2;
    }
    worst
}

/// A uniform white-noise source (LCG), as the uncorrelated material for the fade test.
fn noise(secs: f32, seed: u32) -> Vec<f32> {
    let mut s = seed;
    (0..(secs * SR) as usize)
        .map(|_| {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            0.3 * ((s >> 8) as f32 / (1u32 << 23) as f32 - 1.0)
        })
        .collect()
}

#[test]
fn ab_research_table() {
    let secs = 2.0;
    let sus = sustained(secs);
    let pl = plucks(secs);

    eprintln!("\n== 1. matched loudness: state A clean, state B driven (tanh, drive g) ==");
    eprintln!("{:<6}{:>12}{:>14}{:>16}{:>22}", "g", "static dB", "sus err dB", "pluck err dB", "pluck err own-match");
    for g in [2.0f32, 4.0, 8.0] {
        let b_sus = drive(&sus, g);
        let b_pl = drive(&pl, g);
        let off_sus = static_offset_db(&sus, &b_sus);
        let off_pl = static_offset_db(&pl, &b_pl);
        let err_sus = worst_error_after_match(&sus, &b_sus, off_sus);
        let err_pl = worst_error_after_match(&pl, &b_pl, off_sus);
        let err_pl_own = worst_error_after_match(&pl, &b_pl, off_pl);
        eprintln!("{:<6}{:>12.2}{:>14.2}{:>16.2}{:>22.2}", g, off_sus, err_sus, err_pl, err_pl_own);
    }
    eprintln!("(static dB = A minus B over 2 s, matched on the sustained note; err = worst 200 ms window after the match, windows with A above -40 dB)");

    eprintln!("\n== 2. switch fade: level dip (dB) through an A to B switch ==");
    let tone_a = sustained(1.0);
    let tone_b = sustained(1.0);
    let noise_a = noise(1.0, 1);
    let noise_b = noise(1.0, 2);
    for (label, a, b, win_ms) in [
        ("correlated tone", &tone_a, &tone_b, 110.0f32),
        ("uncorrelated noise", &noise_a, &noise_b, 20.0f32),
    ] {
        let win = (win_ms * 0.001 * SR) as usize;
        let before = db(mean_square(&a[..(0.25 * SR) as usize]));
        for fade_ms in [10.0f32, 30.0, 100.0] {
            let lin = crossfade(a, b, fade_ms, false);
            let eqp = crossfade(a, b, fade_ms, true);
            // Tone: the reference is the same window of the signal, since both states hold the
            // same partials and an ideal switch is inaudible. Noise: the level before the switch.
            let tone_ref = |n: usize| db(mean_square(&a[n..(n + win).min(a.len())]));
            let noise_ref = |_: usize| before;
            let (l, e) = if label.starts_with("correlated") {
                (worst_dip_db(&lin, fade_ms, win_ms, tone_ref), worst_dip_db(&eqp, fade_ms, win_ms, tone_ref))
            } else {
                (worst_dip_db(&lin, fade_ms, win_ms, noise_ref), worst_dip_db(&eqp, fade_ms, win_ms, noise_ref))
            };
            eprintln!("{:<20} fade {:>5} ms  window {:>4} ms  linear {:>6.2} dB   equal-power {:>6.2} dB", label, fade_ms, win_ms, l, e);
        }
    }

    eprintln!("\n== 3. holding a second state ==");
    eprintln!("Settings snapshot: {} bytes (Copy)", std::mem::size_of::<Settings>());
    let s = Settings::default();
    let copy = s;
    assert_eq!(copy, s, "a snapshot copies exactly");

    // A matched gain is exact: +6 dB applied to a level lands within 0.01 dB of the target.
    let g = db_to_gain(6.0);
    assert!((db(mean_square(&sus) * g * g) - db(mean_square(&sus)) - 6.0).abs() < 0.01);
}
