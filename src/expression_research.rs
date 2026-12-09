//! Expression pedal mapping research (ADR 0060). Test-only: nothing here is used by the plugin.
//!
//! Measures how a stepped control (a 7-bit or 14-bit MIDI CC, or host automation) lands on the
//! wah's sweep, which smoother keeps it from zippering, and how a heel and toe calibration maps a
//! raw pedal reading onto 0..1. Run with `cargo test --lib expression_research -- --nocapture`.

use crate::dsp::one_pole;
use crate::effects::{wah_hz, WAH_RANGES};

const SR: f32 = 48_000.0;

/// Maps a raw pedal reading onto 0..1 between a heel and a toe calibration point, clamped, with
/// a power curve (1.0 is linear; above 1 the sweep is slower near the heel, below 1 faster).
/// The calibration points may be inverted (a pedal that reads high at the heel).
pub fn calibrate(raw: f32, heel: f32, toe: f32, curve: f32) -> f32 {
    let span = toe - heel;
    if span.abs() < 1e-6 {
        return 0.0;
    }
    ((raw - heel) / span).clamp(0.0, 1.0).powf(curve)
}

/// Cents between two wah frequencies.
fn cents(hz: f32, reference: f32) -> f32 {
    1200.0 * (hz / reference).log2()
}

/// The wah's frequency at a position on a range (0 bass, 1 guitar), in cents from its bottom.
fn wah_cents(range: usize, position: f32) -> f32 {
    cents(wah_hz(range, position), wah_hz(range, 0.0))
}

#[derive(Clone, Copy, Debug)]
enum Smoothing {
    /// Jumps at each event, as with `SmoothingStyle::None`.
    Raw,
    /// The wah's own per-sample one-pole glide, with its time constant in seconds.
    OnePole(f32),
    /// A linear ramp to each new target over this many seconds (nih-plug's `Linear`).
    Linear(f32),
}

/// Position per sample for a sweep 0 to 1 over `seconds`, delivered as `steps` evenly spaced
/// control values (0..=steps-1 mapped onto 0..1), with the given smoothing, plus the ideal
/// continuous sweep it approximates.
fn sweep(smoothing: Smoothing, steps: usize, seconds: f32) -> (Vec<f32>, Vec<f32>) {
    let n = (seconds * SR) as usize;
    let per_step = seconds * SR / (steps - 1) as f32;
    let alpha = match smoothing {
        Smoothing::OnePole(t) => one_pole(SR, t),
        _ => 1.0,
    };
    let ramp = match smoothing {
        Smoothing::Linear(t) => (t * SR) as usize,
        _ => 0,
    };
    let mut pos = 0.0f32;
    let mut target = 0.0f32;
    let mut from = 0.0f32;
    let mut ramp_i = 0usize;
    let mut k = 0usize;
    let mut next_event = 0.0f32;
    let mut out = Vec::with_capacity(n);
    let mut ideal = Vec::with_capacity(n);
    for i in 0..n {
        if (i as f32) >= next_event && k < steps {
            target = k as f32 / (steps - 1) as f32;
            from = pos;
            ramp_i = 0;
            k += 1;
            next_event += per_step;
        }
        match smoothing {
            Smoothing::Raw => pos = target,
            Smoothing::OnePole(_) => pos += (target - pos) * alpha,
            Smoothing::Linear(_) => {
                if ramp_i < ramp {
                    ramp_i += 1;
                    pos = from + (target - from) * ramp_i as f32 / ramp as f32;
                } else {
                    pos = target;
                }
            }
        }
        out.push(pos);
        ideal.push(i as f32 / SR / seconds);
    }
    (out, ideal)
}

/// Worst jump between samples, in cents per millisecond, and the worst gap in cents from the
/// ideal sweep after the first fifth of a second (the start is the ramp-up, not the sweep).
fn zipper_metrics(smoothing: Smoothing, steps: usize) -> (f32, f32) {
    let seconds = 2.0;
    let (pos, ideal) = sweep(smoothing, steps, seconds);
    let c: Vec<f32> = pos.iter().map(|&p| wah_cents(0, p)).collect();
    let ci: Vec<f32> = ideal.iter().map(|&p| wah_cents(0, p)).collect();
    let max_rate = c.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max) * SR / 1000.0;
    let skip = (0.2 * SR) as usize;
    let max_dev = c
        .iter()
        .zip(&ci)
        .skip(skip)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0f32, f32::max);
    (max_rate, max_dev)
}

#[test]
fn cents_per_control_step_on_the_wah_sweep() {
    // The wah maps position exponentially, so every step covers the same number of cents.
    println!("range       steps   cents per step");
    for (r, (lo, hi)) in WAH_RANGES.iter().enumerate() {
        let span = 1200.0 * (hi / lo).log2();
        for steps in [128usize, 1024, 16_384] {
            let per = span / (steps - 1) as f32;
            println!("{:<11} {:>5}   {:>8.2}", if r == 0 { "bass" } else { "guitar" }, steps, per);
            // The mapping is exponential, so a step in the middle of the sweep matches the ends.
            let mid = wah_cents(r, 0.5 + 1.0 / (steps - 1) as f32) - wah_cents(r, 0.5);
            let end = wah_cents(r, 1.0) - wah_cents(r, 1.0 - 1.0 / (steps - 1) as f32);
            assert!((mid - per).abs() < 0.01 * per.max(1.0));
            assert!((end - per).abs() < 0.01 * per.max(1.0));
        }
    }
    // The shipped 7-bit CC covers the bass sweep in about 30 cents a step: audible as steps.
    assert!(1200.0 * (1600.0f32 / 180.0).log2() / 127.0 > 25.0);
}

#[test]
fn smoothing_stops_a_7_bit_cc_from_zippering() {
    println!("smoothing            steps   max cents/ms   max dev from ideal (cents)");
    let modes = [
        ("raw (no smoother)", Smoothing::Raw),
        ("wah one-pole 10 ms", Smoothing::OnePole(0.010)),
        ("linear 30 ms", Smoothing::Linear(0.030)),
    ];
    for steps in [128usize, 16_384] {
        let mut results = Vec::new();
        for (name, mode) in modes {
            let (rate, dev) = zipper_metrics(mode, steps);
            println!("{name:<20} {steps:>5}   {rate:>12.3}   {dev:>10.2}");
            results.push((rate, dev));
        }
        // Either smoother cuts the jump per millisecond that a raw step makes.
        assert!(results[1].0 < results[0].0 * 0.5);
        assert!(results[2].0 < results[0].0 * 0.5);
    }
}

#[test]
fn settling_time_of_each_smoother() {
    // 95% of a single jump: a one-pole reaches it at 3 time constants; a linear ramp at 95% of
    // its length. Both are about 30 ms, which is the lag an expression sweep would hear.
    let tau = 0.010f32;
    let one_pole_95 = -(0.05f32.ln()) * tau * 1000.0;
    let linear_95 = 0.95 * 30.0;
    println!("one-pole 10 ms settles to 95% in {one_pole_95:.1} ms; linear 30 ms in {linear_95:.1} ms");
    assert!((one_pole_95 - 30.0).abs() < 1.0);
}

#[test]
fn heel_and_toe_calibration_maps_onto_the_sweep() {
    // A 10-bit reading with the heel at 60 and the toe at 960, linear.
    assert_eq!(calibrate(60.0, 60.0, 960.0, 1.0), 0.0);
    assert_eq!(calibrate(960.0, 60.0, 960.0, 1.0), 1.0);
    assert!((calibrate(510.0, 60.0, 960.0, 1.0) - 0.5).abs() < 1e-6);
    // Outside the calibrated range it clamps rather than running past the ends.
    assert_eq!(calibrate(0.0, 60.0, 960.0, 1.0), 0.0);
    assert_eq!(calibrate(1023.0, 60.0, 960.0, 1.0), 1.0);
    // An inverted pedal (reads high at the heel) maps the same way.
    assert_eq!(calibrate(960.0, 960.0, 60.0, 1.0), 0.0);
    assert_eq!(calibrate(60.0, 960.0, 60.0, 1.0), 1.0);
    // A curve of 2 halves the midpoint, slowing the sweep near the heel.
    assert!((calibrate(510.0, 60.0, 960.0, 2.0) - 0.25).abs() < 0.01);
    // Degenerate calibration (heel equals toe) is silent rather than NaN.
    assert_eq!(calibrate(500.0, 500.0, 500.0, 1.0), 0.0);
}
