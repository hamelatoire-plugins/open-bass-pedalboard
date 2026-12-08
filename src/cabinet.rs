//! The built-in bass cabinet (ADR 0040): what the Cab IR pedal plays when no impulse response is
//! loaded. A cabinet is written as biquads: the enclosure's low end, the speaker's peak and top
//! roll-off, and the mic's position. The design values are the ADR's, not measured from a real
//! cabinet. Everything here is allocation-free, so the audio thread can take the stages.

use crate::dsp::Coeffs;

/// The cabinet types, in the order the parameter lists them.
pub const TYPES: usize = 4;
/// Ported (a vented box with a bass bump) and sealed.
pub const ENCLOSURES: usize = 2;
/// On-axis near, on-axis far, off-axis near and off-axis far.
pub const MICS: usize = 4;
/// The most biquads a cabinet takes: a ported box (3), a speaker (2) and a mic (2).
pub const MAX_STAGES: usize = 7;

/// 4x10, ported, on-axis near: the cabinet a session gets with the pedal on and no file.
pub const DEFAULT_TYPE: usize = 1;
pub const DEFAULT_ENCLOSURE: usize = 0;
pub const DEFAULT_MIC: usize = 0;

/// The sample rate the editor's response curve is drawn at.
pub const DISPLAY_SAMPLE_RATE: f32 = 48_000.0;

/// One cabinet's design values, in Hz and dB (ADR 0040, "The prototype").
struct Spec {
    /// The ported box's -3 dB point, at its tuning.
    ported_hz: f32,
    /// The sealed box's corner.
    sealed_hz: f32,
    /// The cone's peak (breakup) and its gain and width.
    cone_hz: f32,
    cone_db: f32,
    cone_q: f32,
    /// Where the speaker rolls off above the cone.
    top_hz: f32,
}

const SPECS: [Spec; TYPES] = [
    Spec { ported_hz: 40.0, sealed_hz: 60.0, cone_hz: 2_800.0, cone_db: 2.0, cone_q: 1.5, top_hz: 4_500.0 },
    Spec { ported_hz: 50.0, sealed_hz: 70.0, cone_hz: 3_500.0, cone_db: 3.0, cone_q: 1.5, top_hz: 5_500.0 },
    Spec { ported_hz: 45.0, sealed_hz: 60.0, cone_hz: 2_200.0, cone_db: 3.0, cone_q: 1.2, top_hz: 3_500.0 },
    Spec { ported_hz: 55.0, sealed_hz: 75.0, cone_hz: 2_500.0, cone_db: 2.0, cone_q: 1.5, top_hz: 4_500.0 },
];

/// The enclosure's stages: ported is a fourth-order Butterworth high-pass at the tuning (two
/// biquads, Q 0.541 and 1.307) and the port's bump just above it, +3 dB at 1.2 times the tuning.
/// Sealed is a second-order high-pass at the sealed corner.
fn enclosure(spec: &Spec, enclosure: usize, sr: f32) -> ([Coeffs; 3], usize) {
    let mut out = [Coeffs::PASS; 3];
    if enclosure == 0 {
        out[0] = Coeffs::highpass(sr, spec.ported_hz, 0.541);
        out[1] = Coeffs::highpass(sr, spec.ported_hz, 1.307);
        out[2] = Coeffs::peaking(sr, spec.ported_hz * 1.2, 1.5, 3.0);
        (out, 3)
    } else {
        out[0] = Coeffs::highpass(sr, spec.sealed_hz, 0.707);
        (out, 1)
    }
}

/// The mic's stages: off-axis rolls the top off at 3 kHz, and near adds the proximity lift below
/// about 110 Hz. Far from the grille, there is no lift.
fn mic(mic: usize, sr: f32) -> ([Coeffs; 2], usize) {
    let (off_axis, near) = mic_shape(mic);
    let mut out = [Coeffs::PASS; 2];
    let mut n = 0;
    if off_axis {
        out[n] = Coeffs::lowpass(sr, 3_000.0, 0.707);
        n += 1;
    }
    if near {
        out[n] = Coeffs::low_shelf(sr, 110.0, 4.0);
        n += 1;
    }
    (out, n)
}

/// Whether a mic is off the cone's axis, and whether it's near the grille.
pub fn mic_shape(mic: usize) -> (bool, bool) {
    match mic {
        0 => (false, true),
        1 => (false, false),
        2 => (true, true),
        _ => (true, false),
    }
}

/// The whole cabinet's stages, in order, and how many of them are in use. Clamps out-of-range
/// indices, so a bad saved value still plays a cabinet.
pub fn stages(cab_type: usize, enclosure_kind: usize, mic_kind: usize, sr: f32) -> ([Coeffs; MAX_STAGES], usize) {
    let spec = &SPECS[cab_type.min(TYPES - 1)];
    let mut out = [Coeffs::PASS; MAX_STAGES];
    let (box_stages, box_n) = enclosure(spec, enclosure_kind.min(ENCLOSURES - 1), sr);
    let mut n = box_n;
    out[..n].copy_from_slice(&box_stages[..n]);
    out[n] = Coeffs::peaking(sr, spec.cone_hz, spec.cone_q, spec.cone_db);
    n += 1;
    out[n] = Coeffs::lowpass(sr, spec.top_hz, 0.707);
    n += 1;
    let (mic_stages, mic_n) = mic(mic_kind.min(MICS - 1), sr);
    out[n..n + mic_n].copy_from_slice(&mic_stages[..mic_n]);
    n += mic_n;
    (out, n)
}

/// The cabinet's gain at `freq_hz`, in dB, for the editor's response curve.
pub fn response_db(cab_type: usize, enclosure_kind: usize, mic_kind: usize, freq_hz: f32) -> f32 {
    let (out, n) = stages(cab_type, enclosure_kind, mic_kind, DISPLAY_SAMPLE_RATE);
    out[..n].iter().map(|c| c.magnitude_db(DISPLAY_SAMPLE_RATE, freq_hz.max(1.0))).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::Biquad;
    use std::f32::consts::TAU;

    const SR: f32 = 48_000.0;

    fn gain_at(coeffs: &[Coeffs], f: f32) -> f32 {
        coeffs.iter().map(|c| c.magnitude_db(SR, f)).sum()
    }

    /// The gain a sine reads through the biquads, measured after they settle.
    fn measured_db(coeffs: &[Coeffs], f: f32) -> f32 {
        let mut chain: Vec<Biquad> = coeffs.iter().map(|c| Biquad::new(*c)).collect();
        let (settle, window) = (SR as usize / 2, SR as usize);
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for n in 0..settle + window {
            let mut y = (TAU * f * n as f32 / SR).sin();
            for b in chain.iter_mut() {
                y = b.process(y);
            }
            if n >= settle {
                let p = (TAU * f * n as f32 / SR) as f64;
                re += y as f64 * p.cos();
                im += y as f64 * p.sin();
            }
        }
        let amp = 2.0 * (re * re + im * im).sqrt() / window as f64;
        (20.0 * amp.max(1e-12).log10()) as f32
    }

    #[test]
    fn the_default_is_a_4x10_ported_on_axis_near() {
        let (out, n) = stages(DEFAULT_TYPE, DEFAULT_ENCLOSURE, DEFAULT_MIC, SR);
        assert_eq!(n, 6, "ported (3), speaker (2), near mic (1)");
        assert_eq!(out[..n], {
            let mut want = [Coeffs::PASS; MAX_STAGES];
            let (b, bn) = enclosure(&SPECS[1], 0, SR);
            want[..bn].copy_from_slice(&b[..bn]);
            want[3] = Coeffs::peaking(SR, 3_500.0, 1.5, 3.0);
            want[4] = Coeffs::lowpass(SR, 5_500.0, 0.707);
            want[5] = Coeffs::low_shelf(SR, 110.0, 4.0);
            want[..n].to_vec()
        }[..]);
    }

    #[test]
    fn enclosures_sit_at_their_corners() {
        // A Butterworth's -3 dB point is its cutoff: the ported pair reads -3 dB at the tuning,
        // and the sealed high-pass reads -3 dB at its corner.
        for (i, spec) in SPECS.iter().enumerate() {
            let (ported, n) = enclosure(spec, 0, SR);
            assert_eq!(n, 3);
            let at_tuning = gain_at(&ported[..2], spec.ported_hz);
            assert!((at_tuning + 3.0).abs() < 0.1, "type {i} ported at its tuning: {at_tuning}");
            let (sealed, n) = enclosure(spec, 1, SR);
            assert_eq!(n, 1);
            let at_corner = gain_at(&sealed[..1], spec.sealed_hz);
            assert!((at_corner + 3.0).abs() < 0.1, "type {i} sealed at its corner: {at_corner}");
        }
    }

    #[test]
    fn a_ported_box_falls_away_faster_below_its_tuning_than_a_sealed_one() {
        let (ported, pn) = enclosure(&SPECS[1], 0, SR);
        let (sealed, sn) = enclosure(&SPECS[1], 1, SR);
        let p = gain_at(&ported[..pn], 25.0);
        let s = gain_at(&sealed[..sn], 25.0);
        assert!(p < s - 4.0, "ported {p} dB, sealed {s} dB at 25 Hz");
    }

    #[test]
    fn the_biquads_are_exact_to_their_formulas() {
        // The realised cascade, measured with a sine, reads the same gain as the formula.
        let (out, n) = stages(1, 0, 0, SR);
        for f in [40.0, 55.0, 100.0, 1_000.0, 3_500.0] {
            let measured = measured_db(&out[..n], f);
            let formula = gain_at(&out[..n], f);
            assert!((measured - formula).abs() < 0.05, "{f} Hz: measured {measured}, formula {formula}");
        }
    }

    #[test]
    fn every_combination_fits_its_stages_and_is_finite() {
        for t in 0..TYPES {
            for e in 0..ENCLOSURES {
                for m in 0..MICS {
                    let (out, n) = stages(t, e, m, SR);
                    assert!(n >= 2 && n <= MAX_STAGES, "{t} {e} {m}: {n}");
                    assert!(out[..n].iter().all(|c| [30.0f32, 1_000.0, 20_000.0].iter().all(|&f| c.magnitude_db(SR, f).is_finite())));
                }
            }
        }
    }

    #[test]
    fn out_of_range_indices_clamp_to_a_real_cabinet() {
        assert_eq!(stages(99, 99, 99, SR).1, stages(TYPES - 1, ENCLOSURES - 1, MICS - 1, SR).1);
    }

    #[test]
    fn the_cabinets_differ_and_the_mic_darkens_off_axis() {
        // Different speakers sound different: the 1x15 and the 8x10 disagree at 2 kHz.
        assert!((response_db(0, 0, 0, 2_000.0) - response_db(2, 0, 0, 2_000.0)).abs() > 1.0);
        // Off-axis rolls the top off, so the top reads lower than on-axis.
        assert!(response_db(1, 0, 2, 4_000.0) < response_db(1, 0, 0, 4_000.0) - 3.0);
    }
}
