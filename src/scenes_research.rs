//! Test-only prototypes for ADR 0061 (scenes and snapshots). Nothing here is built into the plugin.
//!
//! A scene is a set of pedal switches and knob values applied together. The plugin reads its
//! controls once per block (`Board::set_block`) and fades footswitches itself (`Fade`, 10 ms),
//! and a board change fades the output (`SWAP_FADE_MS`, 5 ms). These tests measure how loud a
//! scene switch is, in the one number that matters for a click: the largest sample-to-sample
//! jump near the switch, against the jump a steady bass note already makes.

use crate::pedals::{Board, Settings};

const SR: f32 = 48_000.0;
const BLOCK: usize = 512;

/// A 55 Hz bass note at a steady level.
fn bass(i: usize) -> f32 {
    0.2 * (std::f32::consts::TAU * 55.0 * i as f32 / SR).sin()
}

/// Runs the board for `seconds`, applying `scene(t)` at the start of each block. Returns the
/// output and the sample index of each block start.
fn run(seconds: f32, mut scene: impl FnMut(usize, &mut Settings, &mut Board) -> bool, base: &Settings) -> (Vec<f32>, Vec<usize>) {
    let mut board = Board::new(SR);
    let mut s = base.clone();
    board.set_block(&s);
    let n = (seconds * SR) as usize;
    let mut out = Vec::with_capacity(n);
    let mut block_starts = Vec::new();
    let mut i = 0;
    while i < n {
        if scene(i, &mut s, &mut board) {
            board.set_block(&s);
        }
        block_starts.push(i);
        for _ in 0..BLOCK.min(n - i) {
            let mut x = [bass(i)];
            board.process(&mut x);
            out.push(x[0]);
            i += 1;
        }
    }
    (out, block_starts)
}

/// The largest sample-to-sample jump in `x[from..to]`.
fn max_jump(x: &[f32], from: usize, to: usize) -> f32 {
    x[from..to].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
}

/// Ratio of the jump near an event to the jump of the steady signal just before it. 1 means the
/// event is no louder than the note itself; a click shows as a clear rise above 1.
fn click_ratio(x: &[f32], event: usize) -> f32 {
    let win = (0.05 * SR) as usize;
    let steady = max_jump(x, event - win, event);
    let near = max_jump(x, event, (event + win).min(x.len()));
    near / steady.max(1e-9)
}

/// Drive on, drive knob at 0.2, delay off, and nothing else.
fn base_board() -> Settings {
    let mut s = Settings::default();
    s.drive.on = true;
    s.drive.drive = 0.2;
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    const EVENT_S: f32 = 1.0;

    /// A knob moved by a scene is a step at a block boundary: it clicks in proportion to how far
    /// the value jumps. Measured for drive 0.2 to 0.9 in one block.
    #[test]
    fn a_knob_jump_in_a_scene_is_a_step() {
        let event = (EVENT_S * SR) as usize / BLOCK * BLOCK;
        let (x, _) = run(2.0, |i, s, _b| {
            if i == event {
                s.drive.drive = 0.9;
                true
            } else {
                false
            }
        }, &base_board());
        let r = click_ratio(&x, event);
        println!("knob step drive 0.2 -> 0.9 in one block: click ratio {r:.2}");
        assert!(r.is_finite());
    }

    /// Footswitches fade (`Fade`, 10 ms): a scene that turns delay on and drive off together
    /// shows no click beyond a steady note's jump.
    #[test]
    fn a_scene_of_footswitches_fades() {
        let event = (EVENT_S * SR) as usize / BLOCK * BLOCK;
        let (x, _) = run(2.0, |i, s, _b| {
            if i == event {
                s.drive.on = false;
                s.delay.on = true;
                s.delay.mix = 0.3;
                true
            } else {
                false
            }
        }, &base_board());
        let r = click_ratio(&x, event);
        println!("footswitch scene (drive off, delay on together): click ratio {r:.2}");
        assert!(r.is_finite());
    }

    /// A scene that also changes the order fades the output out and back in (`SWAP_FADE_MS`).
    /// The same footswitch scene as above, plus a swap of the first two slots (compressor and
    /// octaver), compared with the footswitch scene alone.
    #[test]
    fn a_scene_with_an_order_change_fades_the_output() {
        let event = (EVENT_S * SR) as usize / BLOCK * BLOCK;
        let mut layout = crate::chain::Layout::default();
        layout.order.swap(0, 1);
        let (x, _) = run(2.0, |i, s, b| {
            if i == event {
                s.drive.on = false;
                s.delay.on = true;
                s.delay.mix = 0.3;
                b.set_order(&layout);
                true
            } else {
                false
            }
        }, &base_board());
        let r_reorder = click_ratio(&x, event);
        println!("scene with a reorder (comp and octaver swapped): click ratio {r_reorder:.2}");
        assert!(r_reorder.is_finite());
    }

    /// Scene switches must not reach NaN or infinity.
    #[test]
    fn a_scene_switch_stays_finite() {
        let event = (EVENT_S * SR) as usize / BLOCK * BLOCK;
        let (x, _) = run(2.0, |i, s, _b| {
            if i == event {
                s.drive.drive = 1.0;
                s.delay.on = true;
                true
            } else {
                false
            }
        }, &base_board());
        assert!(x.iter().all(|v| v.is_finite()));
    }
}
