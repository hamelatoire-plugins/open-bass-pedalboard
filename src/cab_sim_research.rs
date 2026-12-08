//! Research prototype for a built-in bass cabinet with no IR file (ADR 0040). Test-only: nothing
//! here is wired into the plugin, and the Cab IR pedal in `amp.rs` is unchanged.
//!
//! A cabinet is written as a **target**: the enclosure's low end, the cone's peak and roll-off,
//! and the microphone. Three ways of realising the target are compared, against the target
//! itself and against the cost of each:
//!
//! - **A, parametric IIR:** the target as a cascade of biquads (the same `Biquad` the plugin uses).
//! - **B, minimum-phase FIR:** the target's magnitude turned into a short FIR with the cepstral
//!   method, so it has the least delay a filter with that magnitude can have.
//! - **C, hybrid:** the enclosure as biquads (the part that needs long memory at 40 Hz) and the
//!   speaker and mic as a short minimum-phase FIR.
//!
//! The targets are design values written from ADR 0040's notes, not fitted to a measured cabinet,
//! so the checks say how well each realisation matches its target and what it costs. They do not
//! say how close a target is to a real speaker: that needs a measured sweep (ADR 0040, Next steps).
//!
//! Run the checks with `cargo test --lib cab_sim_research`. Run the timing with
//! `cargo test --release --lib cab_sim_research -- --ignored --nocapture`. Set `CAB_RESEARCH_DIR`
//! and run `render_di_bass_notes` to write the renders there.

use crate::dsp::{Biquad, Coeffs};
use crate::pedals::DRIVE_CAB_HZ;
use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::f32::consts::{LN_10, TAU};
use std::sync::Arc;

const SR: f32 = 48_000.0;
/// The FFT size for the cepstral design: long enough that the log-magnitude grid is 5.9 Hz wide.
const DESIGN_N: usize = 8192;

// ------------------------------------------------------------------------- Targets

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cab {
    C8x10,
    C4x10,
    C1x15,
    C2x12,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Enclosure {
    Ported,
    Sealed,
}

/// Where the mic is: on the cone's axis or off it, and near the grille or far from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mic {
    pub off_axis: bool,
    pub near: bool,
}

pub const ON_AXIS_NEAR: Mic = Mic { off_axis: false, near: true };

/// The design values for each cabinet. The 1.2 times tuning port bump and the Q of the peak are
/// design guesses, not measured. The ported -3 dB point and the sealed corner are the
/// enclosure's; the cone peak and top roll-off are the speaker's.
struct Spec {
    ported_hz: f32,
    sealed_hz: f32,
    cone_hz: f32,
    cone_db: f32,
    cone_q: f32,
    top_hz: f32,
}

fn spec(cab: Cab) -> Spec {
    match cab {
        Cab::C8x10 => Spec { ported_hz: 40.0, sealed_hz: 60.0, cone_hz: 2_800.0, cone_db: 2.0, cone_q: 1.5, top_hz: 4_500.0 },
        Cab::C4x10 => Spec { ported_hz: 50.0, sealed_hz: 70.0, cone_hz: 3_500.0, cone_db: 3.0, cone_q: 1.5, top_hz: 5_500.0 },
        Cab::C1x15 => Spec { ported_hz: 45.0, sealed_hz: 60.0, cone_hz: 2_200.0, cone_db: 3.0, cone_q: 1.2, top_hz: 3_500.0 },
        Cab::C2x12 => Spec { ported_hz: 55.0, sealed_hz: 75.0, cone_hz: 2_500.0, cone_db: 2.0, cone_q: 1.5, top_hz: 4_500.0 },
    }
}

/// The enclosure's low end. Ported: a fourth-order Butterworth (Q 0.541 and 1.307) with its -3 dB
/// point at the tuning, then the port's bump, a +3 dB peak just above the tuning. Sealed: a
/// second-order high-pass at the sealed corner. The first two stages are the high-pass alone.
pub fn enclosure(cab: Cab, e: Enclosure) -> Vec<Coeffs> {
    let s = spec(cab);
    match e {
        Enclosure::Ported => vec![
            Coeffs::highpass(SR, s.ported_hz, 0.541),
            Coeffs::highpass(SR, s.ported_hz, 1.307),
            Coeffs::peaking(SR, s.ported_hz * 1.2, 1.5, 3.0),
        ],
        Enclosure::Sealed => vec![Coeffs::highpass(SR, s.sealed_hz, 0.707)],
    }
}

/// The speaker: the cone's peak (breakup) and the roll-off above it.
pub fn speaker(cab: Cab) -> Vec<Coeffs> {
    let s = spec(cab);
    vec![Coeffs::peaking(SR, s.cone_hz, s.cone_q, s.cone_db), Coeffs::lowpass(SR, s.top_hz, 0.707)]
}

/// The mic: off-axis rolls the top off; near adds the proximity bump below about 110 Hz.
pub fn mic(m: Mic) -> Vec<Coeffs> {
    let mut v = Vec::new();
    if m.off_axis {
        v.push(Coeffs::lowpass(SR, 3_000.0, 0.707));
    }
    if m.near {
        v.push(Coeffs::low_shelf(SR, 110.0, 4.0));
    }
    v
}

/// The whole target: enclosure, speaker and mic.
pub fn target(cab: Cab, e: Enclosure, m: Mic) -> Vec<Coeffs> {
    let mut v = enclosure(cab, e);
    v.extend(speaker(cab));
    v.extend(mic(m));
    v
}

pub fn target_db(coeffs: &[Coeffs], f: f32) -> f32 {
    coeffs.iter().map(|c| c.magnitude_db(SR, f.max(1.0))).sum::<f32>().max(-120.0)
}

// ------------------------------------------------------------------------- Realisations

/// A FIR in a double buffer, so its window is contiguous: the newest sample is at `pos`.
pub struct Fir {
    h: Vec<f32>,
    buf: Vec<f32>,
    pos: usize,
}

impl Fir {
    pub fn new(h: Vec<f32>) -> Self {
        let n = h.len();
        Self { h, buf: vec![0.0; 2 * n], pos: 0 }
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let n = self.h.len();
        self.pos = if self.pos == 0 { n - 1 } else { self.pos - 1 };
        self.buf[self.pos] = x;
        self.buf[self.pos + n] = x;
        self.buf[self.pos..self.pos + n].iter().zip(&self.h).map(|(a, b)| a * b).sum()
    }
}

/// A realisation: a biquad cascade, then an optional FIR.
pub struct Realisation {
    pub name: String,
    pub target: Vec<Coeffs>,
    iir_coeffs: Vec<Coeffs>,
    iir: Vec<Biquad>,
    /// The FIR and its taps, kept for the response and the cost.
    pub fir: Option<Fir>,
}

impl Realisation {
    /// A: the whole target as biquads.
    pub fn iir(name: &str, target: Vec<Coeffs>) -> Self {
        Self::new(name, target.clone(), target, None)
    }

    /// B: the whole target as a minimum-phase FIR of `taps`.
    pub fn fir(name: &str, target: Vec<Coeffs>, taps: usize) -> Self {
        let h = min_phase_fir(&target, taps);
        Self::new(name, target, Vec::new(), Some(h))
    }

    /// C: `iir_part` as biquads, and `rest` (the other stages of `target`) as a FIR of `taps`.
    pub fn hybrid(name: &str, target: Vec<Coeffs>, iir_part: Vec<Coeffs>, rest: &[Coeffs], taps: usize) -> Self {
        let h = min_phase_fir(rest, taps);
        Self::new(name, target, iir_part, Some(h))
    }

    fn new(name: &str, target: Vec<Coeffs>, iir_coeffs: Vec<Coeffs>, fir: Option<Vec<f32>>) -> Self {
        let iir = iir_coeffs.iter().map(|c| Biquad::new(*c)).collect();
        Self { name: name.to_string(), target, iir_coeffs, iir, fir: fir.map(Fir::new) }
    }

    #[inline]
    pub fn process(&mut self, x: f32) -> f32 {
        let mut y = x;
        for s in self.iir.iter_mut() {
            y = s.process(y);
        }
        if let Some(f) = self.fir.as_mut() {
            y = f.process(y);
        }
        y
    }

    pub fn biquads(&self) -> usize {
        self.iir_coeffs.len()
    }

    pub fn taps(&self) -> usize {
        self.fir.as_ref().map_or(0, |f| f.h.len())
    }

    /// The realised gain at `f`, in dB: the biquads' gain plus the FIR's.
    pub fn response_db(&self, f_hz: f32) -> f32 {
        let f = f_hz;
        let iir: f32 = self.iir_coeffs.iter().map(|c| c.magnitude_db(SR, f.max(1.0))).sum();
        let fir = self.fir.as_ref().map_or(0.0, |f| fir_db(&f.h, f_hz));
        (iir + fir).max(-120.0)
    }
}

fn fir_db(h: &[f32], f: f32) -> f32 {
    let w = TAU * f / SR;
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for (n, &x) in h.iter().enumerate() {
        let p = (w * n as f32) as f64;
        re += x as f64 * p.cos();
        im -= x as f64 * p.sin();
    }
    (20.0 * (re * re + im * im).sqrt().max(1e-12).log10()) as f32
}

/// The minimum-phase FIR with the target's magnitude, by the cepstral method: take the log of the
/// magnitude on a DESIGN_N grid, fold its real cepstrum onto positive quefrencies, exponentiate
/// back, and keep `taps` samples with the last quarter tapered to zero.
pub fn min_phase_fir(target: &[Coeffs], taps: usize) -> Vec<f32> {
    let m = DESIGN_N;
    let mut planner = RealFftPlanner::<f32>::new();
    let fwd: Arc<dyn RealToComplex<f32>> = planner.plan_fft_forward(m);
    let inv: Arc<dyn ComplexToReal<f32>> = planner.plan_fft_inverse(m);

    let mut logmag = vec![0.0f32; m];
    for k in 0..=m / 2 {
        let f = k as f32 * SR / m as f32;
        let ln = target_db(target, f) * LN_10 / 20.0;
        logmag[k] = ln;
        if k > 0 && k < m / 2 {
            logmag[m - k] = ln;
        }
    }
    // The log-magnitude is real and symmetric, so its transform is real: the cepstrum.
    let mut spec = fwd.make_output_vec();
    fwd.process(&mut logmag, &mut spec).unwrap();
    let c: Vec<f32> = spec.iter().map(|z| z.re / m as f32).collect();

    let mut folded = vec![0.0f32; m];
    folded[0] = c[0];
    for n in 1..m / 2 {
        folded[n] = 2.0 * c[n];
    }
    folded[m / 2] = c[m / 2];
    fwd.process(&mut folded, &mut spec).unwrap();

    let mut h_spec: Vec<Complex<f32>> = spec
        .iter()
        .map(|z| {
            let g = z.re.exp();
            Complex::new(g * z.im.cos(), g * z.im.sin())
        })
        .collect();
    h_spec[0].im = 0.0;
    h_spec[m / 2].im = 0.0;
    let mut h = inv.make_output_vec();
    inv.process(&mut h_spec, &mut h).unwrap();

    let taper_from = taps * 3 / 4;
    (0..taps)
        .map(|n| {
            let w = if n < taper_from {
                1.0
            } else {
                0.5 * (1.0 + (std::f32::consts::PI * (n - taper_from) as f32 / (taps - taper_from) as f32).cos())
            };
            h[n] / m as f32 * w
        })
        .collect()
}

// ------------------------------------------------------------------------- Measurements

/// The grid the report prints and the error is taken over.
pub const GRID: [f32; 14] = [30.0, 40.0, 50.0, 60.0, 80.0, 100.0, 150.0, 200.0, 400.0, 800.0, 1600.0, 3200.0, 5000.0, 8000.0];

/// Max and RMS error in dB between a realisation and its target, over 40 Hz to 5 kHz.
pub fn band_error(r: &Realisation) -> (f32, f32) {
    let errs: Vec<f32> = GRID
        .iter()
        .filter(|&&f| (40.0..=5_000.0).contains(&f))
        .map(|&f| (r.response_db(f) - target_db(&r.target, f)).abs())
        .collect();
    let max = errs.iter().cloned().fold(0.0, f32::max);
    let rms = (errs.iter().map(|e| e * e).sum::<f32>() / errs.len() as f32).sqrt();
    (max, rms)
}

/// Steady-state gain of a realisation at `f`, in dB, measured by running a sine through it and
/// correlating the settled output with the sine (not by the analytic formula).
pub fn measured_db(r: &mut Realisation, f: f32) -> f32 {
    let settle = (SR * 0.5) as usize;
    let window = (SR * 1.0) as usize;
    let (mut re, mut im) = (0.0f64, 0.0f64);
    for n in 0..settle + window {
        let x = (TAU * f * n as f32 / SR).sin();
        let y = r.process(x);
        if n >= settle {
            let p = (TAU * f * n as f32 / SR) as f64;
            re += y as f64 * p.cos();
            im += y as f64 * p.sin();
        }
    }
    let amp = 2.0 * (re * re + im * im).sqrt() / window as f64;
    (20.0 * amp.max(1e-12).log10()) as f32
}

/// Impulse response: the index of the largest sample and of the first one above -60 dB of it.
pub fn impulse_timing(r: &mut Realisation) -> (usize, usize) {
    let y: Vec<f32> = (0..8192).map(|n| r.process(if n == 0 { 1.0 } else { 0.0 })).collect();
    let peak = y.iter().enumerate().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).map_or(0, |(i, _)| i);
    let peak_abs = y[peak].abs();
    let first = y.iter().position(|v| v.abs() > peak_abs * 1e-3).unwrap_or(0);
    (peak, first)
}

// ------------------------------------------------------------------------- Renders

/// A DI bass note: an E1 (41.2 Hz) pluck with 16 harmonics, a 2 ms attack, and a decay that is
/// quicker up the harmonics, as a bass string plays. Peak 0.5.
pub fn di_bass_note(seconds: f32) -> Vec<f32> {
    let f0 = 41.2f32;
    let n = (seconds * SR) as usize;
    let mut y: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / SR;
            let mut v = 0.0;
            for h in 1..=16 {
                let fh = f0 * h as f32;
                if fh > 0.45 * SR {
                    break;
                }
                let a = 1.0 / (h as f32).powf(1.1);
                let d = (-(0.8 + 0.5 * h as f32) * t).exp();
                v += a * d * (TAU * fh * t).sin();
            }
            v * (t / 0.002).min(1.0)
        })
        .collect();
    let peak = y.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    for v in y.iter_mut() {
        *v *= 0.5 / peak;
    }
    y
}

/// The target without its enclosure: the speaker and the mic.
pub fn rest_of(cab: Cab, m: Mic) -> Vec<Coeffs> {
    let mut v = speaker(cab);
    v.extend(mic(m));
    v
}

/// The realisations the report compares, all of the same target.
pub fn candidates(cab: Cab, e: Enclosure, m: Mic) -> Vec<Realisation> {
    let t = target(cab, e, m);
    vec![
        Realisation::iir("A  IIR biquads", t.clone()),
        Realisation::fir("B  min-phase FIR 512", t.clone(), 512),
        Realisation::fir("B2 min-phase FIR 2048", t.clone(), 2048),
        Realisation::hybrid("C  hybrid: box IIR + FIR 256", t.clone(), enclosure(cab, e), &rest_of(cab, m), 256),
    ]
}

// ------------------------------------------------------------------------- Checks

#[test]
fn enclosure_corners_are_where_the_notes_say() {
    // The -3 dB point of a Butterworth is the cutoff, so each enclosure must read -3 dB there.
    for cab in [Cab::C8x10, Cab::C4x10, Cab::C1x15, Cab::C2x12] {
        let s = spec(cab);
        let ported = target_db(&enclosure(cab, Enclosure::Ported)[..2], s.ported_hz);
        let sealed = target_db(&enclosure(cab, Enclosure::Sealed), s.sealed_hz);
        assert!((ported + 3.0).abs() < 0.1, "{cab:?} ported at its -3 dB point: {ported}");
        assert!((sealed + 3.0).abs() < 0.1, "{cab:?} sealed at its -3 dB point: {sealed}");
    }
}

#[test]
fn biquad_cascade_matches_its_formula() {
    // The harness's own check: a sine through the biquads reads the same gain as the formula.
    let mut r = Realisation::iir("check", target(Cab::C4x10, Enclosure::Ported, ON_AXIS_NEAR));
    for f in [40.0, 55.0, 100.0, 1_000.0, 3_500.0] {
        let measured = measured_db(&mut r, f);
        let formula = r.response_db(f);
        assert!((measured - formula).abs() < 0.05, "{f} Hz: measured {measured}, formula {formula}");
    }
}

#[test]
fn realisations_have_no_latency() {
    // Every output sample depends only on the input so far, and the first output sample of an
    // impulse is already non-zero, so the peak is at most a few samples in. Nothing is reported
    // to the host: the latency stays zero, as ADR 0003 requires.
    let t = target(Cab::C4x10, Enclosure::Ported, ON_AXIS_NEAR);
    for mut r in [Realisation::iir("A", t.clone()), Realisation::fir("B", t.clone(), 512), Realisation::hybrid("C", t.clone(), enclosure(Cab::C4x10, Enclosure::Ported), &rest_of(Cab::C4x10, ON_AXIS_NEAR), 256)] {
        let (peak, first) = impulse_timing(&mut r);
        assert_eq!(first, 0, "{}: the first sample is not the first output", r.name);
        assert!(peak < 512, "{}: the peak is {peak} samples in", r.name);
    }
}

#[test]
fn realisations_match_their_targets_across_the_bass_and_mids() {
    // Reported: the max and RMS error in dB over 40 Hz to 5 kHz for every cabinet and mic.
    let mut worst_iir = 0.0f32;
    let mut worst_hybrid = 0.0f32;
    let mut worst_fir2048 = 0.0f32;
    for cab in [Cab::C8x10, Cab::C4x10, Cab::C1x15, Cab::C2x12] {
        for e in [Enclosure::Ported, Enclosure::Sealed] {
            for m in [ON_AXIS_NEAR, Mic { off_axis: true, near: false }] {
                for r in candidates(cab, e, m) {
                    let (max, rms) = band_error(&r);
                    if r.name.starts_with("A ") {
                        worst_iir = worst_iir.max(max);
                    }
                    if r.name.starts_with("C") {
                        worst_hybrid = worst_hybrid.max(max);
                    }
                    if r.name.starts_with("B2") {
                        worst_fir2048 = worst_fir2048.max(max);
                    }
                    println!("{cab:?} {e:?} off_axis={} near={}  {:<34} max {max:5.2} dB  rms {rms:5.2} dB", m.off_axis, m.near, r.name);
                }
            }
        }
    }
    assert!(worst_iir < 0.05, "IIR worst max error {worst_iir} dB");
    assert!(worst_hybrid < 1.0, "hybrid worst max error {worst_hybrid} dB");
    assert!(worst_fir2048 < 1.0, "FIR 2048 worst max error {worst_fir2048} dB");
}

#[test]
fn print_responses_and_costs() {
    // The report table: each realisation's gain on the grid, and the baseline the board has today.
    println!("\nfreq Hz     {}", GRID.iter().map(|f| format!("{f:>7.0}")).collect::<String>());
    println!("no cab      {}", GRID.iter().map(|_| format!("{:>7.1}", 0.0)).collect::<String>());
    let drive: Vec<Coeffs> = vec![Coeffs::lowpass(SR, DRIVE_CAB_HZ, 0.707)];
    println!("drive LPF   {}", GRID.iter().map(|&f| format!("{:>7.1}", target_db(&drive, f))).collect::<String>());
    for cab in [Cab::C8x10, Cab::C4x10, Cab::C1x15, Cab::C2x12] {
        let t = target(cab, Enclosure::Ported, ON_AXIS_NEAR);
        println!("{:<11} {}", format!("{cab:?} P"), GRID.iter().map(|&f| format!("{:>7.1}", target_db(&t, f))).collect::<String>());
    }
    let sealed = target(Cab::C4x10, Enclosure::Sealed, ON_AXIS_NEAR);
    println!("4x10 sealed {}", GRID.iter().map(|&f| format!("{:>7.1}", target_db(&sealed, f))).collect::<String>());
    for m in [Mic { off_axis: false, near: false }, Mic { off_axis: true, near: false }, Mic { off_axis: true, near: true }] {
        let t = target(Cab::C4x10, Enclosure::Ported, m);
        let name = format!("4x10 P {}{}", if m.off_axis { "off" } else { "on" }, if m.near { " near" } else { " far" });
        println!("{:<11} {}", name, GRID.iter().map(|&f| format!("{:>7.1}", target_db(&t, f))).collect::<String>());
    }
    for r in candidates(Cab::C4x10, Enclosure::Ported, ON_AXIS_NEAR) {
        println!("{:<11} {}", r.name.chars().take(11).collect::<String>(), GRID.iter().map(|&f| format!("{:>7.1}", r.response_db(f))).collect::<String>());
    }
    println!("\nimpulse timing (peak sample, first sample) and cost, 4x10 ported, on-axis near:");
    for mut r in candidates(Cab::C4x10, Enclosure::Ported, ON_AXIS_NEAR) {
        let (peak, first) = impulse_timing(&mut r);
        println!("{:<30} biquads {} taps {:>5}  peak {:>4} ({:.2} ms)  first {}", r.name, r.biquads(), r.taps(), peak, peak as f32 * 1000.0 / SR, first);
    }
}

#[test]
#[ignore = "timing: run in release with --ignored --nocapture"]
fn cpu_cost() {
    // Ten seconds of audio through each realisation, as a fraction of real time at 48 kHz.
    let input = di_bass_note(10.0);
    for mut r in candidates(Cab::C4x10, Enclosure::Ported, ON_AXIS_NEAR) {
        let t0 = std::time::Instant::now();
        let mut acc = 0.0f32;
        for &x in &input {
            acc += std::hint::black_box(r.process(x));
        }
        let secs = t0.elapsed().as_secs_f64();
        std::hint::black_box(acc);
        println!("{:<30} {:>7.3} s for 10 s of audio = {:>6.2} % of one core", r.name, secs, secs / 10.0 * 100.0);
    }
}

#[test]
#[ignore = "writes WAV files: set CAB_RESEARCH_DIR and run with --ignored --nocapture"]
fn render_di_bass_notes() {
    let Ok(dir) = std::env::var("CAB_RESEARCH_DIR") else {
        println!("set CAB_RESEARCH_DIR to write the renders");
        return;
    };
    let di = di_bass_note(3.0);
    let write = |name: &str, samples: &[f32]| {
        let peak = samples.iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1e-9);
        let spec = hound::WavSpec { channels: 1, sample_rate: SR as u32, bits_per_sample: 32, sample_format: hound::SampleFormat::Float };
        let mut w = hound::WavWriter::create(format!("{dir}/{name}.wav"), spec).unwrap();
        for &v in samples {
            // Each render is normalised to a peak of 0.5, so the levels compare by ear.
            w.write_sample(v / peak * 0.5).unwrap();
        }
        w.finalize().unwrap();
    };
    write("00-di", &di);
    let cases = [
        ("01-8x10-ported-near", Cab::C8x10, Enclosure::Ported, ON_AXIS_NEAR),
        ("02-4x10-ported-near", Cab::C4x10, Enclosure::Ported, ON_AXIS_NEAR),
        ("03-4x10-sealed-near", Cab::C4x10, Enclosure::Sealed, ON_AXIS_NEAR),
        ("04-1x15-ported-near", Cab::C1x15, Enclosure::Ported, ON_AXIS_NEAR),
        ("05-2x12-sealed-near", Cab::C2x12, Enclosure::Sealed, ON_AXIS_NEAR),
        ("06-4x10-ported-off-axis-far", Cab::C4x10, Enclosure::Ported, Mic { off_axis: true, near: false }),
    ];
    for (name, cab, e, m) in cases {
        for mut r in candidates(cab, e, m).into_iter().take(1) {
            let y: Vec<f32> = di.iter().map(|&x| r.process(x)).collect();
            write(name, &y);
        }
    }
    // The FIR and hybrid renders of the 4x10 ported on-axis, to hear the realisation error.
    for mut r in candidates(Cab::C4x10, Enclosure::Ported, ON_AXIS_NEAR).into_iter().skip(1) {
        let y: Vec<f32> = di.iter().map(|&x| r.process(x)).collect();
        let tag = r.name.split_whitespace().next().unwrap().to_lowercase();
        write(&format!("07-4x10-ported-near-{tag}"), &y);
    }
    println!("wrote renders to {dir}");
}
