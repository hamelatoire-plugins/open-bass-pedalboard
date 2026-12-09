//! Headphone and room voicing research (ADR 0065). Test-only: nothing here is in the plugin, and
//! the tests print tables for the ADR. Each prototype is a few biquads or delays, so each is
//! checked for latency (the first output sample that is not silence) and measured with Goertzel
//! tones over whole hertz, so the bins are exact.

use crate::dsp::{db_to_gain, Biquad, Coeffs};
use std::f32::consts::TAU;

const SR: f32 = 48_000.0;
/// Three seconds of signal: the first second warms the filters up, the last two are measured.
const TOTAL: usize = 144_000;
const WARM: usize = 48_000;
/// The floor for a silent output, in dB.
const SILENT_DB: f32 = -160.0;

fn db(x: f32) -> f32 {
    (20.0 * x.abs().max(1e-8).log10()).max(SILENT_DB)
}

/// The level of one whole-hertz tone in `x`, in dB (amplitude, not RMS).
fn tone_db(x: &[f32], freq: f32) -> f32 {
    let (mut re, mut im) = (0.0f64, 0.0f64);
    let w = TAU as f64 * freq as f64 / SR as f64;
    for (i, v) in x.iter().enumerate() {
        let p = w * i as f64;
        re += *v as f64 * p.cos();
        im -= *v as f64 * p.sin();
    }
    let amp = 2.0 * (re * re + im * im).sqrt() / x.len() as f64;
    db(amp as f32)
}

fn sine(freq: f32, amp: f32) -> Vec<f32> {
    (0..TOTAL).map(|i| amp * (TAU * freq * i as f32 / SR).sin()).collect()
}

/// The measured part of a run: everything after the warm-up.
fn measured(x: &[f32]) -> &[f32] {
    &x[WARM..]
}

/// The index of the first sample that is not silence, or None.
fn first_sound(x: &[f32]) -> Option<usize> {
    x.iter().position(|v| v.abs() > 1e-6)
}

// ---------------------------------------------------------------------------------------------
// 1. Crossfeed for headphones.
// ---------------------------------------------------------------------------------------------

/// A crossfeed: each ear hears the other channel, low-passed, at `cross_db`. `normalise` divides
/// the whole output by (1 + g) so a mono signal keeps its level at the top of the band, at the
/// cost of the direct path being quieter.
pub struct Crossfeed {
    lp_l: Biquad,
    lp_r: Biquad,
    g: f32,
    norm: f32,
}

impl Crossfeed {
    pub fn new(cutoff_hz: f32, cross_db: f32, normalise: bool) -> Self {
        let g = db_to_gain(cross_db);
        let norm = if normalise { 1.0 / (1.0 + g) } else { 1.0 };
        Self {
            lp_l: Biquad::new(Coeffs::lowpass(SR, cutoff_hz, 0.5)),
            lp_r: Biquad::new(Coeffs::lowpass(SR, cutoff_hz, 0.5)),
            g,
            norm,
        }
    }

    pub fn process(&mut self, l: f32, r: f32) -> (f32, f32) {
        let cl = self.lp_l.process(l);
        let cr = self.lp_r.process(r);
        ((l + self.g * cr) * self.norm, (r + self.g * cl) * self.norm)
    }
}

/// Runs a crossfeed on a stereo pair and returns both outputs.
fn run_crossfeed(cf: &mut Crossfeed, l: &[f32], r: &[f32]) -> (Vec<f32>, Vec<f32>) {
    l.iter().zip(r).map(|(&a, &b)| cf.process(a, b)).unzip()
}

#[test]
fn crossfeed_separation_and_mono_level() {
    let freqs = [50.0, 100.0, 300.0, 1000.0, 3000.0];
    let silence = vec![0.0; TOTAL];
    println!("\nCrossfeed, 700 Hz low-pass, cross level -6 dB (g = 0.5). Source: hard left sine.");
    println!("f (Hz) | A direct-unity: sep dB | B normalised: sep dB | A mono gain dB | B mono gain dB");
    for &f in &freqs {
        let src = sine(f, 0.5);
        let mut row = format!("{f:>6.0} |");
        let mut mono = Vec::new();
        for normalise in [false, true] {
            let mut cf = Crossfeed::new(700.0, -6.0, normalise);
            let (lo, ro) = run_crossfeed(&mut cf, &src, &silence);
            let sep = tone_db(measured(&lo), f) - tone_db(measured(&ro), f);
            row += &format!(" {sep:>21.1} |");
            let mut cf = Crossfeed::new(700.0, -6.0, normalise);
            let (lm, _) = run_crossfeed(&mut cf, &src, &src);
            mono.push(tone_db(measured(&lm), f) - tone_db(measured(&src), f));
        }
        println!("{row} {:>13.2} | {:>13.2}", mono[0], mono[1]);
    }

    // Zero latency: an impulse in the left channel comes out of the left at sample 0.
    let mut impulse = vec![0.0; 16];
    impulse[0] = 1.0;
    let mut cf = Crossfeed::new(700.0, -6.0, false);
    let (lo, ro) = run_crossfeed(&mut cf, &impulse, &vec![0.0; 16]);
    println!("Latency: left out first sound at sample {:?}, right out at {:?}", first_sound(&lo), first_sound(&ro));
    assert_eq!(first_sound(&lo), Some(0));
    assert_eq!(first_sound(&ro), Some(0));

    // The crossfeed is a low-pass on the crossed path: at 3 kHz the other ear hears almost none.
    let src = sine(3000.0, 0.5);
    let mut cf = Crossfeed::new(700.0, -6.0, false);
    let (lo, ro) = run_crossfeed(&mut cf, &src, &vec![0.0; TOTAL]);
    // A 700 Hz second-order low-pass gives about 32 dB at 3 kHz (see the table above).
    assert!(tone_db(measured(&lo), 3000.0) - tone_db(measured(&ro), 3000.0) > 25.0);
}

// ---------------------------------------------------------------------------------------------
// 2. Room modes at the bottom of the band.
// ---------------------------------------------------------------------------------------------

/// The first axial room modes (Hz) of a room `length_m` long, at 343 m/s.
fn axial_modes(length_m: f32) -> [f32; 2] {
    let f1 = 343.0 / (2.0 * length_m);
    [f1, 2.0 * f1]
}

#[test]
fn room_mode_bump_at_the_bass_end() {
    println!("\nAxial room modes, f = 343 / (2 L), for a room L metres long:");
    println!("L (m) | 1st mode Hz | 2nd mode Hz");
    for l in [3.0f32, 4.0, 5.0, 6.0] {
        let [a, b] = axial_modes(l);
        println!("{l:>5.1} | {a:>11.1} | {b:>11.1}");
    }

    // A mode as a narrow peak: +6 dB at Q 8, the shape a room mode takes in a sealed room.
    let mode = 42.9;
    let c = Coeffs::peaking(SR, mode, 8.0, 6.0);
    println!("\nModal peak at {mode} Hz, +6 dB, Q 8 (magnitude, dB):");
    for f in [25.0f32, 30.0, 36.0, 40.0, 42.9, 46.0, 55.0, 80.0] {
        println!("  {f:>5.1} Hz {:>6.2}", c.magnitude_db(SR, f));
    }
    let peak = c.magnitude_db(SR, mode);
    assert!((peak - 6.0).abs() < 0.1, "a peaking filter at its centre is its gain");
    // A headphone with its low end at ~40 Hz cannot play the mode below its own response; the
    // prototype would boost what the headphone can't reproduce, so the mode is useful only from ~40 Hz up.
    assert!(c.magnitude_db(SR, 25.0).abs() < 1.0);
}

// ---------------------------------------------------------------------------------------------
// 3. Early reflections: a few delayed, filtered taps, zero latency on the dry path.
// ---------------------------------------------------------------------------------------------

/// Early reflections as (delay ms, gain, left or right). The wet path is delayed; the dry path is not.
const TAPS: [(f32, f32, bool); 6] = [
    (7.0, 0.35, false),
    (11.0, 0.30, true),
    (17.0, 0.25, false),
    (23.0, 0.20, true),
    (31.0, 0.15, false),
    (41.0, 0.10, true),
];

#[test]
fn early_reflections_keep_the_dry_path_at_zero_latency() {
    let mut impulse = vec![0.0; 4_800];
    impulse[0] = 1.0;
    // Dry path: unchanged, first sound at 0. Wet: the taps, added to the dry with the 6 taps.
    let mut out_l = impulse.clone();
    let mut out_r = impulse.clone();
    for &(ms, g, right) in &TAPS {
        let at = (ms * SR / 1000.0).round() as usize;
        if right {
            out_r[at] += g;
        } else {
            out_l[at] += g;
        }
    }
    println!("\nEarly reflections (6 taps, 7 to 41 ms, 0.10 to 0.35 gain):");
    println!("Dry first sound at sample {:?} (0 is zero latency)", first_sound(&out_l));
    let energy: f32 = TAPS.iter().map(|t| t.1 * t.1).sum();
    println!("Wet energy relative to dry: {:.2} dB", 10.0 * energy.log10());
    assert_eq!(first_sound(&out_l), Some(0));
    assert_eq!(first_sound(&out_r), Some(0));
    assert!(TAPS.iter().all(|t| t.0 >= 5.0), "reflections arrive after the 5 ms that the ear fuses with the dry");
}

// ---------------------------------------------------------------------------------------------
// 4. Felt low end: a second harmonic for a note that headphones play thin.
// ---------------------------------------------------------------------------------------------

/// Adds a second harmonic to the band below ~90 Hz (x + k x^2, then a 20 Hz high-pass for the DC).
/// The harmonic gives the ear the note's pitch when the fundamental is too low for the headphone.
pub struct LowHarmonic {
    band_hp: Biquad,
    band_lp: Biquad,
    dc_hp: Biquad,
    k: f32,
}

impl LowHarmonic {
    pub fn new(k: f32) -> Self {
        Self {
            band_hp: Biquad::new(Coeffs::highpass(SR, 35.0, 0.7)),
            band_lp: Biquad::new(Coeffs::lowpass(SR, 90.0, 0.7)),
            dc_hp: Biquad::new(Coeffs::highpass(SR, 20.0, 0.7)),
            k,
        }
    }

    pub fn process(&mut self, x: f32) -> f32 {
        let band = self.band_lp.process(self.band_hp.process(x));
        let shaped = band + self.k * band * band;
        let mixed = x + self.dc_hp.process(shaped - band);
        mixed
    }
}

#[test]
fn felt_low_end_second_harmonic() {
    println!("\nLow harmonic (35 to 90 Hz band, x + k x^2, 20 Hz high-pass). Input: 41 Hz sine, amp 0.5.");
    println!("k    | 41 Hz (dB) | 82 Hz (dB) | 82 vs 41 (dB) | first sound");
    let src = sine(41.0, 0.5);
    for k in [0.0f32, 0.1, 0.3, 0.6] {
        let mut h = LowHarmonic::new(k);
        let out: Vec<f32> = src.iter().map(|&x| h.process(x)).collect();
        let f1 = tone_db(measured(&out), 41.0);
        let f2 = tone_db(measured(&out), 82.0);
        println!("{k:<4} | {f1:>10.2} | {f2:>10.2} | {:>13.2}", f2 - f1);
    }
    // Zero latency, checked on an impulse (a sine starts at 0, so its first sound is not sample 0).
    let mut impulse = vec![0.0f32; 4_800];
    impulse[0] = 1.0;
    let mut h = LowHarmonic::new(0.3);
    let out: Vec<f32> = impulse.iter().map(|&x| h.process(x)).collect();
    println!("Impulse first sound at sample {:?} (0 is zero latency)", first_sound(&out));
    assert_eq!(first_sound(&out), Some(0), "zero latency");
    // The fundamental moves by less than 0.5 dB at k = 0.3, so the note keeps its level.
    let mut h = LowHarmonic::new(0.3);
    let out: Vec<f32> = src.iter().map(|&x| h.process(x)).collect();
    let mut base = LowHarmonic::new(0.0);
    let plain: Vec<f32> = src.iter().map(|&x| base.process(x)).collect();
    assert!((tone_db(measured(&out), 41.0) - tone_db(measured(&plain), 41.0)).abs() < 0.5);
}
