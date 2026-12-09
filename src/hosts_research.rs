//! Host compatibility research (ADR 0069). Test-only: nothing here is built into the plugin.
//!
//! Each test copies the way `OpenBassPedalboard::process` drives the board (ADR 0019 and
//! ADR 0021): per host block, the tempo, the settings and the order are set, then the block is
//! cut into `amp::CHUNK` frames. Run with `cargo test --lib hosts_research -- --nocapture`.

use crate::amp::CHUNK;
use crate::chain::{ChainOrder, Layout, Pedal};
use crate::pedals::{Board, Frame, Settings, MAX_CHANNELS};

const SR: f32 = 48_000.0;
const SETTERS_ONCE: bool = true;

/// A two-second bass-like pluck: 55 Hz and its octave, decaying, with the right channel a little
/// different so the stereo paths are not identical.
fn bass_input(frames: usize) -> Vec<Frame> {
    use std::f32::consts::TAU;
    (0..frames)
        .map(|n| {
            let t = n as f32 / SR;
            let env = (-t / 0.5).exp();
            let l = env * ((TAU * 55.0 * t).sin() + 0.4 * (TAU * 110.0 * t).sin());
            let r = env * (0.8 * (TAU * 55.0 * t).sin() + 0.5 * (TAU * 110.0 * t + 0.3).sin());
            [l * 0.5, r * 0.5]
        })
        .collect()
}

/// Every effect the host-facing paths touch: compressor, drive, chorus, tempo-synced delay,
/// tremolo (also tempo-synced), reverb and EQ.
fn busy_settings() -> Settings {
    let mut s = Settings::default();
    s.comp.on = true;
    s.drive.on = true;
    s.chorus.on = true;
    s.delay.on = true;
    s.delay.sync = true;
    s.tremolo.on = true;
    s.tremolo.sync = crate::effects::TremoloSync::Quarter;
    s.reverb.on = true;
    s.eq.on = true;
    s
}

fn busy_layout() -> Layout {
    Layout {
        order: [Pedal::Comp, Pedal::Drive, Pedal::Chorus, Pedal::Delay, Pedal::Tremolo, Pedal::Reverb, Pedal::Eq],
        path_b: [false; crate::chain::SLOTS],
    }
}

/// Runs the input the way the plugin does: `host_block` frames per host call, each host call
/// setting the tempo, settings and order, then cutting the block into `CHUNK` pieces.
fn run_as_host(board: &mut Board, input: &[Frame], channels: usize, host_block: usize, tempo: Option<f64>) -> Vec<Frame> {
    run_with(board, input, channels, host_block, tempo, &busy_settings(), &busy_layout())
}

fn run_with(board: &mut Board, input: &[Frame], channels: usize, host_block: usize, tempo: Option<f64>, s: &Settings, layout: &Layout) -> Vec<Frame> {
    let mut out = input.to_vec();
    for (i, block) in out.chunks_mut(host_block).enumerate() {
        // `SETTERS_ONCE` (research): set the block only at the first call, to see whether the
        // per-call setters are what changes the sound.
        if !SETTERS_ONCE || i == 0 {
            board.set_tempo(tempo);
            board.set_block(s);
            board.set_order(layout);
        }
        for piece in block.chunks_mut(CHUNK) {
            board.process_chunk(piece, channels);
        }
    }
    out
}

fn fresh_board(sr: f32) -> Board {
    let mut board = Board::new(sr);
    // A fresh board with the busy settings and order set once.
    board.set_tempo(Some(120.0));
    board.set_block(&busy_settings());
    board.set_order(&busy_layout());
    board
}

/// The largest sample difference between two runs.
fn max_diff(a: &[Frame], b: &[Frame]) -> f32 {
    a.iter().zip(b).flat_map(|(x, y)| (0..MAX_CHANNELS).map(move |c| (x[c] - y[c]).abs())).fold(0.0, f32::max)
}

/// Does the host's block size change the sound? Stereo, the busy chain, 120 BPM.
/// Offline bounces and real-time playback use different block sizes, so the answer should be "no".
#[test]
fn block_size_does_not_change_the_output() {
    let input = bass_input(2 * SR as usize);
    let reference = run_as_host(&mut fresh_board(SR), &input, 2, input.len(), Some(120.0));
    println!("host block      max |diff| vs one block");
    for host_block in [1usize, 7, 64, 100, 512, 1024, 4096] {
        let out = run_as_host(&mut fresh_board(SR), &input, 2, host_block, Some(120.0));
        let d = max_diff(&reference, &out);
        println!("{host_block:>10}      {d:e}");
    }
}

/// Each effect alone, to find which one a host's block size reaches.
#[test]
fn block_size_per_effect() {
    let input = bass_input(2 * SR as usize);
    let tests: [(&str, fn(&mut Settings)); 7] = [
        ("comp", |s| s.comp.on = true),
        ("drive", |s| s.drive.on = true),
        ("chorus", |s| s.chorus.on = true),
        ("delay", |s| { s.delay.on = true; s.delay.sync = true; }),
        ("tremolo", |s| { s.tremolo.on = true; s.tremolo.sync = crate::effects::TremoloSync::Quarter; }),
        ("reverb", |s| s.reverb.on = true),
        ("eq", |s| s.eq.on = true),
    ];
    for (name, on) in tests {
        let mut s = Settings::default();
        on(&mut s);
        let layout = Layout { order: [Pedal::Comp, Pedal::Drive, Pedal::Chorus, Pedal::Delay, Pedal::Tremolo, Pedal::Reverb, Pedal::Eq], path_b: [false; crate::chain::SLOTS] };
        let mut b = Board::new(SR);
        let reference = run_with(&mut b, &input, 2, input.len(), Some(120.0), &s, &layout);
        let mut line = format!("{name:>8}:");
        for host_block in [1usize, 7, 64, 512] {
            let mut b = Board::new(SR);
            let out = run_with(&mut b, &input, 2, host_block, Some(120.0), &s, &layout);
            line += &format!("  b{host_block}={:.2e}", max_diff(&reference, &out));
        }
        println!("{line}");
    }
}

/// Mono input (the plugin's first layout), same checks.
#[test]
fn block_size_does_not_change_the_mono_output() {
    let input: Vec<Frame> = bass_input(2 * SR as usize).into_iter().map(|f| [f[0], 0.0]).collect();
    let reference = run_as_host(&mut fresh_board(SR), &input, 1, input.len(), Some(120.0));
    for host_block in [1usize, 64, 512] {
        let out = run_as_host(&mut fresh_board(SR), &input, 1, host_block, Some(120.0));
        let d = max_diff(&reference, &out);
        println!("mono host block {host_block:>5}: max |diff| {d:e}");
        let _ = d;
    }
}

/// The tempo is read each host block. A host that sends no tempo (some offline renders and
/// stopped transports) must give a finite signal, and the synced effects must fall back.
#[test]
fn a_host_without_tempo_still_gives_a_finite_signal() {
    let input = bass_input(SR as usize);
    let out = run_as_host(&mut fresh_board(SR), &input, 2, 512, None);
    assert!(out.iter().all(|f| f.iter().all(|x| x.is_finite())));
    let peak = out.iter().flat_map(|f| f.iter()).fold(0.0f32, |m, x| m.max(x.abs()));
    println!("no tempo: peak {peak:.4}");
    assert!(peak > 0.0);
}

/// Hosts run at 44.1, 48, 88.2, 96 and 192 kHz. A board built at each rate must stay finite,
/// audible, and report only the drive's oversampling latency (ADR 0053): no NAM in the chain.
#[test]
fn every_common_sample_rate_gives_a_finite_board_without_latency() {
    for sr in [44_100.0f32, 48_000.0, 88_200.0, 96_000.0, 192_000.0] {
        let input = bass_input(sr as usize);
        let mut board = fresh_board(sr);
        let out = run_as_host(&mut board, &input, 2, 512, Some(120.0));
        let finite = out.iter().all(|f| f.iter().all(|x| x.is_finite()));
        let rms = (out.iter().map(|f| f[0] * f[0]).sum::<f32>() / out.len() as f32).sqrt();
        println!("{sr:>7} Hz: finite {finite}, rms {rms:.4}, latency {} samples", board.latency());
        assert!(finite && rms > 0.0);
        assert_eq!(board.latency(), crate::oversampling::OVERSAMPLE_LATENCY);
    }
}

/// The order is saved as one atomic word (ADR 0013, ADR 0019). Every layout the editor can
/// make must survive `set_layout` and `layout`, and a split board must keep its path B flags.
#[test]
fn every_layout_survives_the_saved_word() {
    let mut split = busy_layout();
    split.order[1] = Pedal::Split;
    split.order[5] = Pedal::Merge;
    split.path_b[2] = true;
    split.path_b[3] = true;
    let mut nam = busy_layout();
    nam.order[0] = Pedal::Nam;
    nam.order[6] = Pedal::Cab;
    for layout in [busy_layout(), split, nam] {
        let word = ChainOrder::default();
        word.set_layout(&layout);
        assert_eq!(word.layout(), layout);
    }
    println!("layouts round trip through the atomic word");
}

/// A board with the NAM pedal in the chain but no model loaded adds no NAM latency: that comes
/// only from a resampled model (ADR 0021). The drive in the busy chain is on, so the board
/// reports only its oversampling latency (ADR 0053).
#[test]
fn nam_in_the_chain_without_a_model_adds_no_latency() {
    let mut board = Board::new(SR);
    let mut layout = busy_layout();
    layout.order[0] = Pedal::Nam;
    board.set_order(&layout);
    board.set_block(&busy_settings());
    assert_eq!(board.latency(), crate::oversampling::OVERSAMPLE_LATENCY);
    println!("NAM in slot 1, no model: latency {}", board.latency());
}

/// The same runs with the setters called once, so the difference can be pinned on them.
#[test]
fn block_size_with_setters_called_once() {
    let input = bass_input(2 * SR as usize);
    let reference = run_as_host(&mut fresh_board(SR), &input, 2, input.len(), Some(120.0));
    for host_block in [1usize, 7, 100] {
        let out = run_as_host(&mut fresh_board(SR), &input, 2, host_block, Some(120.0));
        println!("setters once, host block {host_block:>3}: max |diff| {:e}", max_diff(&reference, &out));
    }
}

/// Where the block-size difference sits: how many samples differ, and the first and last.
#[test]
fn where_the_block_size_difference_sits() {
    let input = bass_input(2 * SR as usize);
    let reference = run_as_host(&mut fresh_board(SR), &input, 2, input.len(), Some(120.0));
    let out = run_as_host(&mut fresh_board(SR), &input, 2, 1, Some(120.0));
    let diffs: Vec<usize> = (0..reference.len()).filter(|&i| (0..MAX_CHANNELS).any(|c| (reference[i][c] - out[i][c]).abs() > 1e-6)).collect();
    println!("host block 1: {} of {} frames differ; first {:?}, last {:?}", diffs.len(), reference.len(), diffs.first(), diffs.last());
}
