//! Host compatibility checks (ADR 0069). Test-only: nothing here is built into the plugin.
//!
//! Each run copies the way `OpenBassPedalboard::process` drives the board (ADR 0019 and
//! ADR 0021): per host block, the tempo, the settings and the order are set, then the block
//! is cut into `amp::CHUNK` frames. The block-size dependence ADR 0069 measured is fixed on
//! main (v0.6.2); these tests keep it fixed.

use crate::amp::CHUNK;
use crate::chain::{ChainOrder, Layout, Pedal, SLOTS};
use crate::effects::TremoloSync;
use crate::pedals::{Board, Frame, Settings, MAX_CHANNELS};

const SR: f32 = 48_000.0;

/// Largest sample difference a host block size may cause. The board is chunk-invariant, so
/// this is zero in practice; the tolerance only absorbs a reordering of float sums.
const TOLERANCE: f32 = 1e-6;

/// A two-second bass-like pluck: 55 Hz and its octave, decaying, with the right channel a
/// little different so the stereo paths are not identical.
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
    s.tremolo.sync = TremoloSync::Quarter;
    s.reverb.on = true;
    s.eq.on = true;
    s
}

fn busy_layout() -> Layout {
    Layout {
        order: [Pedal::Comp, Pedal::Drive, Pedal::Chorus, Pedal::Delay, Pedal::Tremolo, Pedal::Reverb, Pedal::Eq],
        path_b: [false; SLOTS],
    }
}

/// Runs `input` the way the plugin does: `host_block` frames per host call, each call setting
/// the tempo, settings and order, then cutting the block into `CHUNK` pieces.
fn run_as_host(input: &[Frame], channels: usize, host_block: usize, tempo: Option<f64>, s: &Settings, layout: &Layout) -> Vec<Frame> {
    let mut board = Board::new(SR);
    let mut out = input.to_vec();
    for block in out.chunks_mut(host_block) {
        board.set_tempo(tempo);
        board.set_block(s);
        board.set_order(layout);
        for piece in block.chunks_mut(CHUNK) {
            board.process_chunk(piece, channels);
        }
    }
    out
}

/// The largest sample difference between two runs, over every channel.
fn max_diff(a: &[Frame], b: &[Frame]) -> f32 {
    a.iter().zip(b).flat_map(|(x, y)| (0..MAX_CHANNELS).map(move |c| (x[c] - y[c]).abs())).fold(0.0, f32::max)
}

/// The output must not depend on the host's block size. Offline bounces and real-time
/// playback use different block sizes (ADR 0069).
#[test]
fn block_size_does_not_change_the_output() {
    let input = bass_input(2 * SR as usize);
    let s = busy_settings();
    let layout = busy_layout();
    let reference = run_as_host(&input, 2, input.len(), Some(120.0), &s, &layout);
    for host_block in [1usize, 7, 64, 100, 480, 441, 512, 1024, 4096] {
        let out = run_as_host(&input, 2, host_block, Some(120.0), &s, &layout);
        let d = max_diff(&reference, &out);
        assert!(d < TOLERANCE, "host block {host_block}: max |diff| {d:e}");
    }
}

/// Each effect alone, so a block-size dependence can be pinned on the one that causes it.
#[test]
fn block_size_does_not_change_any_single_effect() {
    let input = bass_input(SR as usize);
    let tests: [(&str, fn(&mut Settings)); 7] = [
        ("comp", |s| s.comp.on = true),
        ("drive", |s| s.drive.on = true),
        ("chorus", |s| s.chorus.on = true),
        ("delay", |s| {
            s.delay.on = true;
            s.delay.sync = true;
        }),
        ("tremolo", |s| {
            s.tremolo.on = true;
            s.tremolo.sync = TremoloSync::Quarter;
        }),
        ("reverb", |s| s.reverb.on = true),
        ("eq", |s| s.eq.on = true),
    ];
    let layout = busy_layout();
    for (name, on) in tests {
        let mut s = Settings::default();
        on(&mut s);
        let reference = run_as_host(&input, 2, input.len(), Some(120.0), &s, &layout);
        for host_block in [1usize, 7, 512] {
            let out = run_as_host(&input, 2, host_block, Some(120.0), &s, &layout);
            let d = max_diff(&reference, &out);
            assert!(d < TOLERANCE, "{name}, host block {host_block}: max |diff| {d:e}");
        }
    }
}

/// Mono input (the plugin's first layout) gives the same answer at any block size.
#[test]
fn block_size_does_not_change_the_mono_output() {
    let input: Vec<Frame> = bass_input(SR as usize).into_iter().map(|f| [f[0], 0.0]).collect();
    let s = busy_settings();
    let layout = busy_layout();
    let reference = run_as_host(&input, 1, input.len(), Some(120.0), &s, &layout);
    for host_block in [1usize, 64, 512] {
        let out = run_as_host(&input, 1, host_block, Some(120.0), &s, &layout);
        let d = max_diff(&reference, &out);
        assert!(d < TOLERANCE, "mono host block {host_block}: max |diff| {d:e}");
    }
}

/// The tempo is read each host block. A host that sends no tempo (some offline renders and
/// stopped transports) must give a finite, audible signal, and the synced effects must fall back.
#[test]
fn a_host_without_tempo_still_gives_a_finite_signal() {
    let input = bass_input(SR as usize);
    let out = run_as_host(&input, 2, 512, None, &busy_settings(), &busy_layout());
    assert!(out.iter().all(|f| f.iter().all(|x| x.is_finite())));
    let peak = out.iter().flat_map(|f| f.iter()).fold(0.0f32, |m, x| m.max(x.abs()));
    assert!(peak > 0.0);
}

/// Hosts run at 44.1, 48, 88.2, 96 and 192 kHz. A board at each rate must stay finite, audible
/// and free of latency (no NAM in the chain).
#[test]
fn every_common_sample_rate_gives_a_finite_board_without_latency() {
    for sr in [44_100.0f32, 48_000.0, 88_200.0, 96_000.0, 192_000.0] {
        let input = bass_input(sr as usize);
        let mut board = Board::new(sr);
        board.set_tempo(Some(120.0));
        board.set_block(&busy_settings());
        board.set_order(&busy_layout());
        let mut out = input.clone();
        for block in out.chunks_mut(512) {
            for piece in block.chunks_mut(CHUNK) {
                board.process_chunk(piece, 2);
            }
        }
        let finite = out.iter().all(|f| f.iter().all(|x| x.is_finite()));
        let rms = (out.iter().map(|f| f[0] * f[0]).sum::<f32>() / out.len() as f32).sqrt();
        assert!(finite && rms > 0.0, "{sr} Hz: finite {finite}, rms {rms}");
        assert_eq!(board.latency(), crate::oversampling::OVERSAMPLE_LATENCY, "{sr} Hz");
    }
}

/// The order is saved as one atomic word (ADR 0013, ADR 0019). Every layout the editor can make
/// must survive `set_layout` and `layout`, and a split board must keep its path B flags.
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
}

/// A board with the NAM pedal in the chain but no model loaded reports no latency: NAM latency
/// comes only from a resampled model (ADR 0021).
#[test]
fn nam_in_the_chain_without_a_model_adds_no_latency() {
    let mut board = Board::new(SR);
    let mut layout = busy_layout();
    layout.order[0] = Pedal::Nam;
    board.set_order(&layout);
    board.set_block(&busy_settings());
    assert_eq!(board.latency(), crate::oversampling::OVERSAMPLE_LATENCY);
}
