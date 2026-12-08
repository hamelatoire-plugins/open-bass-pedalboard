//! Research prototypes for ADR 0034: how the bass synth could track notes better and sound more
//! like a bass synth. Test-only. Nothing here is wired into the plugin, and `Synth` is unchanged.
//!
//! Run the measurements with `cargo test --release synth_research -- --nocapture --test-threads=1`.
//! Set `SYNTH_RESEARCH_OUT` to a folder to write the before and after WAV renders there.

use crate::dsp::{Biquad, Coeffs, Svf};
use crate::effects::{Synth, SynthSettings};
use crate::pedals::Frame;
use std::f32::consts::TAU;
use std::time::Instant;

const SR: f32 = 48_000.0;
/// The tracker works on the 300 Hz low-passed note, decimated to 8 kHz: enough for 25 to 500 Hz.
const DEC: usize = 6;
const FS_DEC: f32 = SR / DEC as f32;
/// How often (in decimated samples) the MPM check runs: 5 ms.
const EVAL: usize = 40;
/// McLeod's clarity: a confident MPM peak is at least this high in the normalised difference.
const CLARITY: f32 = 0.9;

fn lcg(seed: &mut u32) -> f32 {
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    (*seed >> 8) as f32 / (1u32 << 24) as f32 * 2.0 - 1.0
}

/// A plucked or slapped bass note: eight harmonics with `1/k^tilt` levels and each decaying faster
/// than the one below, plus a short noise click for the attack.
#[derive(Clone, Copy, Debug)]
struct Note {
    name: &'static str,
    hz: f32,
    /// 1 is a plucked string's spectrum, 0.2 is almost a sawtooth (harmonic-heavy).
    tilt: f32,
    decay_s: f32,
    click: f32,
    /// Level of the fundamental against the rest: below 1 the second harmonic leads, as on a
    /// weak low string, which is where zero crossings count an octave high.
    fund: f32,
}

/// Silence, then the note from its onset. Returns the clip and the onset sample.
fn clip(note: Note, lead_s: f32, len_s: f32) -> (Vec<f32>, usize) {
    let lead = (lead_s * SR) as usize;
    let n = (len_s * SR) as usize;
    let mut seed = 12_345u32;
    let mut out = vec![0.0; lead + n];
    for i in 0..n {
        let t = i as f32 / SR;
        let mut v = 0.0;
        for k in 1..=8 {
            let kf = k as f32;
            let decay = note.decay_s / (1.0 + 0.3 * (kf - 1.0));
            let level = if k == 1 { note.fund } else { 1.0 };
            v += level * kf.powf(-note.tilt) * (-t / decay).exp() * (TAU * kf * note.hz * t).sin();
        }
        v += note.click * lcg(&mut seed) * (-t / 0.004).exp();
        out[lead + i] = 0.4 * v / (1.0 + note.tilt);
    }
    (out, lead)
}

fn pluck(name: &'static str, hz: f32) -> Note {
    Note { name, hz, tilt: 1.0, decay_s: 0.6, click: 0.05, fund: 1.0 }
}

/// The three low notes the brief asks about, plus harmonic-heavy and slap versions.
fn notes() -> Vec<Note> {
    vec![
        pluck("E1 pluck (41.2 Hz)", 41.2),
        pluck("A1 pluck (55 Hz)", 55.0),
        pluck("B0 pluck (30.87 Hz, 5-string)", 30.87),
        Note { name: "E1 harmonic-heavy (41.2 Hz)", hz: 41.2, tilt: 0.2, decay_s: 0.6, click: 0.05, fund: 1.0 },
        Note { name: "E1 weak fundamental (41.2 Hz)", hz: 41.2, tilt: 0.8, decay_s: 0.6, click: 0.02, fund: 0.25 },
        Note { name: "B0 weak fundamental (30.87 Hz)", hz: 30.87, tilt: 0.8, decay_s: 0.6, click: 0.02, fund: 0.25 },
        Note { name: "E1 slap (41.2 Hz)", hz: 41.2, tilt: 0.5, decay_s: 0.4, click: 0.6, fund: 1.0 },
        Note { name: "B0 slap (30.87 Hz)", hz: 30.87, tilt: 0.5, decay_s: 0.4, click: 0.6, fund: 1.0 },
    ]
}

/// The current tracker: `Synth` itself, read per sample (this includes its 4 ms glide).
fn synth_track(x: &[f32]) -> Vec<f32> {
    let mut s = Synth::new(SR);
    s.set(&SynthSettings { on: true, dry: 0.0, synth: 1.0, sens: 0.6, ctrl: 0.5, voice: 0 });
    x.iter()
        .map(|&v| {
            let mut frame: Frame = [v, 0.0];
            s.process(&mut frame, 1);
            s.freq()
        })
        .collect()
}

/// Normalised square difference (McLeod's NSDF) and its key-maximum pick. Returns (Hz, clarity).
fn mpm(buf: &[f32]) -> Option<(f32, f32)> {
    let n = buf.len() / 2;
    let mut nsdf = vec![0.0f32; n + 1];
    for (tau, slot) in nsdf.iter_mut().enumerate() {
        let (mut r, mut m) = (0.0, 0.0);
        for j in 0..n {
            let (a, b) = (buf[j], buf[j + tau]);
            r += a * b;
            m += a * a + b * b;
        }
        *slot = if m > 0.0 { 2.0 * r / m } else { 0.0 };
    }
    // The best peak of each positive region after lag 0.
    let mut peaks: Vec<(usize, f32)> = Vec::new();
    let mut t = 1;
    while t < n && nsdf[t] > 0.0 {
        t += 1;
    }
    while t < n {
        while t < n && nsdf[t] <= 0.0 {
            t += 1;
        }
        let mut best: Option<(usize, f32)> = None;
        while t < n && nsdf[t] > 0.0 {
            if best.map_or(true, |(_, v)| nsdf[t] > v) {
                best = Some((t, nsdf[t]));
            }
            t += 1;
        }
        peaks.extend(best);
    }
    let max = peaks.iter().map(|p| p.1).fold(0.0, f32::max);
    // McLeod's rule: the first peak that is at least 93 % of the highest, so an octave-down
    // (double period) peak is taken over a higher-lag one.
    let &(tau, val) = peaks.iter().find(|p| p.1 >= 0.93 * max)?;
    let (y0, y1, y2) = (nsdf[tau - 1], nsdf[tau], nsdf[tau + 1]);
    let denom = y0 - 2.0 * y1 + y2;
    let shift = if denom.abs() > 1e-9 { 0.5 * (y0 - y2) / denom } else { 0.0 };
    let period = tau as f32 + shift;
    let hz = octave_guard(buf, FS_DEC / period);
    ((25.0..=500.0).contains(&hz)).then_some((hz, val))
}

/// Goertzel power of `x` at `hz`.
fn power_at(x: &[f32], hz: f32, fs: f32) -> f32 {
    let w = TAU * hz / fs;
    let c = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f32, 0.0f32);
    for &v in x {
        let s = v + c * s1 - s2;
        s2 = s1;
        s1 = s;
    }
    s1 * s1 + s2 * s2 - c * s1 * s2
}

/// The sub-octave guard (prototype): a candidate pitch whose octave below carries at least a tenth
/// of its power in the window is that octave below. It fixes a weak fundamental under a strong
/// second harmonic, where both the zero crossings and the MPM peak lock an octave high.
fn octave_guard(win: &[f32], hz: f32) -> f32 {
    let half = hz / 2.0;
    if half < 25.0 || win.len() < 64 {
        return hz;
    }
    if power_at(win, half, FS_DEC) >= 0.1 * power_at(win, hz, FS_DEC) {
        half
    } else {
        hz
    }
}

/// The hybrid: zero crossings give a pitch at once (one period); MPM takes over whenever it is
/// confident, on a window of about three periods so it follows note changes.
fn hybrid_track(x: &[f32]) -> Vec<f32> {
    let lp = Biquad::new(Coeffs::lowpass(SR, 300.0, 0.707));
    let mut stage = [lp, lp];
    let low: Vec<f32> = x
        .iter()
        .map(|&v| {
            let a = stage[0].process(v);
            stage[1].process(a)
        })
        .collect();

    // Decimated low note, for the MPM window and the octave guard.
    let y: Vec<f32> = low.chunks(DEC).map(|c| c.iter().sum::<f32>() / DEC as f32).collect();

    // Zero-crossing pitch per sample, as Synth does it.
    let mut zc = vec![55.0f32; x.len()];
    let (mut positive, mut floor, mut since, mut hz_now) = (false, 0.0f32, 0.0f32, 55.0f32);
    for (i, &v) in low.iter().enumerate() {
        floor = (floor * 0.9995).max(v.abs() * 0.05);
        let h = floor + 1e-5;
        since += 1.0;
        if !positive && v > h {
            positive = true;
            let hz = SR / since;
            if (25.0..=500.0).contains(&hz) {
                hz_now = hz;
            }
            since = 0.0;
        } else if positive && v < -h {
            positive = false;
        }
        zc[i] = hz_now;
    }

    // The MPM result at each check (held until the next).
    let mut confident = vec![None; y.len()];
    let mut hold = None;
    for d in 1..y.len() {
        if d % EVAL == 0 {
            let zc_here = zc[(d * DEC).min(zc.len() - 1)];
            // Window: six periods of the zero-crossing pitch, 512 to 1024 samples. It must hold the
            // lag of a 25 Hz fundamental, so it can't shrink with a pitch that is an octave high.
            let w = ((6.0 * FS_DEC / zc_here).round() as usize).clamp(512, 1024);
            hold = if d >= w {
                mpm(&y[d - w..d]).and_then(|(hz, c)| (c >= CLARITY).then_some(hz))
            } else {
                None
            };
        }
        confident[d] = hold;
    }

    (0..x.len())
        .map(|i| confident.get(i / DEC).copied().flatten().unwrap_or(zc[i]))
        .collect()
}

#[derive(Debug)]
struct Metrics {
    lock_ms: Option<f32>,
    err_ms: [f32; 4],
    glitch_pct: f32,
    octave_pct: f32,
}

fn cents(a: f32, b: f32) -> f32 {
    1200.0 * (a / b).log2().abs()
}

/// Measures a track over a clip whose note starts at `onset`. `lock_ms` is the first time the
/// track is within 30 cents for 10 ms; the errors are at 10, 20, 30 and 50 ms; glitch and octave
/// errors are over 100 to 350 ms (the steady part of the note).
fn metrics(track: &[f32], onset: usize, f0: f32) -> Metrics {
    let ms = |m: usize| onset + m * (SR as usize) / 1000;
    let mut run = 0;
    let mut lock = None;
    for i in onset..track.len() {
        if cents(track[i], f0) <= 30.0 {
            run += 1;
            if run >= 480 {
                lock = Some((i + 1 - 480 - onset) as f32 * 1000.0 / SR);
                break;
            }
        } else {
            run = 0;
        }
    }
    let err_ms = [10, 20, 30, 50].map(|m| cents(track[ms(m)], f0));
    let (a, b) = (ms(100), ms(350));
    let steady = &track[a..b];
    let glitch = steady.iter().filter(|&&h| cents(h, f0) > 50.0).count();
    let octave = steady.iter().filter(|&&h| cents(h, f0) > 600.0).count();
    Metrics {
        lock_ms: lock,
        err_ms,
        glitch_pct: 100.0 * glitch as f32 / steady.len() as f32,
        octave_pct: 100.0 * octave as f32 / steady.len() as f32,
    }
}

fn report(label: &str, notes: &[Note], track: impl Fn(&[f32]) -> Vec<f32>) {
    println!("\n== {label}");
    println!("{:<32} {:>9} {:>8} {:>8} {:>8} {:>8} {:>9} {:>9}", "note", "lock ms", "10ms c", "20ms c", "30ms c", "50ms c", "glitch %", "octave %");
    for note in notes {
        let (x, onset) = clip(*note, 0.2, 0.5);
        let m = metrics(&track(&x), onset, note.hz);
        let lock = m.lock_ms.map_or("never".to_string(), |v| format!("{v:.0}"));
        println!(
            "{:<32} {:>9} {:>8.0} {:>8.0} {:>8.0} {:>8.0} {:>9.1} {:>9.1}",
            note.name, lock, m.err_ms[0], m.err_ms[1], m.err_ms[2], m.err_ms[3], m.glitch_pct, m.octave_pct
        );
    }
}

/// The cost of a track function, in milliseconds per second of audio (meaningful in release).
fn cost_ms_per_s(track: impl Fn(&[f32]) -> Vec<f32>) -> f32 {
    let (x, _) = clip(pluck("cost", 41.2), 0.0, 10.0);
    let start = Instant::now();
    let out = track(&x);
    assert!(out.iter().all(|v| v.is_finite()));
    start.elapsed().as_secs_f32() * 1000.0 / 10.0
}

#[test]
fn research_tracking_before_and_after() {
    let all = notes();
    report("current: Synth's zero crossings", &all, synth_track);
    report("hybrid: zero crossings, then MPM when confident", &all, hybrid_track);
    melody_report("current", synth_track);
    melody_report("hybrid", hybrid_track);
    println!(
        "\nCPU (release only): synth tracker {:.2} ms/s, hybrid {:.2} ms/s",
        cost_ms_per_s(synth_track),
        cost_ms_per_s(hybrid_track)
    );
}

// ------------------------------------------------------------------ ladder prototype

/// A four-pole ladder low-pass with per-stage tanh (the Moog's transistor pairs), one-sample
/// feedback delay, no oversampling. Prototype only.
#[derive(Default)]
struct Ladder {
    s: [f32; 4],
}

impl Ladder {
    fn process(&mut self, x: f32, g: f32, k: f32) -> f32 {
        let u = (x - k * self.s[3]).tanh();
        let s0 = self.s[0].tanh();
        let s1 = self.s[1].tanh();
        let s2 = self.s[2].tanh();
        self.s[0] += g * (u - s0);
        self.s[1] += g * (s0 - s1);
        self.s[2] += g * (s1 - s2);
        self.s[3] += g * (s2 - self.s[3].tanh());
        self.s[3]
    }
}

fn one_pole_g(hz: f32) -> f32 {
    1.0 - (-TAU * hz / SR).exp()
}

/// Harmonic levels of `x` at multiples of `f0`, in dB, from Goertzel: the bins from 1st to `n`th.
fn harmonics_db(x: &[f32], f0: f32, n: usize) -> Vec<f32> {
    (1..=n)
        .map(|h| {
            let w = TAU * h as f32 * f0 / SR;
            let c = 2.0 * w.cos();
            let (mut s1, mut s2) = (0.0f32, 0.0f32);
            for &v in x {
                let s = v + c * s1 - s2;
                s2 = s1;
                s1 = s;
            }
            let re = s1 - s2 * w.cos();
            let im = s2 * w.sin();
            let amp = 2.0 * (re * re + im * im).sqrt() / x.len() as f32;
            20.0 * amp.max(1e-9).log10()
        })
        .collect()
}

#[test]
fn research_ladder_against_svf() {
    // A 55 Hz sawtooth, 1 second, through each filter at 300 Hz and high resonance.
    let saw: Vec<f32> = (0..SR as usize)
        .map(|i| 0.5 * (2.0 * ((i as f32 * 55.0 / SR) % 1.0) - 1.0))
        .collect();
    println!("\n== ladder (tanh, four poles) against SVF, saw at 55 Hz, cutoff 300 Hz");
    for drive in [0.5f32, 1.0, 2.0] {
        let driven: Vec<f32> = saw.iter().map(|v| v * drive).collect();
        let mut svf = Svf::default();
        let svf_out: Vec<f32> = driven.iter().map(|&v| svf.lowpass(v, SR, 300.0, 3.0)).collect();
        let mut ladder = Ladder::default();
        let g = one_pole_g(300.0);
        let lad_out: Vec<f32> = driven.iter().map(|&v| ladder.process(v, g, 2.5)).collect();
        let h_svf = harmonics_db(&svf_out[SR as usize / 2..], 55.0, 8);
        let h_lad = harmonics_db(&lad_out[SR as usize / 2..], 55.0, 8);
        println!("drive {drive} (dB relative to h1):");
        println!("  SVF    h1..h8: {}", fmt_db(&rel(&h_svf)));
        println!("  ladder h1..h8: {}", fmt_db(&rel(&h_lad)));
    }
    // Stability: self-resonance (k = 3.9) must stay bounded and finite.
    let mut ladder = Ladder::default();
    let g = one_pole_g(300.0);
    let mut peak = 0.0f32;
    for i in 0..SR as usize {
        let v = ladder.process(if i == 0 { 0.5 } else { 0.0 }, g, 3.9);
        assert!(v.is_finite());
        peak = peak.max(v.abs());
    }
    println!("ladder at k = 3.9, impulse peak {peak:.3}, finite and bounded over 1 s");
    let start = Instant::now();
    let mut l = Ladder::default();
    let mut acc = 0.0;
    for i in 0..(10 * SR as usize) {
        acc += l.process(0.1 * ((i % 100) as f32 / 100.0), g, 2.5);
    }
    let ladder_ms = start.elapsed().as_secs_f32() * 1000.0 / 10.0;
    let start = Instant::now();
    let mut s = Svf::default();
    for i in 0..(10 * SR as usize) {
        acc += s.lowpass(0.1 * ((i % 100) as f32 / 100.0), SR, 300.0, 3.0);
    }
    let svf_ms = start.elapsed().as_secs_f32() * 1000.0 / 10.0;
    assert!(acc.is_finite());
    println!("CPU (release only): ladder {ladder_ms:.2} ms/s, SVF {svf_ms:.2} ms/s");
}

fn rel(v: &[f32]) -> Vec<f32> {
    v.iter().map(|d| d - v[0]).collect()
}

/// Between notes: a melody of plucks with a note change every 0.8 s. Reports each note's steady
/// glitch and octave errors (100 to 700 ms into it), so changes and the next note's start count.
fn melody_report(label: &str, track: impl Fn(&[f32]) -> Vec<f32>) {
    let seq = [pluck("", 41.2), pluck("", 55.0), pluck("", 30.87), pluck("", 41.2)];
    let mut x = Vec::new();
    for note in seq {
        x.extend(clip(note, 0.0, 0.8).0);
    }
    let out = track(&x);
    println!("
== {label}: melody E1 A1 B0 E1, steady part of each note");
    for (k, note) in seq.iter().enumerate() {
        let (a, b) = (k * 38_400 + 4_800, k * 38_400 + 33_600);
        let seg = &out[a..b];
        let glitch = seg.iter().filter(|&&h| cents(h, note.hz) > 50.0).count();
        let octave = seg.iter().filter(|&&h| cents(h, note.hz) > 600.0).count();
        println!("  {:>5.2} Hz: glitch {:>5.1} %, octave {:>5.1} %", note.hz, 100.0 * glitch as f32 / seg.len() as f32, 100.0 * octave as f32 / seg.len() as f32);
    }
}

fn fmt_db(v: &[f32]) -> String {
    v.iter().map(|d| format!("{d:6.1}")).collect::<Vec<_>>().join(" ")
}

// ------------------------------------------------------------------ renders

/// A sawtooth voice driven by a pitch track (per sample), through a plucked envelope-swept filter.
/// `ladder` picks the tanh ladder instead of the SVF.
fn voice(track: &[f32], ladder: bool) -> Vec<f32> {
    let mut phase = 0.0f32;
    let mut svf = Svf::default();
    let mut lad = Ladder::default();
    track
        .iter()
        .enumerate()
        .map(|(i, &hz)| {
            let dt = (hz / SR).min(0.5);
            let naive = 2.0 * phase - 1.0;
            let blep = poly_blep(phase, dt);
            phase = (phase + dt).fract();
            let t = i as f32 / SR;
            let cutoff = 150.0 + 1500.0 * (-t / 0.15).exp();
            let raw = (naive - blep) * 0.5;
            if ladder {
                lad.process(raw, one_pole_g(cutoff), 2.0)
            } else {
                svf.lowpass(raw, SR, cutoff, 3.0)
            }
        })
        .collect()
}

fn poly_blep(t: f32, dt: f32) -> f32 {
    if t < dt {
        let t = t / dt;
        2.0 * t - t * t - 1.0
    } else if t > 1.0 - dt {
        let t = (t - 1.0) / dt;
        t * t + 2.0 * t + 1.0
    } else {
        0.0
    }
}

fn write_wav(dir: &str, name: &str, x: &[f32]) {
    let spec = hound::WavSpec { channels: 1, sample_rate: SR as u32, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(format!("{dir}/{name}.wav"), spec).expect("wav");
    for &v in x {
        w.write_sample((v.clamp(-1.0, 1.0) * 32767.0) as i16).expect("sample");
    }
    w.finalize().expect("finalize");
}

#[test]
fn research_renders() {
    let Ok(dir) = std::env::var("SYNTH_RESEARCH_OUT") else {
        return;
    };
    // The melody: E1, A1, B0 and E1 plucks, each 0.8 s, one after another.
    let mut melody = Vec::new();
    for note in [pluck("", 41.2), pluck("", 55.0), pluck("", 30.87), pluck("", 41.2)] {
        let (x, _) = clip(note, 0.0, 0.8);
        melody.extend(x);
    }
    let zc = synth_track(&melody);
    let hy = hybrid_track(&melody);
    write_wav(&dir, "before_synth_voice0", &run_synth(&melody));
    write_wav(&dir, "before_zc_track_svf", &voice(&zc, false));
    write_wav(&dir, "after_hybrid_track_svf", &voice(&hy, false));
    write_wav(&dir, "after_hybrid_track_ladder", &voice(&hy, true));
    println!("renders written to {dir}");
}

fn run_synth(x: &[f32]) -> Vec<f32> {
    let mut s = Synth::new(SR);
    s.set(&SynthSettings { on: true, dry: 0.0, synth: 1.0, sens: 0.6, ctrl: 0.5, voice: 0 });
    x.iter()
        .map(|&v| {
            let mut frame: Frame = [v, 0.0];
            s.process(&mut frame, 1);
            frame[0]
        })
        .collect()
}

