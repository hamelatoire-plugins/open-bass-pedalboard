//! Test-only measurements for ADR 0071 (other platforms). Nothing here ships: the module is
//! `#[cfg(test)]` in `lib.rs`, and the tests print numbers rather than assert on speed, since
//! wall-clock timings are not stable enough to gate a build on.
//!
//! What's measured: the real-time factor of the board on this machine, one effect at a time
//! and with the seven heaviest on at once. That is the CPU proxy the ADR uses for the Raspberry
//! Pi and WebAssembly options; neither target is built or run here.

use crate::chain::{Layout, Pedal, SLOTS};
use crate::pedals::{Board, Settings};
use std::time::Instant;

const RATE: f32 = 48_000.0;
/// Seconds of audio per timing run.
const SECONDS: f32 = 10.0;

/// The bass-voiced effects that can sit in a slot (the tuner is built in, and Nam needs a
/// capture file, so it is left out of the per-effect table).
const EFFECTS: [Pedal; 17] = [
    Pedal::Comp,
    Pedal::Oct,
    Pedal::Drive,
    Pedal::Filter,
    Pedal::Chorus,
    Pedal::Delay,
    Pedal::Eq,
    Pedal::Synth,
    Pedal::Fuzz,
    Pedal::Gate,
    Pedal::Phaser,
    Pedal::Flanger,
    Pedal::Tremolo,
    Pedal::Reverb,
    Pedal::Wah,
    Pedal::Freeze,
    Pedal::Crush,
];

/// Turns one effect on in the settings.
fn switch_on(s: &mut Settings, pedal: Pedal) {
    match pedal {
        Pedal::Comp => s.comp.on = true,
        Pedal::Oct => s.oct.on = true,
        Pedal::Drive => s.drive.on = true,
        Pedal::Filter => s.filter.on = true,
        Pedal::Chorus => s.chorus.on = true,
        Pedal::Delay => s.delay.on = true,
        Pedal::Eq => s.eq.on = true,
        Pedal::Synth => s.synth.on = true,
        Pedal::Fuzz => s.fuzz.on = true,
        Pedal::Gate => s.gate.on = true,
        Pedal::Phaser => s.phaser.on = true,
        Pedal::Flanger => s.flanger.on = true,
        Pedal::Tremolo => s.tremolo.on = true,
        Pedal::Reverb => s.reverb.on = true,
        Pedal::Wah => s.wah.on = true,
        Pedal::Freeze => s.freeze.on = true,
        Pedal::Crush => s.bitcrusher.on = true,
        _ => {}
    }
}

/// A short bass-like test signal: a 55 Hz pluck train with a little 110 Hz, stereo.
fn bass_input(frames: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        let t = i as f32 / RATE;
        let env = (-(t % 0.6) / 0.5).exp();
        let x = 0.4 * env * ((2.0 * std::f32::consts::PI * 55.0 * t).sin() + 0.3 * (2.0 * std::f32::consts::PI * 110.0 * t).sin());
        out.push(x);
        out.push(x);
    }
    out
}

/// Runs `seconds` of bass through a board with `order` and `settings`, and returns the time
/// the best of three runs took, as a real-time factor (how many times faster than real time).
fn realtime_factor(order: &[Pedal; SLOTS], settings: &Settings) -> f64 {
    let frames = (RATE * SECONDS) as usize;
    let input = bass_input(frames);
    let mut best = f64::MAX;
    for _ in 0..3 {
        let mut board = Board::new(RATE);
        board.set_block(settings);
        board.set_order(&Layout::from(*order));
        let mut buf = input.clone();
        // `process` takes one stereo frame per call: feed the frames one at a time.
        // Let the board's fades and the first blocks settle before timing starts.
        for frame in buf[..2 * 4_800].chunks_exact_mut(2) {
            board.process(frame);
        }
        let mut buf = input.clone();
        let start = Instant::now();
        for frame in buf.chunks_exact_mut(2) {
            board.process(frame);
        }
        let secs = start.elapsed().as_secs_f64();
        assert!(buf.iter().all(|x| x.is_finite()), "non-finite output");
        best = best.min(secs);
    }
    SECONDS as f64 / best
}

/// Every slot but the first holds the tuner, which is an empty slot (ADR 0026).
fn one_effect_order(pedal: Pedal) -> [Pedal; SLOTS] {
    let mut order = [Pedal::Tuner; SLOTS];
    order[0] = pedal;
    order
}

#[test]
fn per_effect_realtime_factor() {
    println!("effect,realtime_factor");
    for pedal in EFFECTS {
        let mut s = Settings::default();
        switch_on(&mut s, pedal);
        let rtf = realtime_factor(&one_effect_order(pedal), &s);
        println!("{pedal:?},{rtf:.0}");
    }
}

#[test]
fn worst_case_seven_heaviest_realtime_factor() {
    // Seven effects that each do the most work per sample: a reverb, a freeze, a synth, a
    // delay, a chorus, a flanger and a gate with the envelope filter after them.
    let heavy = [Pedal::Reverb, Pedal::Freeze, Pedal::Synth, Pedal::Delay, Pedal::Chorus, Pedal::Flanger, Pedal::Filter];
    let mut s = Settings::default();
    for pedal in heavy {
        switch_on(&mut s, pedal);
    }
    let order: [Pedal; SLOTS] = heavy;
    let rtf = realtime_factor(&order, &s);
    println!("worst_case_7_slots,{rtf:.0}");
    assert!(rtf.is_finite() && rtf > 0.0);
}

#[test]
fn every_effect_on_in_seven_slots_realtime_factor() {
    // Each effect in its own slot would need 17 slots, so this runs the seven heaviest in
    // turn and reports the worst. The other three measurements are in the table above.
    let mut worst = f64::MAX;
    for chunk in EFFECTS.chunks(SLOTS) {
        let mut order = [Pedal::Tuner; SLOTS];
        let mut s = Settings::default();
        for (slot, pedal) in chunk.iter().enumerate() {
            order[slot] = *pedal;
            switch_on(&mut s, *pedal);
        }
        worst = worst.min(realtime_factor(&order, &s));
    }
    println!("worst_chunk_of_seven,{worst:.0}");
    assert!(worst.is_finite() && worst > 0.0);
}
