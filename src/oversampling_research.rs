//! Oversampling research (ADR 0053). Test-only: nothing here is used by the plugin, and the
//! module is compiled only for `cargo test`.
//!
//! Every method runs offline on a whole signal. The clippers are memoryless, so the only state
//! is in the filters and in ADAA. Each run is 2N samples long and the last N are analysed, so the
//! filters are in steady state. The tone sits exactly on an FFT bin, so its harmonics fall on
//! bins that are multiples of the tone's bin, and any other bin is aliasing.

use crate::analogue::{ln_cosh, tape_saturate, Adaa};
use crate::effects::{fuzz_antiderivative, fuzz_curve};
use crate::pedals::{drive_antiderivative, drive_curve};
use std::f64::consts::PI;

const FS: f64 = 48_000.0;
/// The analysis length. At 48 kHz a bin is 2.93 Hz, so tone bin 19 is 55.7 Hz and bin 38 is 111 Hz.
const N: usize = 16_384;

/// The loop saturation in `analogue::tape_saturate` (its LOOP_DRIVE, private there).
const LOOP_DRIVE: f32 = 2.5;

/// A memoryless clipper with its antiderivative (for ADAA, which needs `anti(0) = 0`).
#[derive(Clone, Copy)]
struct Clipper {
    name: &'static str,
    curve: fn(f32) -> f32,
    anti: fn(f32) -> f32,
}

fn tape_anti(x: f32) -> f32 {
    ln_cosh(LOOP_DRIVE * x) / (LOOP_DRIVE * LOOP_DRIVE)
}

/// A JFET-style stage (ADR 0033's idea): a tanh with a bias of 0.1 and a drive of 2.
fn jfet(x: f32) -> f32 {
    (2.0 * x + 0.1).tanh() - 0.1f32.tanh()
}

fn jfet_anti(x: f32) -> f32 {
    0.5 * ln_cosh(2.0 * x + 0.1) - 0.5 * ln_cosh(0.1) - x * 0.1f32.tanh()
}

fn ident(x: f32) -> f32 {
    x
}

fn clippers() -> [Clipper; 4] {
    [
        Clipper { name: "overdrive", curve: drive_curve, anti: drive_antiderivative },
        Clipper { name: "fuzz", curve: fuzz_curve, anti: fuzz_antiderivative },
        Clipper { name: "loop tape", curve: tape_saturate, anti: tape_anti },
        Clipper { name: "jfet stage", curve: jfet, anti: jfet_anti },
    ]
}

fn identity_clipper() -> Clipper {
    Clipper { name: "identity", curve: ident, anti: ident }
}

/// Apply the clipper at the current rate, naively or with first-order ADAA.
fn clip(c: &Clipper, x: &[f64], adaa: bool) -> Vec<f64> {
    if adaa {
        let mut a = Adaa::default();
        x.iter().map(|&v| f64::from(a.process(v as f32, c.curve, c.anti))).collect()
    } else {
        x.iter().map(|&v| f64::from((c.curve)(v as f32))).collect()
    }
}

// ---------- filters ----------

/// A 2x half-band filter: its cutoff is a quarter of the 2x rate, so every other tap is zero.
#[derive(Clone, Debug)]
enum Filter {
    Fir(Vec<f64>),
    Iir(Iir),
}

/// A polyphase IIR half-band: `H(z) = (A0(z^2) + z^-1 A1(z^2)) / 2`, each `A` a cascade of
/// first-order allpass sections in `z^2`, `(a + z^-2) / (1 + a z^-2)`.
#[derive(Clone, Debug)]
struct Iir {
    a0: Vec<f64>,
    a1: Vec<f64>,
}

/// A Blackman-windowed sinc at a quarter of the 2x rate. `taps` should be 4k + 3, so the even
/// offsets from the centre are zero and the filter is half-band.
fn halfband_fir(taps: usize) -> Vec<f64> {
    let m = (taps - 1) as f64 / 2.0;
    let denom = (taps - 1) as f64;
    (0..taps)
        .map(|n| {
            let t = n as f64 - m;
            let ideal = if t == 0.0 { 0.5 } else { (PI * t / 2.0).sin() / (PI * t) };
            let x = 2.0 * PI * n as f64 / denom;
            ideal * (0.42 - 0.5 * x.cos() + 0.08 * (2.0 * x).cos())
        })
        .collect()
}

/// Causal convolution, the same length as the input. Multiplies only the taps that are used.
fn convolve(u: &[f64], h: &[f64]) -> Vec<f64> {
    (0..u.len())
        .map(|k| {
            let mut s = 0.0;
            for (j, &c) in h.iter().enumerate() {
                if j > k {
                    break;
                }
                s += c * u[k - j];
            }
            s
        })
        .collect()
}

fn section(x: &[f64], a: f64) -> Vec<f64> {
    let mut y = vec![0.0; x.len()];
    for n in 0..x.len() {
        let (x2, y2) = if n >= 2 { (x[n - 2], y[n - 2]) } else { (0.0, 0.0) };
        y[n] = a * x[n] + x2 - a * y2;
    }
    y
}

fn iir_halfband(iir: &Iir, x: &[f64]) -> Vec<f64> {
    let mut p0 = x.to_vec();
    for &a in &iir.a0 {
        p0 = section(&p0, a);
    }
    let mut p1 = x.to_vec();
    for &a in &iir.a1 {
        p1 = section(&p1, a);
    }
    (0..x.len()).map(|n| 0.5 * (p0[n] + if n >= 1 { p1[n - 1] } else { 0.0 })).collect()
}

/// Zero-stuff by two (gain 2) and low-pass at the 2x rate.
fn half_up(x: &[f64], f: &Filter) -> Vec<f64> {
    let mut u = vec![0.0; 2 * x.len()];
    for (i, &v) in x.iter().enumerate() {
        u[2 * i] = 2.0 * v;
    }
    match f {
        Filter::Fir(h) => convolve(&u, h),
        Filter::Iir(iir) => iir_halfband(iir, &u),
    }
}

/// Low-pass at the 2x rate and keep every other sample.
fn half_down(x2: &[f64], f: &Filter) -> Vec<f64> {
    let y = match f {
        Filter::Fir(h) => convolve(x2, h),
        Filter::Iir(iir) => iir_halfband(iir, x2),
    };
    y.iter().step_by(2).copied().collect()
}

/// The clipper at `2^levels` times the rate: each level doubles the rate around the clipper.
fn oversample(x: &[f64], levels: u32, f: &Filter, c: &Clipper, adaa: bool) -> Vec<f64> {
    if levels == 0 {
        return clip(c, x, adaa);
    }
    let up = half_up(x, f);
    let inner = oversample(&up, levels - 1, f, c, adaa);
    half_down(&inner, f)
}

// ---------- frequency response (complex, by hand) ----------

#[derive(Clone, Copy, Debug)]
struct C(f64, f64);

impl C {
    fn mul(self, o: C) -> C {
        C(self.0 * o.0 - self.1 * o.1, self.0 * o.1 + self.1 * o.0)
    }
    fn add(self, o: C) -> C {
        C(self.0 + o.0, self.1 + o.1)
    }
    fn div(self, o: C) -> C {
        let d = o.0 * o.0 + o.1 * o.1;
        C((self.0 * o.0 + self.1 * o.1) / d, (self.1 * o.0 - self.0 * o.1) / d)
    }
    fn scale(self, s: f64) -> C {
        C(self.0 * s, self.1 * s)
    }
    fn conj(self) -> C {
        C(self.0, -self.1)
    }
    fn abs(self) -> f64 {
        (self.0 * self.0 + self.1 * self.1).sqrt()
    }
    fn arg(self) -> f64 {
        self.1.atan2(self.0)
    }
}

/// `e^{j t}`.
fn expj(t: f64) -> C {
    C(t.cos(), t.sin())
}

/// `f` is in cycles per sample at the 2x rate.
fn iir_response(iir: &Iir, f: f64) -> C {
    let wi = expj(-4.0 * PI * f);
    let mut p0 = C(1.0, 0.0);
    for &a in &iir.a0 {
        p0 = p0.mul(C(a, 0.0).add(wi).div(C(1.0, 0.0).add(wi.scale(a))));
    }
    let mut p1 = C(1.0, 0.0);
    for &a in &iir.a1 {
        p1 = p1.mul(C(a, 0.0).add(wi).div(C(1.0, 0.0).add(wi.scale(a))));
    }
    C(0.5, 0.0).mul(p0.add(expj(-2.0 * PI * f).mul(p1)))
}

fn fir_response(h: &[f64], f: f64) -> C {
    let mut acc = C(0.0, 0.0);
    for (n, &c) in h.iter().enumerate() {
        acc = acc.add(expj(-2.0 * PI * f * n as f64).scale(c));
    }
    acc
}

fn response(f: &Filter, freq: f64) -> C {
    match f {
        Filter::Fir(h) => fir_response(h, freq),
        Filter::Iir(iir) => iir_response(iir, freq),
    }
}

/// Stopband (max gain from 0.3 to 0.5 of the 2x rate, dB) and passband ripple (0 to 0.2, dB).
fn stop_and_ripple(f: &Filter) -> (f64, f64) {
    let stop = (0..=200)
        .map(|i| 0.3 + 0.2 * i as f64 / 200.0)
        .map(|fr| response(f, fr).abs())
        .fold(0.0, f64::max);
    let ripple = (0..=100)
        .map(|i| 0.2 * i as f64 / 100.0)
        .map(|fr| (20.0 * response(f, fr).abs().log10()).abs())
        .fold(0.0, f64::max);
    (20.0 * stop.log10(), ripple)
}

/// Group delay in 2x-rate samples, at `freq` (cycles per 2x sample).
fn group_delay_2x(f: &Filter, freq: f64) -> f64 {
    let d = 1e-6;
    let prod = response(f, freq + d).mul(response(f, freq - d).conj());
    -prod.arg() / (4.0 * PI * d)
}

/// The round-trip delay of up then down, from the impulse peak, in host samples.
fn round_trip_peak(f: &Filter) -> usize {
    let mut x = vec![0.0; 4096];
    x[1000] = 1.0;
    let y = oversample(&x, 1, f, &identity_clipper(), false);
    let p = y.iter().enumerate().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).unwrap().0;
    p - 1000
}

fn lcg(s: &mut u64) -> f64 {
    *s = s.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
    (*s >> 11) as f64 / (1u64 << 53) as f64
}

fn iir_cost(p: &[f64], n0: usize) -> f64 {
    let (a0, a1) = p.split_at(n0);
    let filt = Filter::Iir(Iir { a0: a0.to_vec(), a1: a1.to_vec() });
    let (stop, ripple) = stop_and_ripple(&filt);
    stop + 50.0 * (ripple - 0.02).max(0.0)
}

/// Random restarts with a shrinking random walk, minimising the stopband. The search is a
/// measurement tool, not an optimiser to ship: it only has to find a good section count.
fn search_iir(n0: usize, n1: usize) -> Iir {
    let mut rng = 0x5eed_u64;
    let mut best: Option<(f64, Vec<f64>)> = None;
    for _ in 0..8 {
        let mut p: Vec<f64> = (0..n0 + n1).map(|_| 0.95 * (2.0 * lcg(&mut rng) - 1.0)).collect();
        let mut score = iir_cost(&p, n0);
        let mut step = 0.3;
        for _ in 0..3000 {
            let cand: Vec<f64> =
                p.iter().map(|&v| (v + step * (2.0 * lcg(&mut rng) - 1.0)).clamp(-0.995, 0.995)).collect();
            let s = iir_cost(&cand, n0);
            if s < score {
                p = cand;
                score = s;
            }
            step = (step * 0.999).max(0.002);
        }
        if best.as_ref().map_or(true, |(b, _)| score < *b) {
            best = Some((score, p));
        }
    }
    let (_, p) = best.unwrap();
    let (a0, a1) = p.split_at(n0);
    Iir { a0: a0.to_vec(), a1: a1.to_vec() }
}

// ---------- the measurement ----------

/// An in-place radix-2 FFT power spectrum (bins 0 to N/2), on a power-of-two length.
fn power_spectrum(y: &[f64]) -> Vec<f64> {
    let n = y.len();
    let mut re = y.to_vec();
    let mut im = vec![0.0; n];
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * PI / len as f64;
        for start in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (s, c) = (ang * k as f64).sin_cos();
                let (a, b) = (start + k, start + k + len / 2);
                let tr = c * re[b] - s * im[b];
                let ti = c * im[b] + s * re[b];
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
            }
        }
        len <<= 1;
    }
    (0..n / 2).map(|k| re[k] * re[k] + im[k] * im[k]).collect()
}

/// The power that is not on a harmonic of the tone (any bin that is not a multiple of `bin`),
/// in dB re the fundamental. That is aliasing (and any clipping product that folds back).
fn alias_dbc(y: &[f64], bin: usize) -> f64 {
    let p = power_spectrum(y);
    let fund = p[bin];
    let alias: f64 = (1..p.len()).filter(|k| k % bin != 0).map(|k| p[k]).sum();
    10.0 * (alias / fund).log10()
}

/// A sine on `bin` with amplitude `amp`, twice the analysis length; the last N samples are used.
fn tone(bin: usize, amp: f64) -> Vec<f64> {
    (0..2 * N).map(|i| amp * (2.0 * PI * bin as f64 * i as f64 / N as f64).sin()).collect()
}

fn alias_of(x: &[f64], levels: Option<(u32, &Filter)>, c: &Clipper, adaa: bool, bin: usize) -> f64 {
    let y = match levels {
        None => clip(c, x, adaa),
        Some((lv, f)) => oversample(x, lv, f, c, adaa),
    };
    alias_dbc(&y[y.len() - N..], bin)
}

fn fir_filters() -> [(&'static str, Filter); 3] {
    [
        ("FIR 15", Filter::Fir(halfband_fir(15))),
        ("FIR 31", Filter::Fir(halfband_fir(31))),
        ("FIR 47", Filter::Fir(halfband_fir(47))),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The filter table: stopband, passband ripple, round-trip delay (measured and from the
    /// group delay at 55 Hz and 1 kHz, in host samples) and the number of multiplies per host
    /// sample for one filter (up or down).
    #[test]
    fn filter_table() {
        let mut filters: Vec<(String, Filter, usize)> = Vec::new();
        for (name, f) in fir_filters() {
            let taps = match &f {
                Filter::Fir(h) => h.len(),
                _ => 0,
            };
            // Only the non-zero taps of a half-band filter are multiplied (the centre and every odd offset).
            let nonzero = match &f {
                Filter::Fir(h) => h.iter().filter(|v| v.abs() > 1e-12).count(),
                _ => 0,
            };
            let _ = taps;
            filters.push((name.to_string(), f, nonzero));
        }
        // Two searched polyphase IIR half-bands: 2 + 2 and 3 + 2 sections.
        for (n0, n1) in [(2usize, 2usize), (3, 2)] {
            let iir = search_iir(n0, n1);
            eprintln!("IIR {n0}+{n1} coefficients: branch 0 {:?}, branch 1 {:?}", iir.a0, iir.a1);
            let mults = 2 * (n0 + n1); // counted at the 2x rate, as the prototype runs them (both branches)
            filters.push((format!("IIR {n0}+{n1} sections"), Filter::Iir(iir), mults));
        }
        eprintln!("\n| filter | stopband dB | passband ripple dB | round trip (impulse peak) | group delay 55 Hz | 1 kHz | 5 kHz | 9 kHz | multiplies per host sample (one filter) |");
        eprintln!("|---|---|---|---|---|---|---|---|---|");
        for (name, f, mults) in &filters {
            let (stop, ripple) = stop_and_ripple(f);
            let gd = |hz: f64| group_delay_2x(f, hz / (2.0 * FS));
            let rt = round_trip_peak(f);
            eprintln!(
                "| {name} | {stop:.1} | {ripple:.3} | {rt} | {:.2} | {:.2} | {:.2} | {:.2} | {mults} |",
                gd(55.66),
                gd(1000.0),
                gd(5000.0),
                gd(9000.0),
            );
        }
        // Each FIR is exactly 47 - 1 = 46 2x-samples of group delay, so 23 host samples round trip.
        let (stop47, _) = stop_and_ripple(&Filter::Fir(halfband_fir(47)));
        assert!(stop47 < -45.0, "FIR 47 stopband {stop47}");
        assert_eq!(round_trip_peak(&Filter::Fir(halfband_fir(47))), 23);
    }

    /// Aliasing (dB re the fundamental, non-harmonic bins) for each clipper, at three drive levels
    /// (input amplitude), at two tone notes (55.7 Hz and 111 Hz), with and without oversampling.
    #[test]
    fn alias_table() {
        let filters = fir_filters();
        let fir31 = &filters[1].1;
        let fir47 = &filters[2].1;
        let fir15 = &filters[0].1;
        let iir = Filter::Iir(search_iir(2, 2));
        eprintln!("\n| clipper | amp | tone | 1x naive | 1x ADAA | 2x FIR15 | 2x FIR31 | 2x FIR47 | 2x IIR 2+2 | 2x FIR31 + ADAA | 4x FIR31 | 4x FIR31 + ADAA |");
        eprintln!("|---|---|---|---|---|---|---|---|---|---|---|---|");
        let mut fuzz_hard = (0.0, 0.0);
        for c in clippers() {
            for amp in [0.3, 1.0, 3.0] {
                // 55.7 Hz and 111 Hz (the notes), and about 1.5 kHz (a pick's upper partials). The
                // upper bin is coprime with N: a bin that divides N would fold onto itself.
                for bin in [19usize, 38, 511] {
                    let x = tone(bin, amp);
                    let n1 = alias_of(&x, None, &c, false, bin);
                    let a1 = alias_of(&x, None, &c, true, bin);
                    let f15 = alias_of(&x, Some((1, fir15)), &c, false, bin);
                    let f31 = alias_of(&x, Some((1, fir31)), &c, false, bin);
                    let f47 = alias_of(&x, Some((1, fir47)), &c, false, bin);
                    let ii = alias_of(&x, Some((1, &iir)), &c, false, bin);
                    let f31a = alias_of(&x, Some((1, fir31)), &c, true, bin);
                    let f4 = alias_of(&x, Some((2, fir31)), &c, false, bin);
                    let f4a = alias_of(&x, Some((2, fir31)), &c, true, bin);
                    eprintln!(
                        "| {} | {amp} | {} Hz | {n1:.1} | {a1:.1} | {f15:.1} | {f31:.1} | {f47:.1} | {ii:.1} | {f31a:.1} | {f4:.1} | {f4a:.1} |",
                        c.name,
                        bin as f64 * FS / N as f64
                    );
                    if c.name == "fuzz" && amp == 3.0 && bin == 19 {
                        fuzz_hard = (n1, f31);
                    }
                }
            }
        }
        // Hard fuzz (a kink, so its harmonics fall slowly): a 2x FIR takes the fold-back down.
        assert!(fuzz_hard.1 < fuzz_hard.0 - 6.0, "{fuzz_hard:?}");
    }
}
