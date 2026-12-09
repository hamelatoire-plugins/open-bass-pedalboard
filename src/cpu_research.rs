//! CPU research (ADR 0058): what each pedal and a full board cost on one core, measured in
//! release builds. Test-only, and never compiled into the plugin.
//!
//! Run the report with:
//! `cargo test --release --lib cpu_research -- --ignored --nocapture`

use crate::amp::CHUNK;
use crate::chain::{Layout, Order, Pedal, SLOTS};
use crate::pedals::{Board, Settings};
use std::time::Instant;

/// Seconds of audio each measurement runs (after a warm-up of the same length).
const SECONDS: f32 = 4.0;

/// Turns one pedal on, with its most expensive setting where the setting is known.
fn enable(s: &mut Settings, p: Pedal) {
    match p {
        Pedal::Comp => s.comp.on = true,
        Pedal::Oct => s.oct.on = true,
        Pedal::Drive => s.drive.on = true,
        Pedal::Filter => s.filter.on = true,
        Pedal::Chorus => s.chorus.on = true,
        Pedal::Delay => s.delay.on = true,
        Pedal::Eq => s.eq.on = true,
        Pedal::Tuner => {
            s.tuner.on = true;
            s.tuner.mute = false;
        }
        Pedal::Synth => s.synth.on = true,
        Pedal::Fuzz => s.fuzz.on = true,
        Pedal::Gate => s.gate.on = true,
        Pedal::Phaser => s.phaser.on = true,
        Pedal::Flanger => s.flanger.on = true,
        Pedal::Tremolo => s.tremolo.on = true,
        Pedal::Reverb => {
            s.reverb.on = true;
            s.reverb.decay = 1.0;
            s.reverb.mix = 1.0;
        }
        Pedal::Wah => s.wah.on = true,
        Pedal::Freeze => s.freeze.on = true,
        Pedal::Crush => s.bitcrusher.on = true,
        Pedal::Pitch => s.pitch.on = true,
        Pedal::Di => s.di.on = true,
        Pedal::Overdrive => s.overdrive.on = true,
        Pedal::Cab => s.cab.on = true,
        Pedal::Nam => s.nam.on = true,
        Pedal::Multiband => s.multiband.on = true,
        Pedal::Split | Pedal::Merge => {}
    }
}

/// A bass-like test signal: a 55 Hz fundamental with a 110 Hz harmonic and a little hiss.
fn signal(i: usize, sr: f32) -> [f32; 2] {
    let t = i as f32 / sr;
    let x = 0.3 * (std::f32::consts::TAU * 55.0 * t).sin()
        + 0.1 * (std::f32::consts::TAU * 110.0 * t).sin()
        + 0.01 * (((i as u32).wrapping_mul(2_654_435_761) >> 16) as f32 / 65_536.0 - 0.5);
    [x, x]
}

/// Percent of one core a board uses to run `seconds` of audio in host buffers of `buf` frames.
fn percent_of_a_core(layout: Layout, settings: &Settings, sr: f32, buf: usize) -> f64 {
    let mut board = Board::new(sr);
    board.set_block(settings);
    board.set_order(&layout);
    let mut frames = vec![[0.0f32; 2]; buf];
    let run = |board: &mut Board, frames: &mut [[f32; 2]], start: usize, total: usize| {
        let mut done = 0;
        while done < total {
            for (k, f) in frames.iter_mut().enumerate() {
                *f = signal(start + done + k, sr);
            }
            for chunk in frames.chunks_mut(CHUNK) {
                let n = chunk.len();
                board.process_chunk(chunk, 2);
                let _ = n;
            }
            done += buf;
        }
        done
    };
    let total = (SECONDS * sr) as usize;
    run(&mut board, &mut frames, 0, total); // warm-up
    let t0 = Instant::now();
    let done = run(&mut board, &mut frames, total, total);
    let secs = t0.elapsed().as_secs_f64();
    100.0 * secs / (done as f64 / sr as f64)
}

/// The per-pedal layout: the same pedal in all seven slots, so the cost divides by seven.
fn all_slots(p: Pedal) -> Layout {
    let order: Order = [p; SLOTS];
    order.into()
}

#[test]
#[ignore = "benchmark: run with --release --ignored --nocapture"]
fn cpu_board_report() {
    for &sr in &[48_000.0f32, 96_000.0] {
        for &buf in &[64usize, 256] {
            let baseline = percent_of_a_core(Layout::default(), &Settings::default(), sr, buf);
            println!("\n== {sr} Hz, {buf}-frame buffers (all pedals off baseline: {baseline:.2} %) ==");
            println!("{:<10} {:>14}", "pedal", "% core / slot");
            for &p in Pedal::ALL {
                if matches!(p, Pedal::Split | Pedal::Merge) {
                    continue;
                }
                let mut s = Settings::default();
                enable(&mut s, p);
                // Seven copies of one pedal; the slot cost is the increase over the baseline.
                let total = percent_of_a_core(all_slots(p), &s, sr, buf);
                let per_slot = ((total - baseline) / SLOTS as f64).max(0.0);
                println!("{:<10} {:>14.3}", format!("{p:?}"), per_slot);
            }
            let mut s = Settings::default();
            for p in [Pedal::Synth, Pedal::Freeze, Pedal::Reverb, Pedal::Chorus, Pedal::Oct, Pedal::Fuzz, Pedal::Cab] {
                enable(&mut s, p);
            }
            let full: Order = [Pedal::Synth, Pedal::Freeze, Pedal::Reverb, Pedal::Chorus, Pedal::Oct, Pedal::Fuzz, Pedal::Cab];
            let board = percent_of_a_core(full.into(), &s, sr, buf);
            println!("full seven-slot board (worst mix, no NAM): {board:.2} % of one core");
        }
    }
}
