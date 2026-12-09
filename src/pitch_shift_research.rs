//! Test-only research for ADR 0057: a pitch shifter and harmonizer for bass. Nothing here is built
//! into the plugin; it compares three methods on synthetic bass plucks, scored on pitch error
//! (the MPM detector, from `pitch.rs`) and on the share of energy outside the expected partials.
//!
//! Run with: `cargo test --release --lib pitch_shift_research -- --nocapture --test-threads=1`

use crate::pitch::PitchDetector;
use realfft::num_complex::Complex;
use realfft::RealFftPlanner;
use std::f32::consts::PI;
use std::time::Instant;

const FS: f32 = 48_000.0;

/// One bass note: eight harmonics at 1/k^1.2, each decaying faster than the one below. Not normalized.
fn bass_note(f0: f32, secs: f32) -> Vec<f32> {
    let n = (secs * FS) as usize;
    let mut out = vec![0.0f32; n];
    for k in 1..=8u32 {
        let f = f0 * k as f32;
        if f > 0.45 * FS {
            break;
        }
        let amp = 1.0 / (k as f32).powf(1.2);
        let decay = 0.5 + 0.5 * k as f32;
        for (i, o) in out.iter_mut().enumerate() {
            let t = i as f32 / FS;
            *o += amp * (2.0 * PI * f * t).sin() * (-decay * t).exp();
        }
    }
    out
}

/// A mix of (fundamental Hz, weight) notes, plus white noise (deterministic), peak-normalized to 0.5.
fn chord(notes: &[(f32, f32)], secs: f32, noise: f32) -> Vec<f32> {
    let n = (secs * FS) as usize;
    let mut out = vec![0.0f32; n];
    for &(f0, w) in notes {
        for (o, x) in out.iter_mut().zip(bass_note(f0, secs)) {
            *o += w * x;
        }
    }
    let mut seed = 1u32;
    for o in out.iter_mut() {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *o += noise * ((seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0);
    }
    let peak = out.iter().fold(0f32, |m, &x| m.max(x.abs()));
    for o in out.iter_mut() {
        *o *= 0.5 / peak;
    }
    out
}

fn hann(n: usize) -> Vec<f32> {
    (0..n).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / n as f32).cos()).collect()
}

fn wrap(p: f32) -> f32 {
    p - 2.0 * PI * (p / (2.0 * PI)).round()
}

fn sample_at(x: &[f32], pos: f32) -> f32 {
    if pos < 0.0 {
        return 0.0;
    }
    let i = pos.floor() as usize;
    if i + 1 >= x.len() {
        return 0.0;
    }
    let f = pos - i as f32;
    x[i] * (1.0 - f) + x[i + 1] * f
}

/// Time-domain granular shifter: Hann grains of `L` samples every `L/4`, each read at speed `r`.
/// Output is delayed by `L` (its nominal latency).
fn granular(x: &[f32], r: f32) -> Vec<f32> {
    const L: usize = 2048;
    let hop = L / 4;
    let n = x.len();
    let win = hann(L);
    let mut out = vec![0f32; n + L];
    let mut norm = vec![0f32; n + L];
    let mut g = 0usize;
    loop {
        let src = (g * hop) as f32;
        if src >= n as f32 {
            break;
        }
        let start = g * hop + L;
        for i in 0..L {
            let t = start + i;
            if t >= out.len() {
                break;
            }
            out[t] += win[i] * sample_at(x, src + i as f32 * r);
            norm[t] += win[i];
        }
        g += 1;
    }
    out.iter().zip(&norm).take(n).map(|(&o, &w)| if w > 1e-6 { o / w } else { 0.0 }).collect()
}

/// Phase vocoder pitch shifter (after Bernsee's smbPitchShift): frame `n`, hop `n/4`, bins moved by
/// `r` with phase accumulated at the new frequencies. No phase locking. Output keeps the input's length.
fn phase_vocoder(x: &[f32], r: f32, n: usize) -> Vec<f32> {
    let hop = n / 4;
    let half = n / 2;
    let len = x.len();
    let mut planner = RealFftPlanner::<f32>::new();
    let fwd = planner.plan_fft_forward(n);
    let inv = planner.plan_fft_inverse(n);
    let win = hann(n);
    let mut buf = fwd.make_input_vec();
    let mut spec = fwd.make_output_vec();
    let mut ibuf = inv.make_input_vec();
    let mut obuf = inv.make_output_vec();
    let mut out = vec![0f32; len + 2 * n];
    let mut norm = vec![0f32; len + 2 * n];
    let mut last_phase = vec![0f32; half + 1];
    let mut sum_phase = vec![0f32; half + 1];
    let expct = 2.0 * PI * hop as f32 / n as f32;
    let mut mag = vec![0f32; half + 1];
    let mut freq = vec![0f32; half + 1];
    let mut new_mag = vec![0f32; half + 1];
    let mut new_freq = vec![0f32; half + 1];
    // Padded coordinates: frame starting at `s` covers input samples s - n .. s.
    let mut s = 0usize;
    while s < len + n {
        for i in 0..n {
            let j = s + i;
            let v = if j >= n && j - n < len { x[j - n] } else { 0.0 };
            buf[i] = v * win[i];
        }
        fwd.process(&mut buf, &mut spec).unwrap();
        for k in 0..=half {
            let (re, im) = (spec[k].re, spec[k].im);
            mag[k] = (re * re + im * im).sqrt();
            let phase = im.atan2(re);
            let d = wrap(phase - last_phase[k] - k as f32 * expct);
            last_phase[k] = phase;
            freq[k] = k as f32 + d / expct;
        }
        new_mag.iter_mut().for_each(|v| *v = 0.0);
        new_freq.iter_mut().for_each(|v| *v = 0.0);
        for k in 0..=half {
            let j = (k as f32 * r).round() as usize;
            if j <= half {
                new_mag[j] += mag[k];
                new_freq[j] = freq[k] * r;
            }
        }
        for k in 0..=half {
            sum_phase[k] = wrap(sum_phase[k] + 2.0 * PI * new_freq[k] * hop as f32 / n as f32);
            ibuf[k] = Complex::from_polar(new_mag[k], sum_phase[k]);
        }
        ibuf[0].im = 0.0;
        ibuf[half].im = 0.0;
        inv.process(&mut ibuf, &mut obuf).unwrap();
        for i in 0..n {
            out[s + i] += obuf[i] / n as f32 * win[i];
            norm[s + i] += win[i] * win[i];
        }
        s += hop;
    }
    (0..len).map(|i| if norm[i + n] > 1e-6 { out[i + n] / norm[i + n] } else { 0.0 }).collect()
}

/// Tracker-guided TD-PSOLA. Analysis marks step by the period from `PitchDetector`, run on the
/// past `frame_size_for` samples only (causal). Each output mark, spaced by period / r, takes a
/// two-period Hann grain from the nearest analysis mark (no time stretch). Silent until the first
/// tracker frame has filled.
fn psola(x: &[f32], r: f32) -> Vec<f32> {
    let len = x.len();
    let fsz = PitchDetector::frame_size_for(FS);
    let mut det = PitchDetector::new(fsz, FS);
    let mut marks: Vec<(usize, usize)> = Vec::new();
    let mut period = FS / 55.0;
    let mut af = fsz as f32;
    while (af as usize) < len {
        let a = af.round() as usize;
        if let Some(p) = det.detect(&x[a - fsz..a]) {
            if p.clarity > 0.8 {
                period = FS / p.freq;
            }
        }
        marks.push((a, period.round() as usize));
        af += period;
    }
    if marks.is_empty() {
        return vec![0.0; len];
    }
    let mut out = vec![0f32; len];
    let mut norm = vec![0f32; len];
    let mut s = marks[0].0 as f32;
    let mut m = 0usize;
    while (s as usize) < len {
        while m + 1 < marks.len() && (marks[m + 1].0 as f32 - s).abs() < (marks[m].0 as f32 - s).abs() {
            m += 1;
        }
        let (aj, tj) = marks[m];
        let span = 2 * tj;
        let half = tj as isize;
        for i in 0..span {
            let o = s as isize - half + i as isize;
            let inp = aj as isize - half + i as isize;
            if o < 0 || o >= len as isize || inp < 0 || inp >= len as isize {
                continue;
            }
            let w = 0.5 - 0.5 * (2.0 * PI * i as f32 / span as f32).cos();
            out[o as usize] += w * x[inp as usize];
            norm[o as usize] += w;
        }
        s += tj as f32 / r;
    }
    out.iter().zip(&norm).map(|(&o, &w)| if w > 1e-6 { o / w } else { 0.0 }).collect()
}

/// MPM pitch of a 100 ms steady slice (0.3 s in), the same detector the tuner uses.
fn mpm_hz(y: &[f32]) -> Option<f32> {
    let fsz = PitchDetector::frame_size_for(FS);
    let start = (0.3 * FS) as usize;
    let mut det = PitchDetector::new(fsz, FS);
    det.detect(y.get(start..start + fsz)?).map(|p| p.freq)
}

/// Share of energy (percent) outside ±3 bins of the expected partials (1st to 8th) of each target,
/// over 20 Hz to 9 times the highest target. Measured on a 16384-point Hann window at 0.2 s.
fn residual_pct(y: &[f32], targets: &[f32]) -> f32 {
    const N: usize = 16384;
    let start = (0.2 * FS) as usize;
    let win = hann(N);
    let mut input: Vec<f32> = (0..N).map(|i| y.get(start + i).copied().unwrap_or(0.0) * win[i]).collect();
    let mut planner = RealFftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(N);
    let mut spec = fft.make_output_vec();
    fft.process(&mut input, &mut spec).unwrap();
    let power: Vec<f32> = spec.iter().map(|c| c.norm_sqr()).collect();
    let bin_hz = FS / N as f32;
    let max_t = targets.iter().cloned().fold(0.0, f32::max);
    let top = (9.0 * max_t).min(0.45 * FS);
    let lo = (20.0 / bin_hz) as usize;
    let hi = ((top / bin_hz) as usize).min(power.len() - 1);
    let mut mask = vec![false; power.len()];
    for &t in targets {
        for h in 1..=8 {
            let c = h as f32 * t;
            if c >= 0.45 * FS {
                break;
            }
            let cb = (c / bin_hz).round() as isize;
            for b in cb - 3..=cb + 3 {
                if b >= 0 && (b as usize) < mask.len() {
                    mask[b as usize] = true;
                }
            }
        }
    }
    let (mut total, mut part) = (0.0f32, 0.0f32);
    for k in lo..=hi {
        total += power[k];
        if mask[k] {
            part += power[k];
        }
    }
    100.0 * (1.0 - part / total)
}

struct Case {
    name: &'static str,
    notes: &'static [(f32, f32)],
    semis: f32,
    noise: f32,
}

#[test]
fn pitch_shift_research() {
    const E1: f32 = 41.203;
    const B0: f32 = 30.868;
    const B1: f32 = 61.735;
    let cases = [
        Case { name: "E1 +12 (octave)", notes: &[(E1, 1.0)], semis: 12.0, noise: 0.0 },
        Case { name: "E1 +7 (fifth)", notes: &[(E1, 1.0)], semis: 7.0, noise: 0.0 },
        Case { name: "E1 -2 (drop)", notes: &[(E1, 1.0)], semis: -2.0, noise: 0.0 },
        Case { name: "B0 +12 (low B)", notes: &[(B0, 1.0)], semis: 12.0, noise: 0.0 },
        Case { name: "B0 -2 (low B drop)", notes: &[(B0, 1.0)], semis: -2.0, noise: 0.0 },
        Case { name: "E1+B1 chord +12", notes: &[(E1, 1.0), (B1, 0.7)], semis: 12.0, noise: 0.0 },
        Case { name: "E1 +12, noise 0.02", notes: &[(E1, 1.0)], semis: 12.0, noise: 0.02 },
        Case { name: "B0 +12, noise 0.02", notes: &[(B0, 1.0)], semis: 12.0, noise: 0.02 },
    ];

    let methods: [(&str, fn(&[f32], f32) -> Vec<f32>); 4] = [
        ("granular 2048", granular),
        ("PV 2048", |x, r| phase_vocoder(x, r, 2048)),
        ("PV 4096", |x, r| phase_vocoder(x, r, 4096)),
        ("PSOLA (tracker)", psola),
    ];

    for c in &cases {
        let r = 2f32.powf(c.semis / 12.0);
        let input = chord(c.notes, 1.0, c.noise);
        let targets: Vec<f32> = c.notes.iter().map(|&(f, _)| f * r).collect();
        let ideal_notes: Vec<(f32, f32)> = c.notes.iter().map(|&(f, w)| (f * r, w)).collect();
        let ideal = chord(&ideal_notes, 1.0, c.noise);
        println!("\n### {} (ratio {:.4}, targets {:?} Hz)", c.name, r, targets.iter().map(|t| (t * 10.0).round() / 10.0).collect::<Vec<_>>());
        println!("| method | pitch error (cents) | inharmonic residual (%) | CPU ms per 1 s |");
        println!("|---|---:|---:|---:|");
        println!(
            "| ideal note (floor) | {:.1} | {:.1} | – |",
            mpm_hz(&ideal).map(|h| 1200.0 * (h / targets[0]).log2()).unwrap_or(f32::NAN),
            residual_pct(&ideal, &targets)
        );
        for (name, f) in methods.iter() {
            let t0 = Instant::now();
            let y = f(&input, r);
            let ms = t0.elapsed().as_secs_f32() * 1000.0;
            let cents = mpm_hz(&y).map(|h| 1200.0 * (h / targets[0]).log2()).unwrap_or(f32::NAN);
            println!("| {} | {:.1} | {:.1} | {:.1} |", name, cents, residual_pct(&y, &targets), ms);
            assert!(y.iter().all(|v| v.is_finite()), "{name} produced non-finite output");
        }
    }
}
