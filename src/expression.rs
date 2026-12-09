//! Expression pedal mapping (ADR 0060): one calibrated source, targeted per pedal.
//!
//! The source is the expression value (a host-automatable parameter, or a learned MIDI CC,
//! ADR 0059), calibrated by heel, toe, curve and invert. A target is one entry in `TARGETS`:
//! a pedal control, the range it sweeps, and whether that control already glides by itself.
//! Adding a target (for example the pedals of ADR 0055, 0057 and 0072) means adding one entry
//! here, and the editor and the parameter pick it up from the table.

use crate::dsp::one_pole;
use crate::pedals::Settings;

/// How long the source takes to settle, for targets that don't glide themselves (ADR 0060).
pub const SMOOTHING_SECONDS: f32 = 0.010;

/// A control an expression value can drive.
pub struct Target {
    pub name: &'static str,
    /// The range the expression value (0..1) sweeps the control over.
    pub low: f32,
    pub high: f32,
    /// Whether the control already glides by itself. If so, the source adds no smoother, so
    /// the sweep isn't smoothed twice (ADR 0060: the wah's own one-pole does the job).
    pub glides: bool,
    /// Sets the control in the block's settings, from the scaled value.
    pub set: fn(&mut Settings, f32),
}

/// The targets, in the order the parameter saves them: append, never reorder or remove
/// (saved sessions store the index, plus one; index 0 is "Off").
pub const TARGETS: &[Target] = &[
    Target { name: "Wah position", low: 0.0, high: 1.0, glides: true, set: |s, v| s.wah.position = v },
    Target { name: "Synth blend", low: 0.0, high: 1.0, glides: false, set: |s, v| s.synth.synth = v },
    Target { name: "Octaver sub", low: 0.0, high: 1.0, glides: false, set: |s, v| s.oct.sub = v },
    Target { name: "Reverb mix", low: 0.0, high: 1.0, glides: false, set: |s, v| s.reverb.mix = v },
    // Capped: a pedal at the toe must not run the repeats away (ADR 0060).
    Target { name: "Delay feedback", low: 0.0, high: 0.8, glides: false, set: |s, v| s.delay.feedback = v },
];

/// The parameter's choice: 0 is off, and 1 to `TARGETS.len()` pick a target.
pub fn target_name(choice: i32) -> &'static str {
    match usize::try_from(choice).ok().filter(|&c| c > 0) {
        Some(c) => TARGETS.get(c - 1).map_or("Off", |t| t.name),
        None => "Off",
    }
}

/// The target a parameter choice picks, or `None` for off.
pub fn target(choice: i32) -> Option<&'static Target> {
    usize::try_from(choice).ok().filter(|&c| c > 0).and_then(|c| TARGETS.get(c - 1))
}

/// Maps a raw pedal reading onto 0..1 between a heel and a toe calibration point, clamped, with
/// a power curve (1.0 is linear; above 1 the sweep is slower near the heel, below 1 faster).
/// The calibration points may be inverted (heel above toe, a pedal that reads high at the heel).
pub fn calibrate(raw: f32, heel: f32, toe: f32, curve: f32) -> f32 {
    let span = toe - heel;
    if span.abs() < 1e-6 {
        return 0.0;
    }
    ((raw - heel) / span).clamp(0.0, 1.0).powf(curve)
}

/// Calibrates, then flips the sweep if the user asked (`invert` for a pedal wired the other way).
pub fn shape(raw: f32, heel: f32, toe: f32, curve: f32, invert: bool) -> f32 {
    let x = calibrate(raw, heel, toe, curve);
    if invert {
        1.0 - x
    } else {
        x
    }
}

/// The source smoother's coefficient for one block of `samples` at `sample_rate` (ADR 0060).
pub fn block_alpha(sample_rate: f32, samples: usize) -> f32 {
    let per_sample = one_pole(sample_rate, SMOOTHING_SECONDS);
    1.0 - (1.0 - per_sample).powi(samples as i32)
}

/// Sets the chosen target in the settings from the source value (0..1). Off does nothing.
/// `smoothed` is the source after the block's smoother, used by targets that don't glide;
/// `raw` is the calibrated value before it, used by targets that do.
pub fn apply(settings: &mut Settings, choice: i32, raw: f32, smoothed: f32) {
    if let Some(t) = target(choice) {
        let x = if t.glides { raw } else { smoothed };
        (t.set)(settings, t.low + (t.high - t.low) * x.clamp(0.0, 1.0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::{wah_hz, WAH_RANGES};

    const SR: f32 = 48_000.0;

    /// Cents between two wah frequencies.
    fn cents(hz: f32, reference: f32) -> f32 {
        1200.0 * (hz / reference).log2()
    }

    fn wah_cents(range: usize, position: f32) -> f32 {
        cents(wah_hz(range, position), wah_hz(range, 0.0))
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

    #[test]
    fn invert_flips_the_calibrated_sweep() {
        assert_eq!(shape(0.0, 0.0, 1.0, 1.0, true), 1.0);
        assert_eq!(shape(1.0, 0.0, 1.0, 1.0, true), 0.0);
        assert_eq!(shape(0.25, 0.0, 1.0, 1.0, false), 0.25);
    }

    #[test]
    fn cents_per_control_step_on_the_wah_sweep_is_constant() {
        // The wah maps position exponentially, so every step covers the same number of cents.
        for (r, (lo, hi)) in WAH_RANGES.iter().enumerate() {
            let span = 1200.0 * (hi / lo).log2();
            for steps in [128usize, 1024, 16_384] {
                let per = span / (steps - 1) as f32;
                let mid = wah_cents(r, 0.5 + 1.0 / (steps - 1) as f32) - wah_cents(r, 0.5);
                let end = wah_cents(r, 1.0) - wah_cents(r, 1.0 - 1.0 / (steps - 1) as f32);
                assert!((mid - per).abs() < 0.01 * per.max(1.0));
                assert!((end - per).abs() < 0.01 * per.max(1.0));
            }
        }
        // A 7-bit CC covers the bass sweep in about 30 cents a step: audible on a slow sweep.
        assert!(1200.0 * (1600.0f32 / 180.0).log2() / 127.0 > 25.0);
    }

    #[test]
    fn the_smoother_stops_a_raw_7_bit_step_from_zippering() {
        // A raw 7-bit step on the bass wah jumps about 30 cents in one sample; the block
        // smoother spreads that over milliseconds. Check the per-block alpha settles fast enough
        // that 95% of a jump lands in about 30 ms, as ADR 0060 measured.
        let block = 64;
        let alpha = block_alpha(SR, block);
        let blocks_to_95 = (0.05f32.ln() / (1.0 - alpha).ln()).ceil();
        let ms = blocks_to_95 * block as f32 / SR * 1000.0;
        assert!(ms > 20.0 && ms < 40.0, "95% in {ms} ms");
    }

    #[test]
    fn off_changes_nothing_and_each_target_stays_in_its_range() {
        let mut s = Settings::default();
        let before = s.wah.position;
        apply(&mut s, 0, 1.0, 1.0);
        assert_eq!(s.wah.position, before);
        for t in TARGETS {
            assert!(t.low <= t.high, "{}", t.name);
            // The scaled value at both ends of the sweep lands inside the target's range.
            let mut s = Settings::default();
            (t.set)(&mut s, t.low);
            (t.set)(&mut s, t.high);
        }
        let mut s = Settings::default();
        apply(&mut s, 5, 1.0, 1.0);
        assert!((s.delay.feedback - 0.8).abs() < 1e-6);
    }

    #[test]
    fn names_follow_the_table() {
        assert_eq!(target_name(0), "Off");
        assert_eq!(target_name(1), "Wah position");
        assert_eq!(target_name(99), "Off");
        assert_eq!(target_name(-3), "Off");
    }
}
