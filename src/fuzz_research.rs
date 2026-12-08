//! Test-only fuzz research (ADR 0036). Not wired into the plugin: two prototypes, measured
//! against the current `Fuzz` on synthetic bass notes.
//!
//! - `FaceBias`: a Fuzz Face-style single stage whose operating point follows its own output,
//!   like the charge on the coupling capacitor, so a loud note shifts the bias and a decaying
//!   note lets it relax.
//! - `Cascade`: a Big Muff-style two-stage clipper with a bass-keeping interstage high-pass.
//!
//! Both reuse the baseline's clipper antiderivative, its 8 Hz DC block and its 8 kHz tone
//! low-pass, and the same output level, so the numbers compare like with like.

use crate::analogue::{ln_cosh, Adaa};
use crate::dsp::{Biquad, Coeffs};
use crate::effects::{fuzz_antiderivative, fuzz_curve, Fuzz, FuzzSettings};
use std::f64::consts::TAU;

const SR: f32 = 48_000.0;
/// The baseline's output level (`db_to_gain(0) * 0.6`), used by every prototype too.
const OUT_LEVEL: f32 = 0.6;

// ---------------------------------------------------------------- prototype A

/// A Fuzz Face-style stage with a drifting bias. `bias_k` is how far the mean rectified output
/// pushes the operating point; `rise_s` and `fall_s` are the charge and recharge times.
pub struct FaceBias {
    gain: f32,
    bias_k: f32,
    rise: f32,
    fall: f32,
    charge: f32,
    dc: Biquad,
    tone: Biquad,
    adaa: Adaa,
}

impl FaceBias {
    pub fn new(gain: f32, bias_k: f32, rise_s: f32, fall_s: f32) -> Self {
        Self {
            gain,
            bias_k,
            rise: 1.0 - (-1.0 / (rise_s * SR)).exp(),
            fall: 1.0 - (-1.0 / (fall_s * SR)).exp(),
            charge: 0.0,
            dc: Biquad::new(Coeffs::highpass(SR, 8.0, 0.707)),
            tone: Biquad::new(Coeffs::lowpass(SR, 8_000.0, 0.707)),
            adaa: Adaa::default(),
        }
    }

    pub fn process(&mut self, x: f32) -> f32 {
        let u = x * self.gain - self.bias_k * self.charge;
        let y = self.adaa.process(u, fuzz_curve, fuzz_antiderivative);
        let r = y.abs();
        let c = if r > self.charge { self.rise } else { self.fall };
        self.charge += (r - self.charge) * c;
        self.tone.process(self.dc.process(y)) * OUT_LEVEL
    }
}

// ---------------------------------------------------------------- prototype B

fn sym(x: f32) -> f32 {
    (1.6 * x).tanh()
}

fn sym_anti(x: f32) -> f32 {
    ln_cosh(1.6 * x) / 1.6
}

/// Two symmetric clipping stages with an interstage high-pass at 25 Hz, so the fundamental of
/// a low E passes both stages and only the harmonics are clipped.
pub struct Cascade {
    g1: f32,
    g2: f32,
    a1: Adaa,
    a2: Adaa,
    hp1: Biquad,
    dc: Biquad,
    tone: Biquad,
}

impl Cascade {
    pub fn new(g1: f32, g2: f32) -> Self {
        Self {
            g1,
            g2,
            a1: Adaa::default(),
            a2: Adaa::default(),
            hp1: Biquad::new(Coeffs::highpass(SR, 25.0, 0.707)),
            dc: Biquad::new(Coeffs::highpass(SR, 8.0, 0.707)),
            tone: Biquad::new(Coeffs::lowpass(SR, 8_000.0, 0.707)),
        }
    }

    pub fn process(&mut self, x: f32) -> f32 {
        let a = self.hp1.process(self.a1.process(x * self.g1, sym, sym_anti));
        let b = self.a2.process(a * self.g2, sym, sym_anti);
        self.tone.process(self.dc.process(b)) * OUT_LEVEL
    }
}

// ---------------------------------------------------------------- baseline and runners

#[derive(Clone, Copy, Debug)]
pub enum Variant {
    Baseline,
    Face,
    FaceSmall,
    Cascade,
}

pub const VARIANTS: [(Variant, &str); 4] = [
    (Variant::Baseline, "baseline"),
    (Variant::Face, "face_bias"),
    (Variant::FaceSmall, "face_bias_small"),
    (Variant::Cascade, "cascade"),
];

/// A per-sample processor for one variant at fuzz = 1, tone = 1, blend = 0 (the setting the
/// ADR 0025 aliasing numbers were taken at).
pub fn make(v: Variant) -> Box<dyn FnMut(f32) -> f32> {
    match v {
        Variant::Baseline => {
            let mut fz = Fuzz::new(SR);
            fz.set(&FuzzSettings { on: true, fuzz: 1.0, tone: 1.0, blend: 0.0, level_db: 0.0 });
            Box::new(move |x| {
                let mut frame = [x, 0.0];
                fz.process(&mut frame, 1);
                frame[0]
            })
        }
        // Gains tuned so the stage's total gain is near the baseline's fuzz = 1 gain (300).
        Variant::Face => {
            let mut p = FaceBias::new(300.0, 0.5, 0.005, 0.25);
            Box::new(move |x| p.process(x))
        }
        Variant::FaceSmall => {
            let mut p = FaceBias::new(300.0, 0.15, 0.005, 0.25);
            Box::new(move |x| p.process(x))
        }
        Variant::Cascade => {
            let mut p = Cascade::new(12.0, 25.0);
            Box::new(move |x| p.process(x))
        }
    }
}

fn run(v: Variant, n: usize, input: impl Fn(usize) -> f32) -> Vec<f32> {
    let mut p = make(v);
    (0..n).map(|i| p(input(i))).collect()
}

fn sine(i: usize, hz: f64, amp: f32) -> f32 {
    (amp as f64 * (TAU * hz * i as f64 / SR as f64).sin()) as f32
}

// ---------------------------------------------------------------- measurement

/// Amplitude of a sine at `hz` in `x`, from a Hann-windowed DFT at that frequency; calibrated
/// so a sine of amplitude A reads A.
pub fn amp_at(x: &[f32], hz: f64) -> f64 {
    let n = x.len();
    let w = TAU * hz / SR as f64;
    let (mut re, mut im, mut wsum) = (0.0f64, 0.0f64, 0.0f64);
    for (i, &v) in x.iter().enumerate() {
        let h = 0.5 - 0.5 * (TAU * i as f64 / (n as f64 - 1.0)).cos();
        let (s, c) = (w * i as f64).sin_cos();
        re += v as f64 * h * c;
        im += v as f64 * h * s;
        wsum += h;
    }
    2.0 * (re * re + im * im).sqrt() / wsum
}

pub fn db(a: f64) -> f64 {
    20.0 * a.max(1e-12).log10()
}

/// Harmonic amplitudes 1..=count of a note at `f0`, in dB relative to the fundamental, and the
/// fundamental's absolute amplitude.
pub fn harmonics(x: &[f32], f0: f64, count: usize) -> (f64, Vec<f64>) {
    let amps: Vec<f64> = (1..=count).map(|k| amp_at(x, f0 * k as f64)).collect();
    let fund = amps[0];
    (fund, amps.iter().map(|&a| db(a) - db(fund)).collect())
}

const WARM: usize = 14_400; // 0.3 s, enough for the fuzz's fade-in.

/// Output fundamental level (dB re 1), harmonics 2..=8 (dB re fundamental) for a sine at each level.
pub fn level_sweep(v: Variant) -> Vec<(f32, f64, Vec<f64>)> {
    [0.02f32, 0.1, 0.4]
        .iter()
        .map(|&a| {
            let out = run(v, WARM + 48_000, |i| sine(i, 41.2, a));
            let (fund, h) = harmonics(&out[WARM..], 41.2, 8);
            (a, db(fund), h)
        })
        .collect()
}

/// Per 0.25 s window of a plucked low E (decay 0.6 s): output fundamental (dB), the harmonic
/// power 2..=8 relative to the fundamental (dB), and the share of that power in even harmonics.
pub fn pluck_windows(v: Variant) -> Vec<(f64, f64, f64)> {
    let pluck = |i: usize| {
        let t = i as f64 / SR as f64;
        (0.3 * (-t / 0.6).exp() * (TAU * 41.2 * t).sin()) as f32
    };
    let out = run(v, 2 * 48_000, pluck);
    out.chunks(12_000)
        .skip(1)
        .map(|w| {
            let (fund, h) = harmonics(w, 41.2, 8);
            let pows: Vec<f64> = h.iter().map(|&db_rel| 10f64.powf(db_rel / 10.0)).collect();
            let harm_sum: f64 = pows[1..].iter().sum();
            let even: f64 = [1usize, 3, 5, 7].iter().map(|&i| pows[i]).sum();
            (db(fund), 10.0 * harm_sum.log10(), even / harm_sum)
        })
        .collect()
}

/// Intermodulation of a fifth (41.2 and 61.8 Hz, 0.15 each): level of the difference, the sum,
/// and two second harmonics, in dB relative to the two fundamentals' output.
pub fn fifth_intermod(v: Variant) -> Vec<(f64, f64)> {
    let out = run(v, WARM + 96_000, |i| sine(i, 41.2, 0.15) + sine(i, 61.8, 0.15));
    let x = &out[WARM..];
    let fund = amp_at(x, 41.2) + amp_at(x, 61.8);
    [20.6, 103.0, 82.4, 123.6]
        .iter()
        .map(|&f| (f, db(amp_at(x, f)) - db(fund)))
        .collect()
}

/// dBc of the 4th harmonic of a 7.3 kHz sine that folds back to 18.8 kHz (ADR 0025's test).
pub fn folded_fourth_dbc(v: Variant) -> f64 {
    folded_dbc(v, 18_800.0)
}

/// dBc of whatever lands at `at_hz` from a 7.3 kHz sine, relative to the 7.3 kHz fundamental.
/// 18.8 kHz is the folded 4th harmonic, 11.5 kHz the folded 5th, 26.1 kHz the folded 3rd.
pub fn folded_dbc(v: Variant, at_hz: f64) -> f64 {
    let out = run(v, WARM + 48_000, |i| sine(i, 7_300.0, 0.3));
    let x = &out[WARM..];
    db(amp_at(x, at_hz)) - db(amp_at(x, 7_300.0))
}

// ---------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    fn name(v: Variant) -> &'static str {
        VARIANTS.iter().find(|(x, _)| std::mem::discriminant(x) == std::mem::discriminant(&v)).unwrap().1
    }

    #[test]
    fn prototypes_stay_bounded_and_finite() {
        for v in [Variant::Face, Variant::FaceSmall, Variant::Cascade] {
            let out = run(v, 48_000, |i| sine(i, 41.2, 1.0));
            assert!(out.iter().all(|s| s.is_finite() && s.abs() < 2.0), "{}", name(v));
        }
    }

    #[test]
    fn prototypes_do_not_alias_more_than_the_baseline() {
        let base = folded_fourth_dbc(Variant::Baseline);
        // face_bias and face_bias_small are reported, not asserted: a drifting bias makes even
        // harmonics, which fold back to 18.8 kHz, so they fail this bar as built (see the ADR).
        for v in [Variant::Cascade] {
            let folded = folded_fourth_dbc(v);
            // ADR 0025 requires the aliasing to stay at least as low as the baseline's.
            assert!(folded <= base + 1.0, "{}: {folded:.1} dBc vs baseline {base:.1} dBc", name(v));
        }
    }

    /// Prints every measurement for the ADR. Run with `cargo test --lib fuzz_research -- --nocapture --ignored`.
    #[test]
    #[ignore]
    fn print_measurements() {
        for (v, label) in VARIANTS {
            eprintln!("== {label}");
            for (a, fund, h) in level_sweep(v) {
                let hs: Vec<String> = h[1..].iter().map(|x| format!("{x:.0}")).collect();
                eprintln!("  level {a:>4}: out fund {fund:>6.1} dB; H2..H8 rel {}", hs.join(" "));
            }
            for (i, (db_fund, sum, even)) in pluck_windows(v).into_iter().enumerate() {
                eprintln!("  pluck {:.2}s: fund {db_fund:>6.1} dB; harm {sum:>6.1} dB; even {even:.2}", 0.25 * (i + 1) as f64);
            }
            let im: Vec<String> = fifth_intermod(v).iter().map(|(f, d)| format!("{f}Hz {d:.2}")).collect();
            eprintln!("  fifth IM rel: {}", im.join(", "));
            eprintln!(
                "  folded 3rd (26.1k) {:.1}, 4th (18.8k) {:.1}, 5th (11.5k) {:.1} dBc",
                folded_dbc(v, 26_100.0),
                folded_dbc(v, 18_800.0),
                folded_dbc(v, 11_500.0)
            );
        }
    }

    /// Writes before/after renders (16-bit mono WAV) to the folder in FUZZ_RENDER_DIR.
    #[test]
    #[ignore]
    fn render_wavs() {
        let Ok(dir) = std::env::var("FUZZ_RENDER_DIR") else { return };
        for (v, label) in VARIANTS {
            let pluck = run(v, 3 * 48_000, |i| {
                let t = i as f64 / SR as f64;
                (0.3 * (-t / 0.6).exp() * (TAU * 41.2 * t).sin()) as f32
            });
            write_wav(&format!("{dir}/pluck_{label}.wav"), &pluck).unwrap();
            let fifth = run(v, 3 * 48_000, |i| sine(i, 41.2, 0.15) + sine(i, 61.8, 0.15));
            write_wav(&format!("{dir}/fifth_{label}.wav"), &fifth).unwrap();
            let levels = run(v, 3 * 48_000, |i| sine(i, 41.2, [0.02f32, 0.1, 0.4][i / 48_000]));
            write_wav(&format!("{dir}/levels_{label}.wav"), &levels).unwrap();
        }
    }

    fn write_wav(path: &str, x: &[f32]) -> std::io::Result<()> {
        use std::io::Write;
        let data_len = (x.len() * 2) as u32;
        let mut f = std::fs::File::create(path)?;
        f.write_all(b"RIFF")?;
        f.write_all(&(36 + data_len).to_le_bytes())?;
        f.write_all(b"WAVEfmt ")?;
        f.write_all(&16u32.to_le_bytes())?;
        f.write_all(&1u16.to_le_bytes())?; // PCM
        f.write_all(&1u16.to_le_bytes())?; // mono
        f.write_all(&48_000u32.to_le_bytes())?;
        f.write_all(&96_000u32.to_le_bytes())?;
        f.write_all(&2u16.to_le_bytes())?;
        f.write_all(&16u16.to_le_bytes())?;
        f.write_all(b"data")?;
        f.write_all(&data_len.to_le_bytes())?;
        for &s in x {
            let v = (s.clamp(-1.0, 1.0) * 32_767.0) as i16;
            f.write_all(&v.to_le_bytes())?;
        }
        Ok(())
    }
}
