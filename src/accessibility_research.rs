//! Test-only prototypes for ADR 0068 (accessibility). Nothing here ships: the module is
//! registered with `#[cfg(test)]` in `lib.rs`, and the editor is unchanged.
//!
//! The colours are copied from `editor.rs` (its palette consts are private), so a change
//! there needs a matching change here.

/// The palette in `editor.rs`, as RGB.
const BG: [u8; 3] = [16, 17, 20];
const BOARD: [u8; 3] = [24, 25, 29];
const BODY: [u8; 3] = [36, 38, 44];
const SCREEN: [u8; 3] = [11, 12, 15];
const LABEL: [u8; 3] = [150, 156, 168];
const DIM: [u8; 3] = [90, 90, 90];
const BLACK: [u8; 3] = [0, 0, 0];

/// WCAG 2.x relative luminance.
fn luminance(c: [u8; 3]) -> f64 {
    let lin = |v: u8| {
        let v = v as f64 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

/// WCAG contrast ratio, from 1 to 21.
pub fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// The smallest grey that reaches `target` on every background the dim text sits on.
fn smallest_grey_for(target: f64, backgrounds: &[[u8; 3]]) -> Option<u8> {
    (0..=255u8).find(|&g| backgrounds.iter().all(|&bg| contrast([g, g, g], bg) >= target))
}

#[test]
fn the_shipped_dim_text_fails_wcag_aa_on_every_panel() {
    // DIM is used for the OFF footswitch label, slot place names and the knob captions.
    for bg in [BOARD, BODY, SCREEN, BG] {
        assert!(contrast(DIM, bg) < 4.5, "DIM on {bg:?} is {:.2}", contrast(DIM, bg));
    }
}

#[test]
fn the_label_colour_passes_wcag_aa_on_the_panels() {
    for bg in [BOARD, BODY, SCREEN] {
        assert!(contrast(LABEL, bg) >= 4.5, "LABEL on {bg:?} is {:.2}", contrast(LABEL, bg));
    }
}

#[test]
fn the_smallest_dim_grey_that_passes_aa_is_141() {
    // A proposed fix: keep DIM a neutral grey, lift it to the least that passes 4.5:1 on all four.
    let backgrounds = [BOARD, BODY, SCREEN, BG];
    assert_eq!(smallest_grey_for(4.5, &backgrounds), Some(141));
    assert!(contrast([141, 141, 141], BODY) >= 4.5);
}

#[test]
fn the_aaa_dim_grey_is_177() {
    let backgrounds = [BOARD, BODY, SCREEN, BG];
    assert_eq!(smallest_grey_for(7.0, &backgrounds), Some(177));
}

#[test]
fn black_text_on_every_lit_pedal_colour_passes() {
    // The lit badge and the knob buttons print BLACK on the pedal colour; it passes everywhere.
    let lit = [
        [80, 160, 230], [165, 115, 230], [240, 135, 55], [105, 205, 115], [70, 205, 205], [230, 190, 70],
        [230, 95, 130], [205, 225, 70], [230, 70, 60], [135, 155, 180], [245, 115, 175], [120, 140, 245],
        [95, 215, 165], [160, 130, 215], [210, 160, 95], [140, 215, 245], [120, 225, 200], [200, 165, 240],
        [225, 85, 60], [175, 145, 115], [255, 235, 140],
    ];
    for c in lit {
        assert!(contrast(BLACK, c) >= 4.5, "black on {c:?} is {:.2}", contrast(BLACK, c));
    }
}

#[test]
fn the_off_state_non_text_marks_fall_below_3_to_1() {
    // WCAG 1.4.11 wants 3:1 for a state indicator. The off LED and the off footswitch's
    // badge are drawn in greys that fail it, so the off state reads only by its label.
    assert!(contrast([45, 45, 45], BODY) < 3.0);
    assert!(contrast([60, 60, 60], BOARD) < 3.0);
}

/// Machado, Oliveira and Fernandes (2009), severity 1.0, applied in linear RGB.
fn simulate(c: [u8; 3], kind: &str) -> [f64; 3] {
    let m: [[f64; 3]; 3] = match kind {
        "protan" => [[0.152286, 1.052583, -0.204868], [0.114503, 0.786281, 0.099216], [-0.003882, -0.048116, 1.051998]],
        _ => [[0.367322, 0.860646, -0.227968], [0.280085, 0.672501, 0.047413], [-0.011820, 0.042940, 0.968881]],
    };
    let lin = |v: u8| {
        let v = v as f64 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    let x = [lin(c[0]), lin(c[1]), lin(c[2])];
    [0, 1, 2].map(|i| (m[i][0] * x[0] + m[i][1] * x[1] + m[i][2] * x[2]).clamp(0.0, 1.0))
}

fn lab(rgb_lin: [f64; 3]) -> [f64; 3] {
    let [r, g, b] = rgb_lin;
    let x = (0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047;
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let z = (0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883;
    let f = |t: f64| if t > 0.008856 { t.cbrt() } else { 7.787 * t + 16.0 / 116.0 };
    let (fx, fy, fz) = (f(x), f(y), f(z));
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

#[test]
fn fuzz_and_nam_are_the_pair_a_deuteranope_cannot_tell_apart() {
    // Both are red-orange: FUZZ (230, 70, 60) and NAM (225, 85, 60). Under deuteranopia
    // their CIE76 difference is about 1, under normal vision about 8.
    let distance = |a: [f64; 3], b: [f64; 3]| {
        let (la, lb) = (lab(a), lab(b));
        ((la[0] - lb[0]).powi(2) + (la[1] - lb[1]).powi(2) + (la[2] - lb[2]).powi(2)).sqrt()
    };
    let lin = |c: [u8; 3]| {
        let f = |v: u8| {
            let v = v as f64 / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        [f(c[0]), f(c[1]), f(c[2])]
    };
    let fuzz = [230, 70, 60];
    let nam = [225, 85, 60];
    let normal = distance(lin(fuzz), lin(nam));
    let deutan = distance(simulate(fuzz, "deutan"), simulate(nam, "deutan"));
    assert!(normal > 6.0 && normal < 10.0, "normal {normal:.1}");
    assert!(deutan < 2.0, "deutan {deutan:.1}");
}
