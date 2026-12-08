//! Reverb research prototypes (ADR 0032, proposed). Test-only: nothing here is wired into the plugin.
//!
//! Compares the board's `Reverb` (src/effects.rs) with two candidates: an 8-line feedback delay
//! network and a Dattorro figure-of-eight plate. Measures echo density, T60 per octave band,
//! spectral ripple, low-end build-up and CPU, and writes before/after WAV renders.
//!
//! Run the measurements with (release, because they time the CPU):
//! `cargo test --release --lib reverb_research -- --ignored --nocapture`
//! Renders go to `REVERB_RENDER_DIR`, or to the scratchpad folder if that is unset.

use crate::dsp::{Biquad, Coeffs};
use crate::effects::{Reverb, ReverbSettings};
use std::f32::consts::TAU;

const FS: f32 = 44_100.0;
/// Dattorro's published tank was tuned for 29761 Hz.
const DATTORRO_FS: f32 = 29_761.0;

// ------------------------------------------------------------------ building blocks

/// A circular delay line: `tap(d)` is the sample written `d` writes ago, for `1 <= d <= len`.
struct Delay {
    buf: Vec<f32>,
    pos: usize,
}

impl Delay {
    fn new(len: usize) -> Self {
        Self { buf: vec![0.0; len.max(2)], pos: 0 }
    }

    fn len(&self) -> usize {
        self.buf.len()
    }

    #[inline]
    fn tap(&self, d: usize) -> f32 {
        let n = self.buf.len();
        self.buf[(self.pos + n - d) % n]
    }

    #[inline]
    fn tap_frac(&self, d: f32) -> f32 {
        let i = d.floor() as usize;
        let f = d - i as f32;
        self.tap(i) * (1.0 - f) + self.tap(i + 1) * f
    }

    #[inline]
    fn write(&mut self, x: f32) {
        self.buf[self.pos] = x;
        self.pos = (self.pos + 1) % self.buf.len();
    }
}

/// A Schroeder allpass: H(z) = (-g + z^-N) / (1 - g z^-N).
struct Allpass {
    d: Delay,
    g: f32,
}

impl Allpass {
    fn new(len: usize, g: f32) -> Self {
        Self { d: Delay::new(len), g }
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let wd = self.d.tap(self.d.len());
        let w = x + self.g * wd;
        self.d.write(w);
        -self.g * w + wd
    }
}

/// An allpass whose delay wanders by `excursion` samples (Dattorro's modulated tank allpass).
struct ModAllpass {
    d: Delay,
    g: f32,
    base: f32,
}

impl ModAllpass {
    fn new(base: usize, margin: usize, g: f32) -> Self {
        Self { d: Delay::new(base + margin), g, base: base as f32 }
    }

    #[inline]
    fn process(&mut self, x: f32, excursion: f32) -> f32 {
        let wd = self.d.tap_frac(self.base + excursion);
        let w = x + self.g * wd;
        self.d.write(w);
        -self.g * w + wd
    }
}

/// The gain that makes a line of `samples` lose 60 dB in `t60` seconds: 10^(-3 d / T).
fn line_gain(samples: f32, t60: f32, fs: f32) -> f32 {
    10f32.powf(-3.0 * samples / (t60 * fs))
}

/// The one-pole damping pole for a line with DC gain `g` and gain `g_hi` at 5 kHz (Open Reverb,
/// ADR 0003 there): H(z) = g (1 - p) / (1 - p z^-1), so it never adds gain.
fn damping_pole(g: f32, g_hi: f32, fs: f32) -> f32 {
    let r = (g_hi / g).clamp(0.0, 1.0);
    if r >= 0.999_999 {
        return 0.0;
    }
    let w = (TAU * 5_000.0 / fs).min(std::f32::consts::PI * 0.9);
    let r2 = r * r;
    let b = (1.0 - r2 * w.cos()) / (1.0 - r2);
    (b - (b * b - 1.0).max(0.0).sqrt()).clamp(0.0, 0.999)
}

/// Scales a Dattorro length (for 29761 Hz) to the sample rate.
fn dsc(n: usize) -> usize {
    ((n as f32) * FS / DATTORRO_FS).round() as usize
}

// ------------------------------------------------------------------ candidates

/// An 8-line FDN: a delay line per line, an orthogonal 8x8 Hadamard feedback matrix, a one-pole
/// damping per line, and optional input diffusers. Stereo out from two orthogonal rows.
pub struct Fdn8 {
    lines: Vec<Delay>,
    lens: [usize; 8],
    g: [f32; 8],
    p: [f32; 8],
    lp: [f32; 8],
    h: [[f32; 8]; 8],
    inp: [f32; 8],
    diff: Vec<Allpass>,
    out_gain: f32,
}

impl Fdn8 {
    /// `t60` in seconds, `damping` 0 to 1, and whether to add four input diffusers.
    pub fn new(t60: f32, damping: f32, diffusers: bool) -> Self {
        // Mutually prime-ish lengths, 25 to 50 ms at 44.1 kHz.
        let lens: [usize; 8] = [1087, 1249, 1427, 1543, 1721, 1871, 2039, 2203];
        let t_hi = t60 * (1.0 - 0.9 * damping);
        let mut g = [0f32; 8];
        let mut p = [0f32; 8];
        for i in 0usize..8 {
            g[i] = line_gain(lens[i] as f32, t60, FS);
            let g_hi = line_gain(lens[i] as f32, t_hi, FS);
            p[i] = damping_pole(g[i], g_hi, FS);
        }
        let mut h = [[0f32; 8]; 8];
        for i in 0usize..8 {
            for j in 0..8 {
                let s = if (i & j as usize).count_ones() % 2 == 0 { 1.0 } else { -1.0 };
                h[i][j] = s / 8f32.sqrt();
            }
        }
        let mut inp = [0f32; 8];
        for i in 0usize..8 {
            inp[i] = if (i as u32).count_ones() % 2 == 0 { 1.0 } else { -1.0 };
        }
        let diff = if diffusers {
            [(142, 0.75), (107, 0.75), (379, 0.625), (277, 0.625)]
                .iter()
                .map(|&(n, gg)| Allpass::new(dsc(n), gg))
                .collect()
        } else {
            Vec::new()
        };
        Self {
            lines: lens.iter().map(|&l| Delay::new(l)).collect(),
            lens,
            g,
            p,
            lp: [0.0; 8],
            h,
            inp,
            diff,
            out_gain: 1.0,
        }
    }
}

impl Wet for Fdn8 {
    #[inline]
    fn frame(&mut self, x: f32) -> [f32; 2] {
        let mut xin = x;
        for ap in &mut self.diff {
            xin = ap.process(xin);
        }
        let mut out = [0f32; 8];
        for i in 0usize..8 {
            out[i] = self.lines[i].tap(self.lens[i]);
        }
        for i in 0usize..8 {
            self.lp[i] = self.g[i] * (1.0 - self.p[i]) * out[i] + self.p[i] * self.lp[i];
        }
        let mut fb = [0f32; 8];
        for i in 0usize..8 {
            for j in 0..8 {
                fb[i] += self.h[i][j] * self.lp[j];
            }
        }
        for i in 0usize..8 {
            self.lines[i].write(0.35 * self.inp[i] * xin + fb[i]);
        }
        // Rows 1 and 2 of the Hadamard matrix: orthogonal, so the two channels decorrelate.
        let mut l = 0f32;
        let mut r = 0f32;
        for j in 0..8 {
            let s_l = if (1 & j as usize).count_ones() % 2 == 0 { 1.0 } else { -1.0 };
            let s_r = if (2 & j as usize).count_ones() % 2 == 0 { 1.0 } else { -1.0 };
            l += s_l * out[j];
            r += s_r * out[j];
        }
        [l * self.out_gain / 8f32.sqrt(), r * self.out_gain / 8f32.sqrt()]
    }
}

/// Dattorro's 1997 plate: four input diffusers, then a figure-of-eight tank with a modulated
/// allpass, delay, one-pole damping, allpass and delay per half. Lengths and coefficients are
/// the published ones as recalled (ADR 0032 lists the values to check against the paper).
pub struct Plate {
    diff: Vec<Allpass>,
    bw: f32,
    bw_state: f32,
    k: f32,
    damp: f32,
    damp_l: f32,
    damp_r: f32,
    al: ModAllpass,
    dl1: Delay,
    al2: Allpass,
    dl2: Delay,
    ar: ModAllpass,
    dr1: Delay,
    ar2: Allpass,
    dr2: Delay,
    end_l: f32,
    end_r: f32,
    phase: f32,
    depth: f32,
    rate: f32,
}

impl Plate {
    /// `k` is the tank's loop gain (0 to 1), `damp` the one-pole damping coefficient.
    pub fn new(k: f32, damp: f32) -> Self {
        let margin = dsc(16) + 2;
        Self {
            diff: [(142, 0.75), (107, 0.75), (379, 0.625), (277, 0.625)]
                .iter()
                .map(|&(n, g)| Allpass::new(dsc(n), g))
                .collect(),
            bw: 0.9995,
            bw_state: 0.0,
            k,
            damp,
            damp_l: 0.0,
            damp_r: 0.0,
            al: ModAllpass::new(dsc(672), margin, 0.7),
            dl1: Delay::new(dsc(4453)),
            al2: Allpass::new(dsc(1800), 0.5),
            dl2: Delay::new(dsc(3720)),
            ar: ModAllpass::new(dsc(908), margin, 0.7),
            dr1: Delay::new(dsc(4217)),
            ar2: Allpass::new(dsc(2656), 0.5),
            dr2: Delay::new(dsc(3163)),
            end_l: 0.0,
            end_r: 0.0,
            phase: 0.0,
            depth: dsc(8) as f32,
            rate: 1.0 / FS,
        }
    }
}

impl Wet for Plate {
    #[inline]
    fn frame(&mut self, x: f32) -> [f32; 2] {
        self.bw_state = self.bw * x + (1.0 - self.bw) * self.bw_state;
        let mut v = self.bw_state;
        for ap in &mut self.diff {
            v = ap.process(v);
        }
        self.phase = (self.phase + self.rate).fract();
        let ex = self.depth * (TAU * self.phase).sin();

        let xl = v + self.k * self.end_r;
        let xr = v + self.k * self.end_l;

        let a = self.al.process(xl, ex);
        let d1 = self.dl1.tap(self.dl1.len());
        self.dl1.write(a);
        self.damp_l = (1.0 - self.damp) * d1 + self.damp * self.damp_l;
        let b = self.al2.process(self.k * self.damp_l);
        let d2 = self.dl2.tap(self.dl2.len());
        self.dl2.write(b);
        self.end_l = d2;

        let c = self.ar.process(xr, -ex);
        let e1 = self.dr1.tap(self.dr1.len());
        self.dr1.write(c);
        self.damp_r = (1.0 - self.damp) * e1 + self.damp * self.damp_r;
        let f = self.ar2.process(self.k * self.damp_r);
        let e2 = self.dr2.tap(self.dr2.len());
        self.dr2.write(f);
        self.end_r = e2;

        // Output taps on the tank's delay lines (Dattorro's table, as recalled).
        let l = self.dr1.tap(dsc(266))
            + self.dr1.tap(dsc(2974))
            - self.ar2.d.tap(dsc(1913))
            + self.dr2.tap(dsc(1996))
            - self.dl1.tap(dsc(1990))
            - self.al2.d.tap(dsc(187))
            - self.dl2.tap(dsc(1066));
        let r = self.dl1.tap(dsc(353))
            + self.dl1.tap(dsc(3627))
            - self.al2.d.tap(dsc(1228))
            + self.dl2.tap(dsc(2673))
            - self.dr1.tap(dsc(2111))
            - self.ar2.d.tap(dsc(335))
            - self.dr2.tap(dsc(121));
        [0.3 * l, 0.3 * r]
    }
}

/// The board's `Reverb`, wet only: its output minus the dry input. Its low cut is switched off,
/// because the harness puts the same high-pass in front of every candidate.
pub struct Current {
    r: Reverb,
}

impl Current {
    pub fn new(decay: f32, tone: f32) -> Self {
        let mut r = Reverb::new(FS);
        r.set(&ReverbSettings { on: true, decay, tone, low_cut: 0.0, mix: 1.0 });
        Self { r }
    }
}

impl Wet for Current {
    #[inline]
    fn frame(&mut self, x: f32) -> [f32; 2] {
        let mut f = [x, x];
        self.r.process(&mut f, 2);
        [f[0] - x, f[1] - x]
    }
}

/// The common face of the engines: a stereo wet sample for each mono input sample.
pub trait Wet {
    fn frame(&mut self, x: f32) -> [f32; 2];
}

/// Puts a fixed high-pass (the low cut) in front of an engine.
struct LowCut {
    hp: Biquad,
    w: Box<dyn Wet>,
}

impl Wet for LowCut {
    #[inline]
    fn frame(&mut self, x: f32) -> [f32; 2] {
        let y = self.hp.process(x);
        self.w.frame(y)
    }
}

fn with_low_cut(hz: f32, w: Box<dyn Wet>) -> Box<dyn Wet> {
    if hz <= 20.0 {
        return w;
    }
    Box::new(LowCut { hp: Biquad::new(Coeffs::highpass(FS, hz, 0.707)), w })
}

// ------------------------------------------------------------------ measurements

/// The impulse response of an engine, wet only, after 0.2 s of silence so fades settle.
fn impulse_response(w: &mut dyn Wet, secs: f32) -> [Vec<f32>; 2] {
    for _ in 0..(0.2 * FS) as usize {
        w.frame(0.0);
    }
    let n = (secs * FS) as usize;
    let mut l = Vec::with_capacity(n);
    let mut r = Vec::with_capacity(n);
    for i in 0..n {
        let x = if i == 0 { 1.0 } else { 0.0 };
        let o = w.frame(x);
        l.push(o[0]);
        r.push(o[1]);
    }
    [l, r]
}

fn least_squares_slope(t: &[f64], y: &[f64]) -> f64 {
    let n = t.len() as f64;
    let mt = t.iter().sum::<f64>() / n;
    let my = y.iter().sum::<f64>() / n;
    let num: f64 = t.iter().zip(y).map(|(a, b)| (a - mt) * (b - my)).sum();
    let den: f64 = t.iter().map(|a| (a - mt) * (a - mt)).sum();
    num / den
}

/// T60 in one octave band (centre `hz`), from the Schroeder backward integral, fitted between
/// -5 and -25 dB (the usual T20 fit, extrapolated to 60 dB).
fn t60_band(ir: &[f32], hz: f32) -> f64 {
    let mut hp = Biquad::new(Coeffs::highpass(FS, hz / 2f32.sqrt(), 0.707));
    let mut lp = Biquad::new(Coeffs::lowpass(FS, hz * 2f32.sqrt(), 0.707));
    let y: Vec<f64> = ir.iter().map(|&x| lp.process(hp.process(x)) as f64).collect();
    let n = y.len();
    let mut edc = vec![0f64; n];
    let mut acc = 0f64;
    for i in (0..n).rev() {
        acc += y[i] * y[i];
        edc[i] = acc;
    }
    let db0 = 10.0 * edc[0].log10();
    let (mut ts, mut ds) = (Vec::new(), Vec::new());
    for i in 0..n {
        let db = 10.0 * edc[i].max(1e-30).log10() - db0;
        if (-25.0..=-5.0).contains(&db) {
            ts.push(i as f64 / FS as f64);
            ds.push(db);
        }
    }
    if ts.len() < 50 {
        return f64::NAN;
    }
    -60.0 / least_squares_slope(&ts, &ds)
}

const BANDS: [f32; 7] = [125.0, 250.0, 500.0, 1_000.0, 2_000.0, 4_000.0, 8_000.0];

/// Normalized echo density (Abel and Huang 2006): the share of samples in a window that lie
/// outside one standard deviation, over the 31.7% a Gaussian gives. 1 is a fully mixed field.
fn echo_density(ir: &[f32], start_s: f32, win_s: f32) -> f32 {
    let s = (start_s * FS) as usize;
    let w = (win_s * FS) as usize;
    let seg = &ir[s..(s + w).min(ir.len())];
    let rms = (seg.iter().map(|x| x * x).sum::<f32>() / seg.len() as f32).sqrt();
    let count = seg.iter().filter(|x| x.abs() > rms).count();
    count as f32 / seg.len() as f32 / 0.3173
}

/// The std dev (dB) of a tail's spectrum around its 1/3-octave average, over 200 Hz to 4 kHz.
/// Random noise gives about 5.6 dB; a metallic, ringing tail gives more.
fn spectral_ripple_db(ir: &[f32], start_s: f32) -> f64 {
    use realfft::RealFftPlanner;
    let n = 16_384usize;
    let s = (start_s * FS) as usize;
    let mut input: Vec<f32> = (0..n)
        .map(|i| {
            let w = 0.5 - 0.5 * (TAU * i as f32 / n as f32).cos();
            ir.get(s + i).copied().unwrap_or(0.0) * w
        })
        .collect();
    let mut planner = RealFftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(n);
    let mut spec = fft.make_output_vec();
    fft.process(&mut input, &mut spec).expect("fft");
    let db: Vec<f64> = spec.iter().map(|c| 10.0 * (c.norm_sqr() as f64 + 1e-20).log10()).collect();
    let hz = |k: usize| k as f32 * FS / n as f32;
    let lo_k = (200.0 / (FS / n as f32)) as usize;
    let hi_k = (4_000.0 / (FS / n as f32)) as usize;
    let half_oct_third = 2f32.powf(1.0 / 6.0);
    let mut resid = Vec::new();
    for k in lo_k..hi_k {
        let f = hz(k);
        let a = (f / half_oct_third) / (FS / n as f32);
        let b = (f * half_oct_third) / (FS / n as f32);
        let (a, b) = (a.ceil() as usize, (b.floor() as usize).min(db.len() - 1));
        let mean = db[a..=b].iter().sum::<f64>() / (b - a + 1) as f64;
        resid.push(db[k] - mean);
    }
    let m = resid.iter().sum::<f64>() / resid.len() as f64;
    (resid.iter().map(|x| (x - m) * (x - m)).sum::<f64>() / resid.len() as f64).sqrt()
}

/// Feeds a sustained 41.2 Hz tone (low E) and returns (wet 30–120 Hz dB re the tone,
/// wet 120–500 Hz dB re the tone, amplitude-modulation depth of the 30–120 Hz band).
fn low_end(w: &mut dyn Wet) -> (f64, f64, f64) {
    let f = 41.2f32;
    let amp = 0.5f32;
    for _ in 0..(0.2 * FS) as usize {
        w.frame(0.0);
    }
    let n = (3.0 * FS) as usize;
    let mut lo = [Biquad::new(Coeffs::highpass(FS, 30.0, 0.707)), Biquad::new(Coeffs::lowpass(FS, 120.0, 0.707))];
    let mut mid = [Biquad::new(Coeffs::highpass(FS, 120.0, 0.707)), Biquad::new(Coeffs::lowpass(FS, 500.0, 0.707))];
    let (mut e_lo, mut e_mid) = (0f64, 0f64);
    let win = (0.05 * FS) as usize;
    let mut env = Vec::new();
    let mut acc = 0f64;
    for i in 0..n {
        let x = amp * (TAU * f * i as f32 / FS).sin();
        let o = w.frame(x)[0];
        let a = { let t = lo[0].process(o); lo[1].process(t) };
        let b = { let t = mid[0].process(o); mid[1].process(t) };
        if i as f32 / FS >= 1.0 {
            e_lo += (a * a) as f64;
            e_mid += (b * b) as f64;
            acc += (a * a) as f64;
            if (i + 1) % win == 0 {
                env.push((acc / win as f64).sqrt());
                acc = 0.0;
            }
        }
    }
    let secs = 2.0f64;
    let rms_lo = (e_lo / (secs * FS as f64)).sqrt();
    let rms_mid = (e_mid / (secs * FS as f64)).sqrt();
    let tone_rms = amp as f64 / 2f64.sqrt();
    let mx = env.iter().cloned().fold(0f64, f64::max);
    let mn = env.iter().cloned().fold(f64::MAX, f64::min);
    (
        20.0 * (rms_lo / tone_rms).log10(),
        20.0 * (rms_mid / tone_rms).log10(),
        (mx - mn) / (mx + mn),
    )
}

/// Calibrates a parameter by bisection so the engine's T60 at 1 kHz hits `target` seconds.
fn calibrate(make: &dyn Fn(f32) -> Box<dyn Wet>, mut lo: f32, mut hi: f32, target: f64) -> f32 {
    for _ in 0..14 {
        let mid = 0.5 * (lo + hi);
        let mut w = make(mid);
        let ir = impulse_response(w.as_mut(), 8.0);
        let t = t60_band(&ir[0], 1_000.0);
        if t.is_nan() || t < target {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

/// CPU per stereo frame, in ns, on noise, release builds only make sense here.
fn ns_per_frame(w: &mut dyn Wet) -> f64 {
    let n = 5 * FS as usize;
    let mut seed = 12345u32;
    let mut sink = 0f32;
    let t0 = std::time::Instant::now();
    for _ in 0..n {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let x = (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5;
        let o = w.frame(x);
        sink += o[0] - o[1];
    }
    let el = t0.elapsed().as_secs_f64();
    std::hint::black_box(sink);
    el * 1e9 / n as f64
}

/// Short, deterministic tests of the candidates. They run with the ordinary test suite.
#[cfg(test)]
mod checks {
    use super::*;

    #[test]
    fn hadamard_rows_are_orthonormal() {
        let f = Fdn8::new(1.0, 0.4, false);
        for i in 0usize..8 {
            for j in 0..8 {
                let d: f32 = (0..8).map(|k| f.h[i][k] * f.h[j][k]).sum();
                let want = if i == j { 1.0 } else { 0.0 };
                assert!((d - want).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn fdn_decays_and_stays_bounded() {
        let mut f = Fdn8::new(1.0, 0.4, true);
        let ir = impulse_response(&mut f, 3.0);
        let peak = ir[0].iter().chain(ir[1].iter()).fold(0f32, |a, &b| a.max(b.abs()));
        assert!(peak.is_finite() && peak < 10.0);
        let tail: f32 = ir[0][(2.5 * FS) as usize..].iter().map(|x| x.abs()).fold(0.0, f32::max);
        assert!(tail < 0.01, "tail {tail}");
    }

    #[test]
    fn fdn_t60_matches_its_design() {
        let mut f = Fdn8::new(1.5, 0.0, false);
        let ir = impulse_response(&mut f, 5.0);
        let t = t60_band(&ir[0], 1_000.0);
        assert!((t - 1.5).abs() < 0.1, "t60 {t}");
    }

    #[test]
    fn plate_decays_and_stays_bounded() {
        let mut p = Plate::new(0.8, 0.2);
        let ir = impulse_response(&mut p, 6.0);
        assert!(ir[0].iter().all(|x| x.is_finite()));
        let tail: f32 = ir[0][(5.5 * FS) as usize..].iter().map(|x| x.abs()).fold(0.0, f32::max);
        assert!(tail < 0.05, "tail {tail}");
    }
}

/// The measurement run, printed as tables. Ignored by default: run it in release mode.
#[test]
#[ignore]
fn measure_all() {
    use std::io::Write;
    let dir = std::env::var("REVERB_RENDER_DIR")
        .unwrap_or_else(|_| std::env::temp_dir().join("reverb-research").to_string_lossy().into_owned());
    std::fs::create_dir_all(&dir).expect("render dir");

    // Each engine, calibrated to the same 1 kHz T60 where it has a knob for it.
    let target = 2.0f64;
    let k_plate = calibrate(&|k| Box::new(Plate::new(k, 0.2)) as Box<dyn Wet>, 0.5, 0.98, target);
    let d_cur = calibrate(&|d| Box::new(Current::new(d, 0.5)) as Box<dyn Wet>, 0.5, 1.0, target);
    let engines: Vec<(&str, Box<dyn Fn() -> Box<dyn Wet>>)> = vec![
        ("current_board_default", Box::new(|| Box::new(Current::new(0.5, 0.5)) as Box<dyn Wet>)),
        ("current_board_t60_2s", Box::new(move || Box::new(Current::new(d_cur, 0.5)) as Box<dyn Wet>)),
        ("fdn8_t60_2s", Box::new(|| Box::new(Fdn8::new(2.0, 0.4, true)) as Box<dyn Wet>)),
        ("plate_t60_2s", Box::new(move || Box::new(Plate::new(k_plate, 0.2)) as Box<dyn Wet>)),
    ];

    let mut out = String::new();
    out += &format!("calibrated: plate k = {k_plate:.4}, current decay for 2 s = {d_cur:.4}\n\n");
    out += "T60 per octave band (s), 6 s impulse responses, no low cut:\n";
    out += "engine                    ";
    for b in BANDS {
        out += &format!("{:>8}", format!("{}Hz", b));
    }
    out += "\n";
    let mut irs = Vec::new();
    for (name, make) in &engines {
        let mut w = make();
        let ir = impulse_response(w.as_mut(), 6.0);
        out += &format!("{name:<26}");
        for b in BANDS {
            out += &format!("{:>8.2}", t60_band(&ir[0], b));
        }
        out += "\n";
        irs.push((name.to_string(), ir));
    }

    out += "\nnormalized echo density (20 ms windows; 1.0 = fully mixed):\n";
    out += "engine                      0.02s   0.05s    0.1s    0.2s    0.5s    1.0s\n";
    for (name, ir) in &irs {
        out += &format!("{name:<26}");
        for t in [0.02f32, 0.05, 0.1, 0.2, 0.5, 1.0] {
            out += &format!("{:>8.2}", echo_density(&ir[0], t, 0.02));
        }
        out += "\n";
    }

    out += "\nspectral ripple, std dev of dB around 1/3-octave mean, 200 Hz to 4 kHz, tail at 0.3 s:\n";
    for (name, ir) in &irs {
        out += &format!("{name:<26}{:>8.2} dB\n", spectral_ripple_db(&ir[0], 0.3));
    }

    out += "\nlow end: 41.2 Hz tone at 0.5 amplitude, 3 s, no harness low cut (wet level re the tone):\n";
    out += "engine                      30-120Hz dB  120-500Hz dB   AM depth 30-120Hz\n";
    let cases: Vec<(&str, Box<dyn Fn() -> Box<dyn Wet>>)> = vec![
        ("current_board_default", Box::new(|| Box::new(Current::new(0.5, 0.5)) as Box<dyn Wet>)),
        ("fdn8_t60_2s", Box::new(|| Box::new(Fdn8::new(2.0, 0.4, true)) as Box<dyn Wet>)),
        ("plate_t60_2s", Box::new(move || Box::new(Plate::new(k_plate, 0.2)) as Box<dyn Wet>)),
    ];
    for (name, make) in &cases {
        let (a, b, am) = low_end(make().as_mut());
        out += &format!("{name:<26}{a:>12.1}{b:>14.1}{am:>18.2}\n");
    }

    out += "\nCPU, ns per stereo frame (release), on noise:\n";
    for (name, make) in &engines {
        let ns = ns_per_frame(make().as_mut());
        out += &format!("{name:<26}{ns:>8.1} ns  ({:.2}% of one core at 44.1 kHz)\n", ns / (1e9 / FS as f64) * 100.0);
    }

    // Renders: a two-note bass pluck, dry plus each engine's wet, with the wet level matched to the
    // board's reverb (its wet impulse-response energy), at a 0.5 wet send.
    let secs = 6.0f32;
    let n = (secs * FS) as usize;
    let mut stim = vec![0f32; n];
    for &t0 in &[0.0f32, 1.5] {
        for i in 0..(1.4 * FS) as usize {
            let t = i as f32 / FS;
            let s0 = (t0 * FS) as usize + i;
            if s0 >= n {
                break;
            }
            let env = (-2.5 * t).exp();
            let mut v = 0f32;
            for h in 1..=8 {
                v += (TAU * h as f32 * 41.2 * t).sin() / h as f32;
            }
            stim[s0] += 0.25 * env * v;
        }
    }
    let e_ref: f64 = irs[0].1[0].iter().map(|x| (*x as f64) * (*x as f64)).sum();
    for (name, ir) in &irs {
        let e: f64 = ir[0].iter().map(|x| (*x as f64) * (*x as f64)).sum();
        let g = (e_ref / e.max(1e-12)).sqrt() as f32;
        // The renders put the board's default low cut (about 190 Hz) in front of each engine.
        let mut w = with_low_cut(190.0, engines.iter().find(|(n, _)| *n == name.as_str()).unwrap().1());
        let mut wet = Vec::with_capacity(n);
        for i in 0..n {
            let o = w.frame(stim[i]);
            wet.push([o[0] * g, o[1] * g]);
        }
        let file = format!("{dir}/{name}.wav");
        let spec = hound::WavSpec { channels: 2, sample_rate: FS as u32, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut wr = hound::WavWriter::create(&file, spec).expect("wav");
        for i in 0..n {
            for c in 0..2 {
                let v = (stim[i] + 0.5 * wet[i][c]).clamp(-1.0, 1.0);
                wr.write_sample((v * 32767.0) as i16).unwrap();
            }
        }
        wr.finalize().unwrap();
    }
    let dry_file = format!("{dir}/dry_stimulus.wav");
    let spec = hound::WavSpec { channels: 2, sample_rate: FS as u32, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut wr = hound::WavWriter::create(&dry_file, spec).expect("wav");
    for i in 0..n {
        for _ in 0..2 {
            wr.write_sample((stim[i].clamp(-1.0, 1.0) * 32767.0) as i16).unwrap();
        }
    }
    wr.finalize().unwrap();

    out += &format!("\nrenders written to {dir}\n");
    let path = format!("{dir}/measurements.txt");
    std::fs::File::create(&path).and_then(|mut f| f.write_all(out.as_bytes())).expect("write");
    println!("{out}");
}
