//! The effects added beside the first seven pedals (ADR 0018): tuner, synth, fuzz, noise gate,
//! phaser, flanger, tremolo, reverb, wah and freeze, and the bitcrusher (ADR 0025). Each follows the same shape as the pedals
//! in `pedals.rs`: a `set` once a block, a `process` on one frame, and a footswitch fade. All
//! memory is allocated in `new`.

use crate::analogue::{ln_cosh, Adaa};
use crate::oversampling::{Aligned, Oversampler};
use crate::analyzer::Analyzer;
use crate::crusher::{period_for_hz, Crusher, Settings as CrusherSettings};
use crate::dsp::{db_to_gain, flush, one_pole, Biquad, Coeffs, DelayLine, Fade, Svf, Svf2, Trail};
use crate::pedals::{drive_gain, Frame, MAX_CHANNELS};
use crate::stretch_fit::StretchFit;
use nice_plug::prelude::Enum;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

fn mono(frame: &Frame, n: usize) -> f32 {
    frame[..n].iter().sum::<f32>() / n.max(1) as f32
}

/// A sine LFO's phase, advanced by one sample.
fn advance(phase: &mut f32, rate_hz: f32, sr: f32) {
    *phase = (*phase + rate_hz / sr).fract();
}

// ----------------------------------------------------------------------- tuner

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TunerSettings {
    pub on: bool,
    /// Silence the output while the tuner is on, as a tuner pedal does.
    pub mute: bool,
    /// The A4 the readout is measured against, in Hz (ADR 0049): 430 to 450, 440 by default.
    pub reference_hz: f32,
}

/// Analyses in a row on one note before the stretch fit runs: 0.4 s at 60 analyses a second.
const FIT_AFTER: usize = 24;
/// Then the stretch fit runs every this many analyses: twice a second.
const FIT_EVERY: usize = 30;

pub struct Tuner {
    pub(crate) fade: Fade,
    /// The fast needle (ADR 0026), from `analyzer.rs` and `pitch.rs`, unchanged.
    analyzer: Analyzer,
    /// The stretch fit's cents readout (ADR 0049), beside the needle.
    fit: StretchFit,
    mute: bool,
    on: bool,
    reference_hz: f32,
    /// Analyses in a row that read the same note, and that note's last reading (0 for none).
    steady: usize,
    last_hz: f32,
    /// The stretch fit's note in Hz, or 0 before the lock or with none.
    fit_hz: f32,
}

impl Tuner {
    pub fn new(sr: f32) -> Self {
        Self {
            fade: Fade::new(false, sr),
            analyzer: Analyzer::new(sr),
            fit: StretchFit::new(sr),
            mute: true,
            on: false,
            reference_hz: 440.0,
            steady: 0,
            last_hz: 0.0,
            fit_hz: 0.0,
        }
    }

    pub fn set(&mut self, s: &TunerSettings) {
        self.fade.set(s.on);
        if s.on != self.on {
            // A change of state starts the readout afresh, so no window from before is used.
            self.clear_fit();
            self.fit.reset();
        }
        self.mute = s.mute;
        self.on = s.on;
        self.reference_hz = s.reference_hz;
    }

    /// The note being played, in Hz, or 0 with no clear note or the tuner off.
    pub fn freq(&self) -> f32 {
        if self.on {
            self.analyzer.freq().unwrap_or(0.0)
        } else {
            0.0
        }
    }

    /// The stretch fit's note in Hz, or 0 until a note has been steady for 0.4 s, or with the
    /// tuner off.
    pub fn fit_hz(&self) -> f32 {
        if self.on {
            self.fit_hz
        } else {
            0.0
        }
    }

    /// The A4 the readout is measured against, in Hz.
    pub fn reference_hz(&self) -> f32 {
        self.reference_hz
    }

    pub fn process(&mut self, frame: &mut Frame, n: usize) {
        let fade = self.fade.next();
        if fade == 0.0 {
            return;
        }
        // It listens to what comes into it, and passes it on unless muted.
        let x = mono(frame, n);
        self.fit.push(x);
        if self.analyzer.push(x) {
            self.after_analysis();
        }
        if self.mute {
            for x in &mut frame[..n] {
                *x -= *x * fade;
            }
        }
    }

    /// Runs after each fast analysis: counts how long the note has held, and once it has held
    /// for a full window, runs the stretch fit now and then.
    fn after_analysis(&mut self) {
        let Some(hz) = self.analyzer.freq() else {
            self.clear_fit();
            return;
        };
        let same = self.last_hz > 0.0 && (hz / self.last_hz).log2().abs() < 1.0 / 12.0;
        self.steady = if same { self.steady + 1 } else { 1 };
        self.last_hz = hz;
        if self.steady < FIT_AFTER {
            self.fit_hz = 0.0;
        } else if (self.steady - FIT_AFTER) % FIT_EVERY == 0 {
            self.fit_hz = self.fit.estimate(hz).unwrap_or(0.0);
        }
    }

    fn clear_fit(&mut self) {
        self.steady = 0;
        self.last_hz = 0.0;
        self.fit_hz = 0.0;
    }

    pub fn reset(&mut self) {
        self.analyzer.reset();
        self.fit.reset();
        self.clear_fit();
    }
}

// ----------------------------------------------------------------------- synth

/// The synth's voices. The order is saved in sessions (as the Type parameter's variants), so
/// add new ones at the end.
pub const SYNTH_VOICES: usize = 11;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Wave {
    Saw,
    Square,
    Pulse,
    Sine,
}

/// How each voice is built from the same parts.
#[derive(Clone, Copy, Debug)]
struct Voice {
    wave: Wave,
    /// Octaves below the note.
    octave_down: i32,
    /// A second oscillator this many cents above the first, or 0 for none.
    detune_cents: f32,
    /// A square one octave below, mixed in at this level.
    sub: f32,
    /// How far the playing strength moves the cutoff, in octaves (negative closes it).
    env_octaves: f32,
    resonance: f32,
    /// Ctrl is the speed of an LFO on the cutoff instead of the cutoff itself.
    lfo: bool,
    /// Ctrl is a glide time between notes instead of the cutoff.
    glide: bool,
    /// No filter at all: raw and buzzy.
    raw: bool,
}

const VOICES: [Voice; SYNTH_VOICES] = [
    // Saw: a classic filtered saw that opens as you dig in.
    Voice { wave: Wave::Saw, octave_down: 0, detune_cents: 0.0, sub: 0.0, env_octaves: 3.0, resonance: 1.5, lfo: false, glide: false, raw: false },
    // Square: hollow and round.
    Voice { wave: Wave::Square, octave_down: 0, detune_cents: 0.0, sub: 0.0, env_octaves: 2.5, resonance: 1.2, lfo: false, glide: false, raw: false },
    // Sub pulse: a narrow pulse an octave down, for weight.
    Voice { wave: Wave::Pulse, octave_down: 1, detune_cents: 0.0, sub: 0.0, env_octaves: 2.0, resonance: 1.0, lfo: false, glide: false, raw: false },
    // Twin saw: two saws a little apart, wide and thick.
    Voice { wave: Wave::Saw, octave_down: 0, detune_cents: 12.0, sub: 0.0, env_octaves: 2.5, resonance: 1.2, lfo: false, glide: false, raw: false },
    // Octave stack: a saw with a square sub.
    Voice { wave: Wave::Saw, octave_down: 0, detune_cents: 0.0, sub: 0.8, env_octaves: 2.5, resonance: 1.4, lfo: false, glide: false, raw: false },
    // Squelch: a big resonant sweep.
    Voice { wave: Wave::Saw, octave_down: 0, detune_cents: 0.0, sub: 0.0, env_octaves: 4.5, resonance: 7.0, lfo: false, glide: false, raw: false },
    // Wobble: the cutoff swings on an LFO.
    Voice { wave: Wave::Square, octave_down: 0, detune_cents: 0.0, sub: 0.5, env_octaves: 0.0, resonance: 4.0, lfo: true, glide: false, raw: false },
    // Chip: a raw square, no filter.
    Voice { wave: Wave::Square, octave_down: 0, detune_cents: 0.0, sub: 0.0, env_octaves: 0.0, resonance: 0.7, lfo: false, glide: false, raw: true },
    // Sweep down: the filter closes as you play harder.
    Voice { wave: Wave::Saw, octave_down: 0, detune_cents: 0.0, sub: 0.0, env_octaves: -3.0, resonance: 3.0, lfo: false, glide: false, raw: false },
    // Glide: a saw that slides between notes.
    Voice { wave: Wave::Saw, octave_down: 0, detune_cents: 0.0, sub: 0.3, env_octaves: 2.0, resonance: 1.5, lfo: false, glide: true, raw: false },
    // Ghost: a soft sine an octave down.
    Voice { wave: Wave::Sine, octave_down: 1, detune_cents: 0.0, sub: 0.0, env_octaves: 1.0, resonance: 0.8, lfo: false, glide: false, raw: false },
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SynthSettings {
    pub on: bool,
    pub dry: f32,
    pub synth: f32,
    /// How much playing strength opens the synth and its filter, 0 to 1.
    pub sens: f32,
    /// The cutoff, or the LFO speed for Wobble, or the glide time for Glide, 0 to 1.
    pub ctrl: f32,
    pub voice: usize,
}

/// A polyBLEP correction for a step at phase 0, so the saw and square don't alias much.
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

fn oscillator(wave: Wave, phase: f32, dt: f32) -> f32 {
    match wave {
        Wave::Saw => 2.0 * phase - 1.0 - poly_blep(phase, dt),
        Wave::Square | Wave::Pulse => {
            let width = if wave == Wave::Pulse { 0.25 } else { 0.5 };
            let naive = if phase < width { 1.0 } else { -1.0 };
            naive + poly_blep(phase, dt) - poly_blep((phase + 1.0 - width).fract(), dt)
        }
        Wave::Sine => (TAU * phase).sin(),
    }
}

/// The longest window the MPM pitch check reads, in decimated samples.
const MPM_RING: usize = 1024;
const MPM_MIN_WINDOW: usize = 512;
/// The note is under 500 Hz, so the MPM check works on about 8 kHz (ADR 0034).
const MPM_RATE: f32 = 8_000.0;
/// How often the MPM check runs (ADR 0034 measured 5 ms at about 67 ms of CPU per second).
const MPM_EVERY_S: f32 = 0.010;
/// McLeod's clarity: a confident MPM peak is at least this high in the normalised difference.
const MPM_CLARITY: f32 = 0.9;

/// The MPM pitch check (McLeod's NSDF with the key-maximum rule and a sub-octave guard, ADR 0034).
/// It keeps its own buffers, allocated in `new`, so `process` allocates nothing.
struct Mpm {
    /// The last `MPM_RING` decimated samples of the low-passed note, and where the next one goes.
    ring: Vec<f32>,
    head: usize,
    win: Vec<f32>,
    prefix: Vec<f32>,
    nsdf: Vec<f32>,
    peaks: Vec<(usize, f32)>,
    /// The decimation factor, the decimated rate, and the decimated samples between checks.
    dec: usize,
    fs: f32,
    every: usize,
    dec_sum: f32,
    dec_count: usize,
    decimated: usize,
    /// The last confident pitch, or none, until the next check.
    held: Option<f32>,
}

impl Mpm {
    fn new(sr: f32) -> Self {
        let dec = (sr / MPM_RATE).round().max(1.0) as usize;
        let fs = sr / dec as f32;
        Self {
            ring: vec![0.0; MPM_RING],
            head: 0,
            win: vec![0.0; MPM_RING],
            prefix: vec![0.0; MPM_RING + 1],
            nsdf: vec![0.0; MPM_RING / 2 + 1],
            peaks: Vec::with_capacity(MPM_RING / 2 + 1),
            dec,
            fs,
            every: ((MPM_EVERY_S * fs).round() as usize).max(1),
            dec_sum: 0.0,
            dec_count: 0,
            decimated: 0,
            held: None,
        }
    }

    fn reset(&mut self) {
        self.ring.fill(0.0);
        self.head = 0;
        self.dec_sum = 0.0;
        self.dec_count = 0;
        self.decimated = 0;
        self.held = None;
    }

    /// Takes one low-passed sample. `zc_hz` is the zero-crossing pitch, which sets the window.
    fn push(&mut self, low: f32, zc_hz: f32) {
        self.dec_sum += low;
        self.dec_count += 1;
        if self.dec_count < self.dec {
            return;
        }
        self.ring[self.head] = self.dec_sum / self.dec as f32;
        self.head = (self.head + 1) % MPM_RING;
        self.dec_sum = 0.0;
        self.dec_count = 0;
        self.decimated += 1;
        if self.decimated % self.every == 0 {
            // Six periods of the zero-crossing pitch, 512 to 1024 samples. It must hold the lag of a
            // 25 Hz fundamental, so it can't shrink with a pitch that is an octave high.
            let window = ((6.0 * self.fs / zc_hz).round() as usize).clamp(MPM_MIN_WINDOW, MPM_RING);
            self.held = if self.decimated >= window { self.check(window) } else { None };
        }
    }

    fn check(&mut self, w: usize) -> Option<f32> {
        for k in 0..w {
            self.win[k] = self.ring[(self.head + MPM_RING - w + k) % MPM_RING];
        }
        let (hz, clarity) = mpm_pick(&self.win[..w], self.fs, &mut self.prefix, &mut self.nsdf, &mut self.peaks)?;
        (clarity >= MPM_CLARITY).then_some(hz)
    }
}

/// McLeod's pick on one window: the first NSDF peak at least 93 % of the highest, refined to a
/// fraction of a lag, then the sub-octave guard. Returns (Hz, clarity) or none.
fn mpm_pick(buf: &[f32], fs: f32, prefix: &mut [f32], nsdf: &mut [f32], peaks: &mut Vec<(usize, f32)>) -> Option<(f32, f32)> {
    let w = buf.len();
    let n = w / 2;
    // Prefix sums of the squares, so each lag's energy is two differences, not a second sum.
    prefix[0] = 0.0;
    for i in 0..w {
        prefix[i + 1] = prefix[i] + buf[i] * buf[i];
    }
    let head_energy = prefix[n];
    for (tau, slot) in nsdf.iter_mut().enumerate().take(n + 1) {
        let mut r = 0.0;
        for j in 0..n {
            r += buf[j] * buf[j + tau];
        }
        let m = head_energy + prefix[n + tau] - prefix[tau];
        *slot = if m > 0.0 { 2.0 * r / m } else { 0.0 };
    }
    // The best peak of each positive region after lag 0.
    peaks.clear();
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
    // The first peak that is at least 93 % of the highest, so an octave-down (double period) peak
    // is taken over a higher-lag one.
    let &(tau, val) = peaks.iter().find(|p| p.1 >= 0.93 * max)?;
    let (y0, y1, y2) = (nsdf[tau - 1], nsdf[tau], nsdf[tau + 1]);
    let denom = y0 - 2.0 * y1 + y2;
    let shift = if denom.abs() > 1e-9 { 0.5 * (y0 - y2) / denom } else { 0.0 };
    let hz = octave_guard(buf, fs / (tau as f32 + shift), fs);
    ((SYNTH_MIN_HZ..=SYNTH_MAX_HZ).contains(&hz)).then_some((hz, val))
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

/// The sub-octave guard: a pitch whose octave below carries at least a tenth of its power in the
/// window is that octave below. It fixes a weak fundamental under a strong second harmonic, where
/// the zero crossings and the MPM peak both lock an octave high.
fn octave_guard(win: &[f32], hz: f32, fs: f32) -> f32 {
    let half = hz / 2.0;
    if half < SYNTH_MIN_HZ || win.len() < 64 {
        return hz;
    }
    if power_at(win, half, fs) >= 0.1 * power_at(win, hz, fs) {
        half
    } else {
        hz
    }
}

/// A monophonic bass synth: it follows the note's pitch, from its zero crossings for the first
/// period and then from an MPM check that is steadier on a weak fundamental (ADR 0034), and plays
/// an oscillator through an envelope-swept filter, at the note's own dynamics.
pub struct Synth {
    pub(crate) fade: Fade,
    sr: f32,
    track: [Biquad; 2],
    positive: bool,
    floor: f32,
    since_crossing: f32,
    /// The zero-crossing pitch, and the MPM check that takes over when it is confident.
    zc_hz: f32,
    mpm: Mpm,
    /// The pitch the tracker follows before the oscillator's glide, and where the oscillator is.
    target_hz: f32,
    freq_hz: f32,
    phase: [f32; 3],
    env: f32,
    attack: f32,
    release: f32,
    lfo: f32,
    filter: Svf,
    settings: SynthSettings,
}

pub const SYNTH_MIN_HZ: f32 = 25.0;
pub const SYNTH_MAX_HZ: f32 = 500.0;

impl Synth {
    pub fn new(sr: f32) -> Self {
        let lp = Biquad::new(Coeffs::lowpass(sr, 300.0, 0.707));
        Self {
            fade: Fade::new(false, sr),
            sr,
            track: [lp, lp],
            positive: false,
            floor: 0.0,
            since_crossing: 0.0,
            zc_hz: 55.0,
            mpm: Mpm::new(sr),
            target_hz: 55.0,
            freq_hz: 55.0,
            phase: [0.0; 3],
            env: 0.0,
            attack: one_pole(sr, 0.002),
            release: one_pole(sr, 0.05),
            lfo: 0.0,
            filter: Svf::default(),
            settings: SynthSettings { on: false, dry: 0.0, synth: 1.0, sens: 0.5, ctrl: 0.5, voice: 0 },
        }
    }

    pub fn set(&mut self, s: &SynthSettings) {
        self.fade.set(s.on);
        self.settings = *s;
    }

    /// The pitch the synth is playing, in Hz.
    pub fn freq(&self) -> f32 {
        self.freq_hz
    }

    /// The pitch the tracker follows, in Hz, before the oscillator's glide.
    pub fn tracked_hz(&self) -> f32 {
        self.target_hz
    }

    pub fn process(&mut self, frame: &mut Frame, n: usize) {
        let fade = self.fade.next();
        if fade == 0.0 {
            return;
        }
        let s = self.settings;
        let voice = VOICES[s.voice.min(SYNTH_VOICES - 1)];
        let x = mono(frame, n);

        // Pitch: the time between upward zero crossings of the low-passed note.
        let first = self.track[0].process(x);
        let low = self.track[1].process(first);
        self.floor = flush(self.floor * 0.9995).max(low.abs() * 0.05);
        let h = self.floor + 1e-5;
        self.since_crossing += 1.0;
        if !self.positive && low > h {
            self.positive = true;
            let hz = self.sr / self.since_crossing;
            if (SYNTH_MIN_HZ..=SYNTH_MAX_HZ).contains(&hz) {
                self.zc_hz = hz;
            }
            self.since_crossing = 0.0;
        } else if self.positive && low < -h {
            self.positive = false;
        }
        // The MPM check takes over from the zero crossings once it is confident (ADR 0034).
        self.mpm.push(low, self.zc_hz);
        self.target_hz = self.mpm.held.unwrap_or(self.zc_hz);
        let glide_s = if voice.glide { 0.005 + s.ctrl * 0.4 } else { 0.004 };
        self.freq_hz += (self.target_hz - self.freq_hz) * one_pole(self.sr, glide_s);

        // Dynamics: the synth follows the note's level, and Sens sets how much it takes.
        let coeff = if x.abs() > self.env { self.attack } else { self.release };
        self.env = flush(self.env + coeff * (x.abs() - self.env));
        // Below about -60 dB the note has stopped: the synth goes silent instead of hissing on.
        let strength = if self.env < 1e-3 { 0.0 } else { (self.env * (2.0 + s.sens * 30.0)).min(1.0) };

        // Oscillators.
        let f = self.freq_hz / 2f32.powi(voice.octave_down);
        let freqs = [f, f * 2f32.powf(voice.detune_cents / 1200.0), f * 0.5];
        let mut tone = 0.0;
        for (i, (phase, hz)) in self.phase.iter_mut().zip(freqs).enumerate() {
            let dt = (hz / self.sr).min(0.5);
            let level = match i {
                0 => 1.0,
                1 if voice.detune_cents != 0.0 => 0.8,
                2 => voice.sub,
                _ => 0.0,
            };
            if level > 0.0 {
                let wave = if i == 2 { Wave::Square } else { voice.wave };
                tone += level * oscillator(wave, *phase, dt);
            }
            *phase = (*phase + dt).fract();
        }

        // Filter.
        let wet = if voice.raw {
            tone * 0.35
        } else {
            let base = if voice.lfo || voice.glide { 400.0 } else { 80.0 * 40f32.powf(s.ctrl) };
            let mut octaves = voice.env_octaves * strength;
            if voice.lfo {
                advance(&mut self.lfo, 0.5 + s.ctrl * 7.5, self.sr);
                octaves += 2.5 * (0.5 + 0.5 * (self.lfo * TAU).sin());
            }
            let cutoff = (base * 2f32.powf(octaves)).clamp(40.0, self.sr * 0.4);
            self.filter.lowpass(tone, self.sr, cutoff, voice.resonance) * 0.5 / voice.resonance.sqrt().max(1.0)
        };
        let synth = wet * strength * s.synth;
        for v in &mut frame[..n] {
            let out = *v * s.dry + synth;
            *v += (out - *v) * fade;
        }
    }

    pub fn reset(&mut self) {
        for b in &mut self.track {
            b.reset();
        }
        self.mpm.reset();
        self.filter.reset();
        self.env = 0.0;
        self.positive = false;
        self.since_crossing = 0.0;
    }
}

// ------------------------------------------------------------------------ fuzz

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FuzzSettings {
    pub on: bool,
    pub fuzz: f32,
    pub tone: f32,
    /// Clean low end under the fuzz (below `FUZZ_CLEAN_LOWS_HZ`), 0 to 1, so the bass's
    /// fundamental stays solid however hard the fuzz is pushed.
    pub blend: f32,
    pub level_db: f32,
    /// How far the note's own level sags the clipper's operating point, 0 to 1 (ADR 0036). At 0
    /// the clipper is the static curve it always was.
    pub bias: f32,
}

/// The most the bias can move the clipper's operating point, in units of its recent output
/// (ADR 0036). At this value the folded 4th harmonic costs about 6 dB, which `FUZZ_ANTIALIAS_HZ`
/// brings back under the static fuzz's level (see `fuzz_bias_does_not_alias_more_than_the_clean_fuzz`).
pub const FUZZ_BIAS_MAX: f32 = 0.15;
/// Low-passes the clipper's output so the even harmonics the bias adds fold back quieter (ADR 0036).
pub const FUZZ_ANTIALIAS_HZ: f32 = 9_000.0;
/// The coupling capacitor's charge rises fast on a loud note and bleeds back slowly (ADR 0036).
pub const FUZZ_BIAS_RISE_S: f32 = 0.005;
pub const FUZZ_BIAS_FALL_S: f32 = 0.25;

/// The fuzz's gain for a Fuzz setting.
pub fn fuzz_gain(fuzz: f32) -> f32 {
    3.0 * 100f32.powf(fuzz)
}

/// The fuzz's clipper: soft on one side and hard on the other, like a transistor fuzz.
pub fn fuzz_curve(x: f32) -> f32 {
    if x > 0.0 {
        (1.4 * x).tanh()
    } else {
        (x * 1.1).max(-0.75)
    }
}

/// An antiderivative of `fuzz_curve` that is 0 at 0, for anti-aliasing (ADR 0025). The negative
/// side is linear, so past its clip (where `fuzz_curve` is flat) the antiderivative is a line.
pub fn fuzz_antiderivative(x: f32) -> f32 {
    if x > 0.0 {
        ln_cosh(1.4 * x) / 1.4
    } else {
        // The negative side: 1.1 x, clipped flat at -0.75.
        let knee = -0.75 / 1.1;
        if x >= knee {
            0.55 * x * x
        } else {
            0.55 * knee * knee - 0.75 * (x - knee)
        }
    }
}

/// The clean blend is low-passed here: fuzz above, clean fundamental below.
pub const FUZZ_CLEAN_LOWS_HZ: f32 = 250.0;

pub fn fuzz_tone_hz(tone: f32) -> f32 {
    500.0 * 16f32.powf(tone)
}

pub struct Fuzz {
    pub(crate) fade: Fade,
    sr: f32,
    dc: [Biquad; MAX_CHANNELS],
    tone: [Biquad; MAX_CHANNELS],
    lows: [[Biquad; 2]; MAX_CHANNELS],
    /// Oversamples the clipper at 2x with ADAA (ADR 0053): the wet path is `OVERSAMPLE_LATENCY` late.
    os: [Oversampler; MAX_CHANNELS],
    /// The dry path, delayed to line up with the wet one for the blend.
    dry: [Aligned; MAX_CHANNELS],
    gain: f32,
    blend: f32,
    level: f32,
    /// The bias's operating-point shift per unit of charge, and its per-sample charge rates.
    bias_k: f32,
    bias_rise: f32,
    bias_fall: f32,
    /// The coupling capacitor's charge per channel, following the clipper's output level.
    charge: [f32; MAX_CHANNELS],
    /// Low-passes the clipper's output so the folded harmonics the bias adds sit lower (ADR 0036).
    anti: [Biquad; MAX_CHANNELS],
}

impl Fuzz {
    pub fn new(sr: f32) -> Self {
        Self {
            fade: Fade::new(false, sr),
            sr,
            // Low enough not to tilt a low B's square wave.
            dc: [Biquad::new(Coeffs::highpass(sr, 8.0, 0.707)); MAX_CHANNELS],
            tone: [Biquad::new(Coeffs::PASS); MAX_CHANNELS],
            lows: [[Biquad::new(Coeffs::lowpass(sr, FUZZ_CLEAN_LOWS_HZ, 0.707)); 2]; MAX_CHANNELS],
            os: [Oversampler::new(); MAX_CHANNELS],
            dry: [Aligned::default(); MAX_CHANNELS],
            gain: 10.0,
            blend: 0.0,
            level: 1.0,
            bias_k: 0.0,
            bias_rise: 1.0 - (-1.0 / (FUZZ_BIAS_RISE_S * sr)).exp(),
            bias_fall: 1.0 - (-1.0 / (FUZZ_BIAS_FALL_S * sr)).exp(),
            charge: [0.0; MAX_CHANNELS],
            anti: [Biquad::new(Coeffs::lowpass(sr, FUZZ_ANTIALIAS_HZ, 0.707)); MAX_CHANNELS],
        }
    }

    pub fn set(&mut self, s: &FuzzSettings) {
        self.fade.set(s.on);
        self.gain = fuzz_gain(s.fuzz);
        self.blend = s.blend;
        self.level = db_to_gain(s.level_db) * 0.6;
        self.bias_k = FUZZ_BIAS_MAX * s.bias;
        let tone = Coeffs::lowpass(self.sr, fuzz_tone_hz(s.tone), 0.707);
        for t in &mut self.tone {
            t.set(tone);
        }
    }

    pub fn process(&mut self, frame: &mut Frame, n: usize) {
        let fade = self.fade.next();
        if fade == 0.0 {
            return;
        }
        for (c, x) in frame[..n].iter_mut().enumerate() {
            // The operating point moves with the charge, so a loud note shifts the clipper and a
            // decaying one lets it relax, which is the fuzz's sputter (ADR 0036). Bias 0 leaves
            // the input alone.
            let u = *x * self.gain - self.bias_k * self.charge[c];
            let clipped = self.os[c].process(u, fuzz_curve, fuzz_antiderivative);
            let r = clipped.abs();
            let k = if r > self.charge[c] { self.bias_rise } else { self.bias_fall };
            self.charge[c] += (r - self.charge[c]) * k;
            let fuzzed = self.anti[c].process(self.tone[c].process(self.dc[c].process(clipped)));
            let dry = self.dry[c].process(*x);
            let first = self.lows[c][0].process(dry);
            let clean_lows = self.lows[c][1].process(first);
            let out = fuzzed * self.level + clean_lows * self.blend * 1.5;
            *x += (out - *x) * fade;
        }
    }

    pub fn reset(&mut self) {
        for b in self.dc.iter_mut().chain(&mut self.tone).chain(self.lows.iter_mut().flatten()) {
            b.reset();
        }
        for o in &mut self.os {
            o.reset();
        }
        for d in &mut self.dry {
            d.reset();
        }
        self.charge = [0.0; MAX_CHANNELS];
        for b in &mut self.anti {
            b.reset();
        }
    }
}

// ------------------------------------------------------------------------ gate

/// The mains hum the gate's detector can be told to ignore (ADR 0039). Off leaves it as it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateMains {
    Off,
    Fifty,
    Sixty,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GateSettings {
    pub on: bool,
    pub threshold_db: f32,
    pub release_ms: f32,
    /// How far a closed gate drops, in dB (ADR 0039). At `GATE_SILENCE_DB` it is silent.
    pub range_db: f32,
    /// How long the gate stays open after the level falls under the close threshold, in ms (ADR 0039).
    pub hold_ms: f32,
    pub mains: GateMains,
}

/// How far under the threshold the level has to fall before the gate closes, so it doesn't
/// chatter on a note that hovers at the threshold.
pub const GATE_HYSTERESIS_DB: f32 = 6.0;

/// The range at which a closed gate is exactly silent, as the gate always was (ADR 0039).
pub const GATE_SILENCE_DB: f32 = -80.0;

/// The detector's peak window: 25 one-millisecond blocks, longer than the 24 ms period of a
/// 41 Hz low E, so the peak doesn't ripple between cycles and chatter (ADR 0039).
const GATE_WINDOW_BLOCKS: usize = 25;

/// The detector's filters for one channel: a 30 Hz high-pass and two notches at the mains
/// frequency and its second harmonic. Only the detector hears them (ADR 0039).
#[derive(Clone, Copy)]
struct MainsFilter {
    high: Biquad,
    notch_a: Biquad,
    notch_b: Biquad,
}

impl MainsFilter {
    fn new() -> Self {
        Self { high: Biquad::new(Coeffs::PASS), notch_a: Biquad::new(Coeffs::PASS), notch_b: Biquad::new(Coeffs::PASS) }
    }

    fn set(&mut self, sr: f32, mains: GateMains) {
        let (a, b) = match mains {
            GateMains::Off => (None, None),
            GateMains::Fifty => (Some(50.0), Some(100.0)),
            GateMains::Sixty => (Some(60.0), Some(120.0)),
        };
        match (a, b) {
            (Some(a), Some(b)) => {
                self.high.set(Coeffs::highpass(sr, 30.0, 0.707));
                self.notch_a.set(Coeffs::notch(sr, a, 8.0));
                self.notch_b.set(Coeffs::notch(sr, b, 8.0));
            }
            _ => {
                self.high.set(Coeffs::PASS);
                self.notch_a.set(Coeffs::PASS);
                self.notch_b.set(Coeffs::PASS);
            }
        }
    }

    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        self.notch_b.process(self.notch_a.process(self.high.process(x)))
    }

    fn reset(&mut self) {
        self.high.reset();
        self.notch_a.reset();
        self.notch_b.reset();
    }
}

pub struct Gate {
    pub(crate) fade: Fade,
    sr: f32,
    /// The peak of each finished 1 ms block, as a ring of the last `GATE_WINDOW_BLOCKS`.
    blocks: [f32; GATE_WINDOW_BLOCKS],
    next_block: usize,
    block_peak: f32,
    block_len: usize,
    block_filled: usize,
    /// The detector's level: the largest peak in the window, as a gain.
    env: f32,
    open: bool,
    hold_samples: usize,
    hold_left: usize,
    gain: f32,
    /// The gain of a closed gate: 0 for silence, or the range's gain.
    floor: f32,
    gain_attack: f32,
    gain_release: f32,
    threshold: f32,
    close_below: f32,
    mains: GateMains,
    filters: [MainsFilter; MAX_CHANNELS],
}

impl Gate {
    pub fn new(sr: f32) -> Self {
        Self {
            fade: Fade::new(false, sr),
            sr,
            blocks: [0.0; GATE_WINDOW_BLOCKS],
            next_block: 0,
            block_peak: 0.0,
            block_len: ((sr * 0.001) as usize).max(1),
            block_filled: 0,
            env: 0.0,
            open: false,
            hold_samples: 0,
            hold_left: 0,
            gain: 0.0,
            floor: 0.0,
            gain_attack: one_pole(sr, 0.0008),
            gain_release: one_pole(sr, 0.08),
            threshold: db_to_gain(-60.0),
            close_below: db_to_gain(-66.0),
            mains: GateMains::Off,
            filters: [MainsFilter::new(); MAX_CHANNELS],
        }
    }

    pub fn set(&mut self, s: &GateSettings) {
        self.fade.set(s.on);
        self.threshold = db_to_gain(s.threshold_db);
        self.close_below = db_to_gain(s.threshold_db - GATE_HYSTERESIS_DB);
        self.gain_release = one_pole(self.sr, s.release_ms * 0.001);
        self.floor = if s.range_db <= GATE_SILENCE_DB { 0.0 } else { db_to_gain(s.range_db) };
        self.hold_samples = (s.hold_ms.max(0.0) * 0.001 * self.sr) as usize;
        if s.mains != self.mains {
            self.mains = s.mains;
            for f in self.filters.iter_mut() {
                f.set(self.sr, s.mains);
            }
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// The level the gate is listening to, in dB.
    pub fn level_db(&self) -> f32 {
        20.0 * self.env.max(1e-6).log10()
    }

    pub fn process(&mut self, frame: &mut Frame, n: usize) {
        let fade = self.fade.next();
        if fade == 0.0 {
            return;
        }
        // The loudest channel sets the level. The mains filters run on every channel, and are
        // a pass-through when the mains setting is Off.
        let mut key = 0.0f32;
        for c in 0..n {
            let x = if frame[c].is_finite() { frame[c] } else { 0.0 };
            key = key.max(self.filters[c].process(x).abs());
        }
        self.block_peak = self.block_peak.max(key);
        self.block_filled += 1;
        if self.block_filled >= self.block_len {
            self.blocks[self.next_block] = self.block_peak;
            self.next_block = (self.next_block + 1) % GATE_WINDOW_BLOCKS;
            self.block_peak = 0.0;
            self.block_filled = 0;
        }
        let level = self.blocks.iter().fold(self.block_peak, |m, &b| m.max(b));
        self.env = level;

        if level >= self.threshold {
            self.open = true;
            self.hold_left = self.hold_samples;
        } else if self.open {
            if level >= self.close_below {
                // Inside the hysteresis band the gate stays open and the hold restarts.
                self.hold_left = self.hold_samples;
            } else if self.hold_left > 0 {
                self.hold_left -= 1;
            } else {
                self.open = false;
            }
        }
        let target = if self.open { 1.0 } else { self.floor };
        let coeff = if target > self.gain { self.gain_attack } else { self.gain_release };
        self.gain = flush(self.gain + coeff * (target - self.gain));
        for x in &mut frame[..n] {
            *x += (*x * self.gain - *x) * fade;
        }
    }

    pub fn reset(&mut self) {
        self.blocks = [0.0; GATE_WINDOW_BLOCKS];
        self.next_block = 0;
        self.block_peak = 0.0;
        self.block_filled = 0;
        self.env = 0.0;
        self.open = false;
        self.hold_left = 0;
        self.gain = 0.0;
        for f in self.filters.iter_mut() {
            f.reset();
        }
    }
}

// ---------------------------------------------------------------------- phaser

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PhaserSettings {
    pub on: bool,
    pub rate_hz: f32,
    pub depth: f32,
    pub feedback: f32,
    pub mix: f32,
}

const PHASER_STAGES: usize = 4;
/// The JFET stage: tanh drive and a small bias, so its distortion is mostly third harmonic at
/// bass levels (ADR 0033 measured H2 about -25 dBc and H3 about -47 dBc at -12 dBFS).
const PHASER_JFET_DRIVE: f32 = 2.0;
const PHASER_JFET_BIAS: f32 = 0.1;
/// The drive of the feedback path with the JFET stage.
const PHASER_JFET_FB: f32 = 2.0;
/// The phaser works above this; the lows pass under it untouched, so the bass stays solid.
pub const PHASER_CROSSOVER_HZ: f32 = 120.0;
pub const PHASER_MIN_HZ: f32 = 150.0;

/// The phaser's sweep at LFO position `lfo` (0 to 1) for a Depth setting, in Hz.
pub fn phaser_hz(lfo: f32, depth: f32) -> f32 {
    PHASER_MIN_HZ * (1.0 + depth * 15.0).powf(lfo)
}

/// The JFET stage's saturation of a stage's input, normalised so its slope at zero is 1, so
/// small signals pass as they do through the ideal stage. `tb` and `den` are `tanh(drive * bias)`
/// and `drive * (1 - tb^2)`, worked out once per block.
fn jfet_sat(u: f32, tb: f32, den: f32) -> f32 {
    (
        (PHASER_JFET_DRIVE * (u + PHASER_JFET_BIAS)).tanh() - tb
    ) / den
}

pub struct Phaser {
    pub(crate) fade: Fade,
    sr: f32,
    /// Trapezoidal (TPT) integrator state of each one-pole all-pass, per channel and stage.
    state: [[f32; PHASER_STAGES]; MAX_CHANNELS],
    last: [f32; MAX_CHANNELS],
    /// A Linkwitz-Riley crossover: the two halves add back up flat.
    lows: [[Biquad; 2]; MAX_CHANNELS],
    highs: [[Biquad; 2]; MAX_CHANNELS],
    phase: f32,
    s: PhaserSettings,
}

impl Phaser {
    pub fn new(sr: f32) -> Self {
        Self {
            fade: Fade::new(false, sr),
            sr,
            state: [[0.0; PHASER_STAGES]; MAX_CHANNELS],
            last: [0.0; MAX_CHANNELS],
            lows: [[Biquad::new(Coeffs::lowpass(sr, PHASER_CROSSOVER_HZ, 0.707)); 2]; MAX_CHANNELS],
            highs: [[Biquad::new(Coeffs::highpass(sr, PHASER_CROSSOVER_HZ, 0.707)); 2]; MAX_CHANNELS],
            phase: 0.0,
            s: PhaserSettings { on: false, rate_hz: 0.5, depth: 0.5, feedback: 0.3, mix: 1.0 },
        }
    }

    pub fn set(&mut self, s: &PhaserSettings) {
        self.fade.set(s.on);
        self.s = *s;
    }

    pub fn phase(&self) -> f32 {
        self.phase
    }

    pub fn process(&mut self, frame: &mut Frame, n: usize) {
        let fade = self.fade.next();
        if fade == 0.0 {
            return;
        }
        advance(&mut self.phase, self.s.rate_hz, self.sr);
        // The JFET's saturation constants, once per frame (they depend on nothing per sample).
        let k_tb = (PHASER_JFET_DRIVE * PHASER_JFET_BIAS).tanh();
        let k_den = PHASER_JFET_DRIVE * (1.0 - k_tb * k_tb);
        for (c, x) in frame[..n].iter_mut().enumerate() {
            // The right channel's sweep runs a quarter cycle ahead.
            let lfo = 0.5 + 0.5 * ((self.phase + 0.25 * c as f32) * TAU).sin();
            let hz = phaser_hz(lfo, self.s.depth).min(self.sr * 0.4);
            let g = (PI * hz / self.sr).tan();
            let gg = g / (1.0 + g);
            let first = self.lows[c][0].process(*x);
            let lows = self.lows[c][1].process(first);
            let first = self.highs[c][0].process(*x);
            let highs = self.highs[c][1].process(first);
            // The JFET stage saturates the feedback too, which keeps the resonance bounded (ADR
            // 0033): a loud note in the loop would otherwise run the stages out of their linear
            // range and the peak would climb.
            let fb = (PHASER_JFET_FB * self.last[c]).tanh() / PHASER_JFET_FB;
            let mut y = highs + fb * self.s.feedback.clamp(0.0, 0.9);
            for z in &mut self.state[c] {
                // A first-order all-pass as a trapezoidal integrator, with the JFET stage's
                // saturated input (ADR 0033).
                let input = jfet_sat(y - *z, k_tb, k_den);
                let v = gg * input;
                let lp = v + *z;
                *z = flush(lp + v);
                y = flush(2.0 * lp - y);
            }
            self.last[c] = flush(y);
            let out = lows + highs * (1.0 - 0.5 * self.s.mix) + y * 0.5 * self.s.mix;
            *x += (out - *x) * fade;
        }
    }

    pub fn reset(&mut self) {
        self.state = [[0.0; PHASER_STAGES]; MAX_CHANNELS];
        self.last = [0.0; MAX_CHANNELS];
        for b in self.lows.iter_mut().chain(&mut self.highs).flatten() {
            b.reset();
        }
    }
}

// --------------------------------------------------------------------- flanger

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FlangerSettings {
    pub on: bool,
    pub rate_hz: f32,
    pub depth: f32,
    pub feedback: f32,
    pub mix: f32,
    /// A log-time sweep (equal steps in octaves) instead of the linear one. Off keeps old sessions as they were.
    pub log_sweep: bool,
    /// The swept tap against a fixed tap at the middle of the sweep, so the wet signal passes through zero.
    pub through_zero: bool,
    /// Negative regen: the comb's peaks and notches swap, for a hollow sound.
    pub regen_invert: bool,
}

pub const FLANGER_MIN_MS: f32 = 0.5;
pub const FLANGER_MAX_DEPTH_MS: f32 = 7.0;
/// The flanged copy is high-passed here, so the lows stay solid.
pub const FLANGER_LOW_CUT_HZ: f32 = 150.0;
/// The regen loop's low-pass: each lap through the loop darkens the repeats a little (ADR 0038).
pub const FLANGER_LOOP_LP_HZ: f32 = 4_500.0;

/// The delay in ms at LFO position `lfo` (0 to 1) for a sweep of `depth` (0 to 1).
pub fn flanger_delay_ms(depth: f32, lfo: f32, log_sweep: bool) -> f32 {
    let min = FLANGER_MIN_MS;
    let max = FLANGER_MIN_MS + depth * FLANGER_MAX_DEPTH_MS;
    if log_sweep {
        min * (max / min).powf(lfo)
    } else {
        min + (max - min) * lfo
    }
}

pub struct Flanger {
    pub(crate) fade: Fade,
    sr: f32,
    lines: [DelayLine; MAX_CHANNELS],
    low_cut: [Biquad; MAX_CHANNELS],
    loop_lp: [f32; MAX_CHANNELS],
    loop_coef: f32,
    last: [f32; MAX_CHANNELS],
    phase: f32,
    s: FlangerSettings,
}

impl Flanger {
    pub fn new(sr: f32) -> Self {
        let len = ((FLANGER_MIN_MS + FLANGER_MAX_DEPTH_MS) * 0.001 * sr) as usize + 8;
        Self {
            fade: Fade::new(false, sr),
            sr,
            lines: std::array::from_fn(|_| DelayLine::new(len)),
            low_cut: [Biquad::new(Coeffs::highpass(sr, FLANGER_LOW_CUT_HZ, 0.707)); MAX_CHANNELS],
            loop_lp: [0.0; MAX_CHANNELS],
            loop_coef: 1.0 - (-TAU * FLANGER_LOOP_LP_HZ / sr).exp(),
            last: [0.0; MAX_CHANNELS],
            phase: 0.0,
            s: FlangerSettings {
                on: false,
                rate_hz: 0.3,
                depth: 0.6,
                feedback: 0.5,
                mix: 0.5,
                log_sweep: false,
                through_zero: false,
                regen_invert: false,
            },
        }
    }

    pub fn set(&mut self, s: &FlangerSettings) {
        self.fade.set(s.on);
        self.s = *s;
    }

    pub fn phase(&self) -> f32 {
        self.phase
    }

    pub fn process(&mut self, frame: &mut Frame, n: usize) {
        let fade = self.fade.next();
        if fade == 0.0 {
            return;
        }
        advance(&mut self.phase, self.s.rate_hz, self.sr);
        let mid_ms = FLANGER_MIN_MS + self.s.depth * FLANGER_MAX_DEPTH_MS * 0.5;
        let regen = self.s.feedback.clamp(0.0, 0.9) * if self.s.regen_invert { -1.0 } else { 1.0 };
        for (c, x) in frame[..n].iter_mut().enumerate() {
            let lfo = 0.5 + 0.5 * ((self.phase + 0.25 * c as f32) * TAU).sin();
            let ms = flanger_delay_ms(self.s.depth, lfo, self.s.log_sweep);
            let line = &mut self.lines[c];
            // Both taps are read before the sample goes in, so the newest sample counts as one back.
            let tap = line.read_hermite(ms * 0.001 * self.sr);
            let reference = if self.s.through_zero { line.read_hermite(mid_ms * 0.001 * self.sr) } else { 0.0 };
            // The loop is low-passed and softly clipped, so the repeats darken and round off.
            self.loop_lp[c] += self.loop_coef * (tap - self.loop_lp[c]);
            let fed = (1.5 * self.loop_lp[c]).tanh() / 1.5;
            line.push(*x + regen * fed);
            let out = if self.s.through_zero {
                // The dry signal is not delayed, so this adds no latency: the wet is the difference of two taps.
                let wet = self.low_cut[c].process(0.5 * (reference - tap));
                (1.0 - self.s.mix) * *x + self.s.mix * wet
            } else {
                *x + self.low_cut[c].process(tap) * self.s.mix
            };
            *x += (out - *x) * fade;
            self.last[c] = tap;
        }
    }

    pub fn reset(&mut self) {
        for l in &mut self.lines {
            l.reset();
        }
        for b in &mut self.low_cut {
            b.reset();
        }
        self.loop_lp = [0.0; MAX_CHANNELS];
    }
}

// --------------------------------------------------------------------- tremolo

/// The tremolo's LFO shape (ADR 0044). Saved by number: add new shapes at the end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TremoloShape {
    Sine,
    /// A choppy square wave instead of a smooth sine.
    Square,
    /// An LED and a photoresistor: the light rises fast and falls back slowly, so the dip is
    /// quick and the swell slow.
    Optical,
}

/// Which bands the tremolo moves (ADR 0044). Pulse moves the full band; Steady keeps the lows
/// below the crossover level and pulses only the top, as a bass amp's tremolo does; Opposite
/// moves the lows against the top, the harmonic tremolo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TremoloLows {
    Pulse,
    Steady,
    Opposite,
}

/// The right channel's phase against the left (ADR 0044): Same is mono, Opposite is auto-pan,
/// and its mono sum doesn't move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TremoloStereo {
    Same,
    Opposite,
}

/// Tempo sync (ADR 0044): Free runs at the rate knob, and each other choice runs one LFO cycle
/// per division of the host's tempo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TremoloSync {
    Free,
    Bar,
    Half,
    Quarter,
    DottedQuarter,
    Eighth,
    TripletEighth,
    Sixteenth,
}

impl TremoloSync {
    /// The beats in one LFO cycle, or None when the rate is free.
    pub fn beats_per_cycle(self) -> Option<f64> {
        match self {
            TremoloSync::Free => None,
            TremoloSync::Bar => Some(4.0),
            TremoloSync::Half => Some(2.0),
            TremoloSync::Quarter => Some(1.0),
            TremoloSync::DottedQuarter => Some(1.5),
            TremoloSync::Eighth => Some(0.5),
            TremoloSync::TripletEighth => Some(1.0 / 3.0),
            TremoloSync::Sixteenth => Some(0.25),
        }
    }
}

/// The crossover between the lows and the top, and the Q of each Linkwitz-Riley section (ADR 0044).
pub const TREMOLO_CROSSOVER_HZ: f32 = 250.0;
const TREMOLO_LR4_Q: f32 = 0.7071;
/// The tremolo's rate range in Hz, which a synced rate is held to.
pub const TREMOLO_RATE_HZ: (f32, f32) = (0.25, 16.0);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TremoloSettings {
    pub on: bool,
    pub rate_hz: f32,
    pub depth: f32,
    pub shape: TremoloShape,
    pub lows: TremoloLows,
    pub stereo: TremoloStereo,
    pub sync: TremoloSync,
}

/// The tremolo's gain at LFO phase `phase` (0 to 1). The engine runs the optical shape's LDR
/// model; here it's a sketch of the same lopsided dip, for the display.
pub fn tremolo_gain(phase: f32, depth: f32, shape: TremoloShape) -> f32 {
    let s = (phase * TAU).sin();
    let dip = match shape {
        TremoloShape::Sine => 0.5 + 0.5 * s,
        TremoloShape::Square => 0.5 + 0.5 * (6.0 * s).tanh(),
        TremoloShape::Optical => (0.5 + 0.5 * s).powi(2),
    };
    1.0 - depth * dip
}

/// The tremolo (ADR 0018, reworked in ADR 0044). The LFO runs in f64, so a synced rate stays on
/// the beat over a long session. Its split and optical state is per channel and allocated in `new`.
pub struct Tremolo {
    pub(crate) fade: Fade,
    sr: f32,
    /// LFO phase in cycles, 0 to 1.
    phase: f64,
    s: TremoloSettings,
    /// The host's tempo in beats per minute, when it reports one.
    tempo: Option<f64>,
    /// Optical shape: the LED light per channel, and the light's lowest and highest in the last
    /// half cycle and the current one (a window that starts at the sine's trough).
    light: [f32; MAX_CHANNELS],
    window_phase: [f64; MAX_CHANNELS],
    lo: [f32; MAX_CHANNELS],
    hi: [f32; MAX_CHANNELS],
    cur_lo: [f32; MAX_CHANNELS],
    cur_hi: [f32; MAX_CHANNELS],
    attack: f32,
    release: f32,
    /// The Linkwitz-Riley 4th-order crossover per channel: two low-pass and two high-pass sections.
    low: [[Biquad; 2]; MAX_CHANNELS],
    high: [[Biquad; 2]; MAX_CHANNELS],
}

/// The optical shape's LED: how fast the light rises and falls back (ADR 0044). These are a model;
/// check them by ear on a real bass.
const OPTICAL_ATTACK_S: f32 = 0.010;
const OPTICAL_RELEASE_S: f32 = 0.150;

impl Tremolo {
    pub fn new(sr: f32) -> Self {
        let lp = Biquad::new(Coeffs::lowpass(sr, TREMOLO_CROSSOVER_HZ, TREMOLO_LR4_Q));
        let hp = Biquad::new(Coeffs::highpass(sr, TREMOLO_CROSSOVER_HZ, TREMOLO_LR4_Q));
        Self {
            fade: Fade::new(false, sr),
            sr,
            phase: 0.0,
            s: TremoloSettings {
                on: false,
                rate_hz: 4.0,
                depth: 0.5,
                shape: TremoloShape::Sine,
                lows: TremoloLows::Steady,
                stereo: TremoloStereo::Same,
                sync: TremoloSync::Free,
            },
            tempo: None,
            light: [0.5; MAX_CHANNELS],
            window_phase: [0.0; MAX_CHANNELS],
            lo: [0.0; MAX_CHANNELS],
            hi: [1.0; MAX_CHANNELS],
            cur_lo: [0.5; MAX_CHANNELS],
            cur_hi: [0.5; MAX_CHANNELS],
            attack: one_pole(sr, OPTICAL_ATTACK_S),
            release: one_pole(sr, OPTICAL_RELEASE_S),
            low: [[lp; 2]; MAX_CHANNELS],
            high: [[hp; 2]; MAX_CHANNELS],
        }
    }

    pub fn set(&mut self, s: &TremoloSettings) {
        self.fade.set(s.on);
        self.s = *s;
    }

    /// The host's tempo for the next block, or None when it reports none (a synced rate then
    /// falls back to the rate knob).
    pub fn set_tempo(&mut self, bpm: Option<f64>) {
        self.tempo = bpm;
    }

    pub fn phase(&self) -> f32 {
        self.phase as f32
    }

    /// The LFO rate in Hz: the rate knob when free, or one cycle per division of the host's tempo.
    fn rate(&self) -> f64 {
        match (self.s.sync.beats_per_cycle(), self.tempo) {
            (Some(beats), Some(bpm)) if bpm > 0.0 => {
                (bpm / 60.0 / beats).clamp(TREMOLO_RATE_HZ.0 as f64, TREMOLO_RATE_HZ.1 as f64)
            }
            _ => self.s.rate_hz as f64,
        }
    }

    /// One channel's dip for this sample, 0 (no dip) to 1 (the full depth). `offset` is the
    /// channel's phase against the LFO, in cycles.
    fn dip(&mut self, c: usize, offset: f64) -> f32 {
        let p = (self.phase + offset).fract();
        let drive = (p as f32 * TAU).sin();
        match self.s.shape {
            TremoloShape::Sine => 0.5 + 0.5 * drive,
            TremoloShape::Square => 0.5 + 0.5 * (6.0 * drive).tanh(),
            TremoloShape::Optical => self.optical(c, p, drive),
        }
    }

    /// The LDR model. The light follows the LED with a fast rise and a slow fall. The dip is
    /// recalibrated to the light's own swing over the last half cycle, so the full depth is
    /// reached at slow rates and the dip shrinks at fast ones, as an LDR's does.
    fn optical(&mut self, c: usize, p: f64, drive: f32) -> f32 {
        let target = 0.5 + 0.5 * drive;
        let k = if target > self.light[c] { self.attack } else { self.release };
        self.light[c] += k * (target - self.light[c]);
        let light = self.light[c];
        let w = (p + 0.5).fract();
        if w < self.window_phase[c] {
            self.lo[c] = self.cur_lo[c];
            self.hi[c] = self.cur_hi[c];
            self.cur_lo[c] = light;
            self.cur_hi[c] = light;
        }
        self.window_phase[c] = w;
        self.cur_lo[c] = self.cur_lo[c].min(light);
        self.cur_hi[c] = self.cur_hi[c].max(light);
        let range = (self.hi[c] - self.lo[c]).max(0.25);
        ((light - self.lo[c]) / range).clamp(0.0, 1.0)
    }

    pub fn process(&mut self, frame: &mut Frame, n: usize) {
        let fade = self.fade.next();
        if fade == 0.0 {
            // Off: keep the crossover's state at rest, so turning it on doesn't start from a stale one.
            self.reset_filters();
            return;
        }
        let rate = self.rate();
        self.phase = (self.phase + rate / self.sr as f64).fract();
        let depth = self.s.depth;
        let split = self.s.lows != TremoloLows::Pulse;
        for c in 0..n.min(MAX_CHANNELS) {
            let offset = if c == 1 && self.s.stereo == TremoloStereo::Opposite { 0.5 } else { 0.0 };
            let m = self.dip(c, offset);
            let g_high = 1.0 - depth * m;
            let x = frame[c];
            let y = if split {
                let (mut low, mut high) = (x, x);
                for st in &mut self.low[c] {
                    low = st.process(low);
                }
                for st in &mut self.high[c] {
                    high = st.process(high);
                }
                let g_low = match self.s.lows {
                    TremoloLows::Steady => 1.0,
                    _ => 1.0 - depth * (1.0 - m),
                };
                low * g_low + high * g_high
            } else {
                x * g_high
            };
            frame[c] = x + (y - x) * fade;
        }
    }

    fn reset_filters(&mut self) {
        for ch in self.low.iter_mut().chain(self.high.iter_mut()) {
            for st in ch.iter_mut() {
                st.reset();
            }
        }
    }

    pub fn reset(&mut self) {
        self.reset_filters();
        self.light = [0.5; MAX_CHANNELS];
        self.window_phase = [0.0; MAX_CHANNELS];
        self.lo = [0.0; MAX_CHANNELS];
        self.hi = [1.0; MAX_CHANNELS];
        self.cur_lo = [0.5; MAX_CHANNELS];
        self.cur_hi = [0.5; MAX_CHANNELS];
    }
}

// ---------------------------------------------------------------------- reverb

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReverbSettings {
    pub on: bool,
    /// How long the tail lasts, 0 to 1.
    pub decay: f32,
    /// Darker to brighter, 0 to 1.
    pub tone: f32,
    /// How much low end goes into the reverb: 0 is flat (20 Hz), 1 cuts below 500 Hz.
    pub low_cut: f32,
    pub mix: f32,
    /// How far the wet level dips while the bass plays, 0 to 1. 0 is off (ADR 0032).
    pub duck: f32,
    /// The tail rings out after the footswitch goes off, instead of stopping (ADR 0062).
    pub trails: bool,
}

/// The reverb's network. The variant ids are saved in sessions and presets, so the old id stays
/// readable; Dense is the only network (ADR 0032), and the Classic one was removed in the next
/// major version.
#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReverbEngine {
    /// Removed. Its id is kept only so old sessions load; the value is ignored.
    #[id = "classic"]
    #[name = "Classic"]
    Classic,
    /// Eight damped delay lines in a Hadamard feedback loop, behind four diffusers (ADR 0032):
    /// a denser, smoother tail that stays clear on a bass.
    #[id = "dense"]
    #[name = "Dense"]
    Dense,
}

pub fn reverb_low_cut_hz(low_cut: f32) -> f32 {
    20.0 * 25f32.powf(low_cut.clamp(0.0, 1.0))
}

/// The time for the Dense tail to fall 60 dB at 1 kHz: 0.5 s at decay 0, 2 s at 0.5, 8 s at 1.
pub fn dense_t60(decay: f32) -> f32 {
    0.5 * 16f32.powf(decay.clamp(0.0, 1.0))
}

/// The eight line lengths of the Dense network at 44.1 kHz (ADR 0032), 25 to 50 ms.
const DENSE_LINES: [usize; 8] = [1087, 1249, 1427, 1543, 1721, 1871, 2039, 2203];
/// The four input diffusers, as (length, gain) at 44.1 kHz.
const DENSE_DIFFUSERS: [(usize, f32); 4] = [(142, 0.75), (107, 0.75), (379, 0.625), (277, 0.625)];
/// The level into the lines, and out of the Dense network before the mix (set by ear against Classic).
const DENSE_IN: f32 = 0.35;
const DENSE_OUT: f32 = 1.0;
/// 1/sqrt(8): the Hadamard matrix is orthonormal with it.
const HADAMARD_SCALE: f32 = 0.353_553_4;
/// The envelope at which the ducking is complete: -12 dBFS.
const DUCK_FULL: f32 = 0.251_188_6;

/// Entry (i, j) of the 8 x 8 Hadamard matrix before scaling: +1 or -1.
fn hadamard(i: usize, j: usize) -> f32 {
    if (i & j).count_ones() % 2 == 0 {
        1.0
    } else {
        -1.0
    }
}

/// The damping pole for a line whose DC gain is `g` and whose gain at 5 kHz is `g_hi`:
/// H(z) = g (1 - p) / (1 - p z^-1), so the line never adds gain.
fn damping_pole(g: f32, g_hi: f32, fs: f32) -> f32 {
    let r = (g_hi / g).clamp(0.0, 1.0);
    if r >= 0.999_999 {
        return 0.0;
    }
    let w = (TAU * 5_000.0 / fs).min(PI * 0.9);
    let r2 = r * r;
    let b = (1.0 - r2 * w.cos()) / (1.0 - r2);
    (b - (b * b - 1.0).max(0.0).sqrt()).clamp(0.0, 0.999)
}

/// One delay line of the Dense network, with its damping one-pole.
struct DenseLine {
    buf: Vec<f32>,
    pos: usize,
    /// The line's DC gain for the decay time.
    g: f32,
    /// The damping pole: 0 is no damping.
    p: f32,
    lp: f32,
}

/// An allpass with its own gain, for the input diffusers.
struct DiffAllpass {
    buf: Vec<f32>,
    pos: usize,
    g: f32,
}

impl DiffAllpass {
    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let delayed = self.buf[self.pos];
        let w = flush(x + self.g * delayed);
        self.buf[self.pos] = w;
        self.pos = (self.pos + 1) % self.buf.len();
        -self.g * w + delayed
    }
}

/// The Dense network (ADR 0032): eight damped delay lines fed back through an orthonormal
/// Hadamard matrix, behind four input diffusers. Its echoes are dense within about 0.1 s, so the
/// tail sounds like a room rather than separate repeats. Stereo out from two matrix rows.
pub struct Dense {
    lines: [DenseLine; 8],
    diff: [DiffAllpass; 4],
    sr: f32,
}

impl Dense {
    pub fn new(sr: f32) -> Self {
        let scale = sr / 44_100.0;
        let len = |n: usize| ((n as f32 * scale).round() as usize).max(2);
        let lines = std::array::from_fn(|i| DenseLine { buf: vec![0.0; len(DENSE_LINES[i])], pos: 0, g: 0.0, p: 0.0, lp: 0.0 });
        let diff = std::array::from_fn(|i| DiffAllpass { buf: vec![0.0; len(DENSE_DIFFUSERS[i].0)], pos: 0, g: DENSE_DIFFUSERS[i].1 });
        let mut d = Self { lines, diff, sr };
        d.set(dense_t60(0.5), 0.4);
        d
    }

    /// `t60` is the time to fall 60 dB at 1 kHz; `damping` 0 to 1 shortens the highs.
    pub fn set(&mut self, t60: f32, damping: f32) {
        let t_hi = t60 * (1.0 - 0.9 * damping.clamp(0.0, 1.0));
        for line in &mut self.lines {
            let samples = line.buf.len() as f32;
            line.g = 10f32.powf(-3.0 * samples / (t60 * self.sr));
            let g_hi = 10f32.powf(-3.0 * samples / (t_hi * self.sr));
            line.p = damping_pole(line.g, g_hi, self.sr);
        }
    }

    pub fn reset(&mut self) {
        for line in &mut self.lines {
            line.buf.fill(0.0);
            line.lp = 0.0;
        }
        for ap in &mut self.diff {
            ap.buf.fill(0.0);
        }
    }

    #[inline]
    pub fn frame(&mut self, x: f32) -> [f32; 2] {
        let mut xin = x;
        for ap in &mut self.diff {
            xin = ap.process(xin);
        }
        let mut out = [0f32; 8];
        let mut damped = [0f32; 8];
        for (i, line) in self.lines.iter_mut().enumerate() {
            out[i] = line.buf[line.pos];
            line.lp = flush(line.g * (1.0 - line.p) * out[i] + line.p * line.lp);
            damped[i] = line.lp;
        }
        for i in 0..8 {
            let mut fb = 0.0;
            for j in 0..8 {
                fb += hadamard(i, j) * damped[j];
            }
            let line = &mut self.lines[i];
            line.buf[line.pos] = flush(DENSE_IN * hadamard(i, 7) * xin + HADAMARD_SCALE * fb);
            line.pos = (line.pos + 1) % line.buf.len();
        }
        let (mut l, mut r) = (0f32, 0f32);
        for j in 0..8 {
            l += hadamard(1, j) * out[j];
            r += hadamard(2, j) * out[j];
        }
        [l * HADAMARD_SCALE, r * HADAMARD_SCALE]
    }
}

pub struct Reverb {
    pub(crate) fade: Fade,
    sr: f32,
    dense: Dense,
    low_cut: Biquad,
    mix: f32,
    /// Ducking: how far the wet dips with the bass, its envelope and the ballistics.
    duck: f32,
    duck_env: f32,
    attack: f32,
    release: f32,
    /// The tail after the footswitch goes off (ADR 0062), whether a switch-off starts one, and
    /// whether the pedal is off the chain (moved out).
    pub(crate) trail: Trail,
    trails: bool,
    out: bool,
}

impl Reverb {
    pub fn new(sr: f32) -> Self {
        Self {
            fade: Fade::new(false, sr),
            sr,
            dense: Dense::new(sr),
            low_cut: Biquad::new(Coeffs::PASS),
            mix: 0.3,
            duck: 0.0,
            duck_env: 0.0,
            attack: (-1.0 / (0.010 * sr)).exp(),
            release: (-1.0 / (0.250 * sr)).exp(),
            trail: Trail::default(),
            trails: true,
            out: false,
        }
    }

    pub fn set(&mut self, s: &ReverbSettings) {
        let on = s.on && !self.out;
        if self.fade.wants_on() && !on && s.trails {
            self.trail.start();
        }
        self.fade.set(on);
        self.trails = s.trails;
        self.dense.set(dense_t60(s.decay), (1.0 - s.tone.clamp(0.0, 1.0)) * 0.8);
        self.mix = s.mix;
        self.duck = s.duck.clamp(0.0, 1.0);
        self.low_cut.set(Coeffs::highpass(self.sr, reverb_low_cut_hz(s.low_cut), 0.707));
    }

    /// The wet level while the bass plays: 1 when ducking is off, down to 1 - duck at full level.
    #[inline]
    fn duck_gain(&mut self, dry: f32) -> f32 {
        let level = dry.abs();
        let coef = if level > self.duck_env { self.attack } else { self.release };
        self.duck_env = flush(level + coef * (self.duck_env - level));
        if self.duck == 0.0 {
            return 1.0;
        }
        1.0 - self.duck * (self.duck_env / DUCK_FULL).min(1.0)
    }

    pub fn process(&mut self, frame: &mut Frame, n: usize) {
        // As the delay: the footswitch's fade feeds the input, and a tail keeps the wet at full
        // level until it parks (ADR 0062).
        let send = self.fade.next();
        if self.fade.wants_on() && send == 1.0 {
            self.trail.stop();
        }
        if send == 0.0 && !self.trail.active {
            return;
        }
        let wet_level = if self.trail.active { 1.0 } else { send };
        let dry = mono(frame, n);
        let duck = self.duck_gain(dry);
        let input = self.low_cut.process(dry * send);
        let wet = self.dense.frame(input);
        let mut level = 0.0f32;
        for c in 0..n {
            let x = &mut frame[c];
            let tail = wet[c] * self.mix * DENSE_OUT * duck;
            level = level.max(tail.abs());
            *x += tail * wet_level;
        }
        if self.trail.active && !self.fade.wants_on() {
            self.trail.step(level, self.sr);
        }
    }

    pub fn reset(&mut self) {
        self.dense.reset();
        self.duck_env = 0.0;
        self.low_cut.reset();
        self.trail.stop();
    }

    /// Off, and with no tail left to ring out: the board can bypass it (ADR 0062).
    pub(crate) fn idle(&self) -> bool {
        self.fade.off() && !self.trail.active
    }

    /// Moved off the chain: a pedal that was on trails out, as if switched off.
    pub(crate) fn leave(&mut self) {
        if self.fade.wants_on() && self.trails {
            self.trail.start();
        }
        self.out = true;
        self.fade.set(false);
    }

    pub(crate) fn join(&mut self) {
        self.out = false;
    }
}

// ------------------------------------------------------------------------- wah

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WahSettings {
    pub on: bool,
    /// The pedal's position, heel (0) to toe (1). Automate it from the host to rock it.
    pub position: f32,
    /// The base Q, at the heel end of the sweep.
    pub q: f32,
    pub mix: f32,
    /// The range, as an index into `WAH_RANGES`: 0 is bass, 1 is guitar. Saved as the Range's variant.
    pub range: usize,
    /// The low-pass share of the wet signal, 0 to 1. Higher keeps the low E under the wah (ADR 0037).
    pub lows: f32,
    /// How far Q falls as the sweep rises, 0 (fixed Q) to 1 (ADR 0037).
    pub q_follow: f32,
}

/// The wah's ranges in Hz, from the bottom of the sweep to the top. Bass keeps the heel growling;
/// guitar is the range a guitar wah uses.
pub const WAH_RANGES: [(f32, f32); 2] = [(180.0, 1_600.0), (350.0, 2_200.0)];

/// How steeply Q falls as the sweep rises when `q_follow` is 1: Q ~ f^-0.3 (ADR 0037).
const WAH_Q_FOLLOW_EXPONENT: f32 = 0.3;

/// The centre frequency for a range and a pedal position (heel 0 to toe 1), on a log sweep.
pub fn wah_hz(range: usize, position: f32) -> f32 {
    let (lo, hi) = WAH_RANGES[range.min(WAH_RANGES.len() - 1)];
    lo * (hi / lo).powf(position.clamp(0.0, 1.0))
}

pub fn wah_q(q: f32) -> f32 {
    2.0 + q * 8.0
}

/// The Q at a centre frequency: the base Q, falling as the sweep rises by `q_follow`.
pub fn wah_q_at(range: usize, base_q: f32, q_follow: f32, hz: f32) -> f32 {
    let (lo, _) = WAH_RANGES[range.min(WAH_RANGES.len() - 1)];
    wah_q(base_q) * (hz / lo).powf(-WAH_Q_FOLLOW_EXPONENT * q_follow.clamp(0.0, 1.0))
}

pub struct Wah {
    pub(crate) fade: Fade,
    sr: f32,
    filters: [Svf2; MAX_CHANNELS],
    position: f32,
    smooth: f32,
    s: WahSettings,
}

impl Wah {
    pub fn new(sr: f32) -> Self {
        Self {
            fade: Fade::new(false, sr),
            sr,
            filters: [Svf2::default(); MAX_CHANNELS],
            position: 0.5,
            smooth: one_pole(sr, 0.01),
            s: WahSettings { on: false, position: 0.5, q: 0.25, mix: 1.0, range: 0, lows: 0.5, q_follow: 1.0 },
        }
    }

    pub fn set(&mut self, s: &WahSettings) {
        self.fade.set(s.on);
        self.s = *s;
    }

    pub fn process(&mut self, frame: &mut Frame, n: usize) {
        let fade = self.fade.next();
        if fade == 0.0 {
            return;
        }
        // The position glides, so a jump in automation sweeps instead of clicking.
        self.position += (self.s.position - self.position) * self.smooth;
        let hz = wah_hz(self.s.range, self.position);
        let q = wah_q_at(self.s.range, self.s.q, self.s.q_follow, hz);
        let lows = self.s.lows.clamp(0.0, 1.0);
        for (x, f) in frame[..n].iter_mut().zip(&mut self.filters) {
            // A band-pass alone loses the low end. The low-pass share keeps the fundamental, and
            // the 0.25 of dry keeps the bass under the wah.
            let (lp, bp) = f.tick(*x, self.sr, hz, q);
            let lp = lp / q.sqrt();
            let wet = ((1.0 - lows) * bp + lows * lp) * 1.6 + *x * 0.25;
            let out = *x + (wet - *x) * self.s.mix;
            *x += (out - *x) * fade;
        }
    }

    pub fn reset(&mut self) {
        for f in &mut self.filters {
            f.reset();
        }
    }
}

// ---------------------------------------------------------------------- freeze

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FreezeSettings {
    pub on: bool,
    /// The level of the held sound.
    pub level: f32,
    /// The level of the bass played over it.
    pub dry: f32,
    /// How long the held sound takes to swell in, in ms.
    pub swell_ms: f32,
    /// The level of the octave layer, 0 to 1: the held loop read an octave down or up (ADR 0045).
    pub octave: f32,
    /// The octave layer reads up (2x) rather than down (0.5x).
    pub octave_up: bool,
}

/// The length of the loop the freeze holds, in seconds (about a quarter-second, ADR 0045).
pub const FREEZE_SECONDS: f32 = 0.25;
/// How much recent sound is listened to: the note's period is found in it, and the loop fits in it.
const LISTEN_SECONDS: f32 = 0.5;
/// The seam: the loop's first 10 ms are crossfaded into the samples that follow them.
const SEAM_SECONDS: f32 = 0.01;
/// The period search covers 25 to 400 Hz, in samples of the decimated signal (about 12 kHz).
const LAG_MIN: usize = 30;
const LAG_MAX: usize = 480;
/// The decimated signal's rate, so the search costs the same at any sample rate.
const SEARCH_RATE: f32 = 12_000.0;

/// Finds a bass note's period, in samples, by autocorrelation (ADR 0045). Its buffers are made
/// once, when the pedal is, so a search allocates nothing.
pub struct PeriodFinder {
    /// The most recent `LISTEN_SECONDS` of the first channel, oldest first.
    pub(crate) window: Vec<f32>,
    /// The window averaged down to the search rate.
    dec: Vec<f32>,
    /// The normalised autocorrelation of `dec` at each lag.
    nsdf: Vec<f32>,
    factor: usize,
}

/// The normalised autocorrelation of `buf` at `lag`, from its mean.
fn nsdf(buf: &[f32], mean: f32, lag: usize) -> f32 {
    let n = buf.len() - lag;
    // Four lanes, so the sums can run in parallel and vectorise.
    let (mut num, mut e1, mut e2) = ([0.0f32; 4], [0.0f32; 4], [0.0f32; 4]);
    let (head, tail) = (&buf[..n], &buf[lag..]);
    let (ha, ta) = (head.chunks_exact(4), tail.chunks_exact(4));
    let rest = ha.remainder().iter().zip(ta.remainder());
    for (a4, b4) in ha.zip(ta) {
        for k in 0..4 {
            let a = a4[k] - mean;
            let b = b4[k] - mean;
            num[k] += a * b;
            e1[k] += a * a;
            e2[k] += b * b;
        }
    }
    let (mut num, mut e1, mut e2) = (num.iter().sum::<f32>(), e1.iter().sum::<f32>(), e2.iter().sum::<f32>());
    for (&a, &b) in rest {
        let (a, b) = (a - mean, b - mean);
        num += a * b;
        e1 += a * a;
        e2 += b * b;
    }
    2.0 * num / (e1 + e2 + 1e-12)
}

impl PeriodFinder {
    pub fn new(sr: f32) -> Self {
        let window = (LISTEN_SECONDS * sr).round() as usize;
        let factor = ((sr / SEARCH_RATE).round() as usize).max(1);
        Self { window: vec![0.0; window], dec: vec![0.0; window / factor], nsdf: vec![0.0; LAG_MAX + 1], factor }
    }

    /// The period of the window's note, in samples: the first peak of the decimated
    /// autocorrelation that is at least 90 % of the highest (so a period is not taken for twice
    /// its length), refined at full rate by a parabola through its neighbours.
    pub fn estimate(&mut self) -> f32 {
        let f = self.factor;
        for (d, c) in self.dec.iter_mut().zip(self.window.chunks_exact(f)) {
            *d = c.iter().sum::<f32>() / f as f32;
        }
        let mean = self.dec.iter().sum::<f32>() / self.dec.len() as f32;
        for lag in LAG_MIN..=LAG_MAX {
            self.nsdf[lag] = nsdf(&self.dec, mean, lag);
        }
        let top = self.nsdf[LAG_MIN..=LAG_MAX].iter().cloned().fold(0.0f32, f32::max);
        let mut best = LAG_MIN;
        for lag in LAG_MIN + 1..LAG_MAX {
            let v = self.nsdf[lag];
            if v >= 0.9 * top && v >= self.nsdf[lag - 1] && v >= self.nsdf[lag + 1] {
                best = lag;
                break;
            }
        }
        let full_mean = self.window.iter().sum::<f32>() / self.window.len() as f32;
        let centre = f * best;
        let full = |lag: usize| nsdf(&self.window, full_mean, lag);
        let (mut peak, mut peak_v) = (centre - f, full(centre - f));
        for lag in centre - f + 1..=centre + f {
            let v = full(lag);
            if v > peak_v {
                (peak, peak_v) = (lag, v);
            }
        }
        let (a, c) = (full(peak - 1), full(peak + 1));
        let denominator = a - 2.0 * peak_v + c;
        let delta = if denominator.abs() > 1e-12 { (0.5 * (a - c) / denominator).clamp(-0.5, 0.5) } else { 0.0 };
        (peak as f32 + delta).clamp((LAG_MIN * f) as f32, (LAG_MAX * f) as f32)
    }
}

/// Reads a loop at a fractional position, wrapping at its end.
fn read_loop(buf: &[f32], pos: f32) -> f32 {
    let n = buf.len();
    let p = pos.rem_euclid(n as f32);
    let i = p.floor() as usize % n;
    let frac = p - p.floor();
    buf[i] * (1.0 - frac) + buf[(i + 1) % n] * frac
}

/// Holds about a quarter-second of the note when switched on and loops it (ADR 0045). The loop is
/// a whole number of the note's periods, found by `PeriodFinder` at the switch, so the loop closes
/// on the same point of the wave every time. Its first 10 ms are crossfaded into the samples that
/// follow (sum-to-one weights, so a periodic loop doesn't swell at the seam). An octave layer reads
/// the same loop at 0.5x or 2x with a second head.
pub struct Freeze {
    pub(crate) fade: Fade,
    sr: f32,
    /// The last `LISTEN_SECONDS` of each channel, as a ring.
    history: [Vec<f32>; MAX_CHANNELS],
    write: usize,
    /// Each channel's loop, copied at the switch: the last `need` samples, oldest first.
    cycle: [Vec<f32>; MAX_CHANNELS],
    need: usize,
    /// The loop's length in samples: a whole number of periods, about a quarter-second.
    m: f32,
    seam: usize,
    /// Where the loop's first sample sits in `cycle`, so the loop ends on the most recent sample.
    base: f32,
    /// The read heads: the held loop at 1x, and the octave layer at 0.5x or 2x.
    pos: f32,
    octave_pos: f32,
    finder: PeriodFinder,
    was_on: bool,
    swell: f32,
    swell_step: f32,
    s: FreezeSettings,
}

impl Freeze {
    pub fn new(sr: f32) -> Self {
        let listen = (LISTEN_SECONDS * sr).round() as usize;
        Self {
            fade: Fade::new(false, sr),
            sr,
            history: std::array::from_fn(|_| vec![0.0; listen]),
            write: 0,
            cycle: std::array::from_fn(|_| vec![0.0; listen]),
            need: 0,
            m: 0.0,
            seam: (SEAM_SECONDS * sr).round() as usize,
            base: 0.0,
            pos: 0.0,
            octave_pos: 0.0,
            finder: PeriodFinder::new(sr),
            was_on: false,
            swell: 0.0,
            swell_step: 1.0,
            s: FreezeSettings { on: false, level: 0.8, dry: 1.0, swell_ms: 300.0, octave: 0.0, octave_up: false },
        }
    }

    pub fn set(&mut self, s: &FreezeSettings) {
        self.fade.set(s.on);
        if s.on && !self.was_on {
            // Switching on finds the note's period and takes its loop from the last sound heard.
            self.lock();
            self.pos = 0.0;
            self.octave_pos = 0.0;
            self.swell = 0.0;
        }
        self.was_on = s.on;
        self.swell_step = 1.0 / (s.swell_ms.max(1.0) * 0.001 * self.sr);
        self.s = *s;
    }

    /// Finds the period of the recent sound (from its first channel) and copies a whole number of
    /// periods, about a quarter-second, as the loop.
    fn lock(&mut self) {
        let len = self.history[0].len();
        for (i, w) in self.finder.window.iter_mut().enumerate() {
            *w = self.history[0][(self.write + i) % len];
        }
        let period = self.finder.estimate();
        let k = (FREEZE_SECONDS * self.sr / period).ceil().max(1.0);
        self.m = k * period;
        let need = ((self.m.ceil() as usize) + self.seam + 2).min(len);
        self.need = need;
        // The seam reads the loop's head `m` samples on, so the copy runs a seam past the loop.
        self.base = (need - 1) as f32 - (self.m + self.seam as f32);
        for (cycle, history) in self.cycle.iter_mut().zip(&self.history) {
            for (i, c) in cycle[..need].iter_mut().enumerate() {
                *c = history[(self.write + len - need + i) % len];
            }
        }
    }

    pub fn holding(&self) -> bool {
        self.was_on
    }

    /// The held loop at a read position, with the seam crossfaded in its first samples.
    fn sample_at(&self, channel: usize, pos: f32) -> f32 {
        let cycle = &self.cycle[channel][..self.need];
        let head = read_loop(cycle, self.base + pos);
        let seam = self.seam as f32;
        if pos >= seam {
            return head;
        }
        let tail = read_loop(cycle, self.base + pos + self.m);
        // Sum-to-one weights: the loop is periodic, so its tail and head are the same sound, and
        // equal-power weights would swell the seam by up to 3 dB.
        let th = FRAC_PI_2 * pos / seam;
        th.cos().powi(2) * tail + th.sin().powi(2) * head
    }

    pub fn process(&mut self, frame: &mut Frame, n: usize) {
        // It always listens, so there's something to hold the moment it's switched on.
        let len = self.history[0].len();
        for (c, history) in self.history.iter_mut().enumerate() {
            history[self.write] = if c < n { frame[c] } else { 0.0 };
        }
        self.write = (self.write + 1) % len;
        let fade = self.fade.next();
        if fade == 0.0 || self.need == 0 {
            return;
        }
        self.swell = (self.swell + self.swell_step).min(1.0);
        let octave = self.s.octave;
        let octave_rate = if self.s.octave_up { 2.0 } else { 0.5 };
        for c in 0..n {
            let x = frame[c];
            let held = self.sample_at(c, self.pos);
            let below = if octave > 0.0 { self.sample_at(c, self.octave_pos) } else { 0.0 };
            let out = x * self.s.dry + (held * self.s.level + below * octave) * self.swell;
            frame[c] = x + (out - x) * fade;
        }
        self.pos += 1.0;
        if self.pos >= self.m {
            self.pos -= self.m;
        }
        self.octave_pos += octave_rate;
        if self.octave_pos >= self.m {
            self.octave_pos -= self.m;
        }
    }

    pub fn reset(&mut self) {
        for b in self.history.iter_mut().chain(&mut self.cycle) {
            b.fill(0.0);
        }
        self.swell = 0.0;
    }
}

// ------------------------------------------------------------------ bitcrusher

/// The bitcrusher's controls (ADR 0025).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BitcrusherSettings {
    pub on: bool,
    /// The bit depth, from 1 to 16. Fractional, so the knob moves smoothly between whole depths.
    pub bits: f32,
    /// The rate the samples are held at, in hertz.
    pub rate_hz: f32,
    /// The crushed bass against the dry bass, 0 to 1.
    pub mix: f32,
    /// Clean low end under the crush, 0 to 1: at 1 the bass below `CRUSH_LOWS_HZ` is untouched,
    /// at 0 the crush takes the whole bass.
    pub lows: f32,
    pub level_db: f32,
    /// An extra 8th-order anti-alias ahead of the crusher's own 4th (ADR 0048). Off by default: it
    /// cuts the alias about 40 dB more at the same cutoff, and darkens the top above about 2.7 kHz.
    pub alias: bool,
}

/// Below this the bass comes through clean when Lows is up, so the fundamental stays solid.
pub const CRUSH_LOWS_HZ: f32 = 200.0;

/// The Butterworth Qs of the optional 8th-order anti-alias's four sections (ADR 0048).
const CRUSH_ALIAS_Q: [f32; 4] = [0.509_796, 0.601_345, 0.899_976, 2.562_916];

/// The anti-alias sits at this fraction of the held rate (ADR 0048), as the crusher's own does.
const CRUSH_ALIAS_AT: f32 = 0.45;

/// The crusher's settings for the pedal's controls. The pedal does its own mix and level, so
/// the crusher runs fully wet at unit gain. The anti-alias filter is on, so the held samples don't
/// fold back down into the bass. The smoothing filter is off, as in Open Bitcrusher's default, so
/// the steps of a bass note stay audible; the DC blocker keeps a crushed signal's offset out.
fn crusher_settings(s: &BitcrusherSettings, sample_rate: f32) -> CrusherSettings {
    CrusherSettings {
        bits: s.bits,
        fractional: true,
        period: period_for_hz(s.rate_hz as f64, sample_rate as f64),
        pre_filter: true,
        post_filter: false,
        dc_blocker: false,
        mix: 1.0,
        output: 1.0,
        ..CrusherSettings::default()
    }
}

pub struct Bitcrusher {
    pub(crate) fade: Fade,
    sample_rate: f32,
    crusher: Crusher,
    crush: CrusherSettings,
    /// The 4th-order Linkwitz-Riley-style split at `CRUSH_LOWS_HZ` (ADR 0048), per channel: two
    /// Butterworth sections for the low band and two for the high band. The low band is the clean
    /// bass for Lows; the high band is what the crusher takes.
    low: [[Biquad; 2]; MAX_CHANNELS],
    high: [[Biquad; 2]; MAX_CHANNELS],
    /// The optional 8th-order anti-alias ahead of the crusher's own (ADR 0048), per channel. Its
    /// sections are always run, so switching it on doesn't start from stale state.
    alias: [[Biquad; 4]; MAX_CHANNELS],
    alias_on: bool,
    mix: f32,
    lows: f32,
    level: f32,
}

impl Bitcrusher {
    pub fn new(sample_rate: f32) -> Self {
        let crush = CrusherSettings::default();
        let lo = Biquad::new(Coeffs::lowpass(sample_rate, CRUSH_LOWS_HZ, 0.707));
        let hi = Biquad::new(Coeffs::highpass(sample_rate, CRUSH_LOWS_HZ, 0.707));
        let aa = Biquad::new(Coeffs::lowpass(sample_rate, CRUSH_ALIAS_AT * 6_000.0, CRUSH_ALIAS_Q[0]));
        Self {
            fade: Fade::new(false, sample_rate),
            sample_rate,
            crusher: Crusher::new(sample_rate, &crush),
            crush,
            low: [[lo; 2]; MAX_CHANNELS],
            high: [[hi; 2]; MAX_CHANNELS],
            alias: [[aa; 4]; MAX_CHANNELS],
            alias_on: false,
            mix: 1.0,
            lows: 0.0,
            level: 1.0,
        }
    }

    pub fn set(&mut self, s: &BitcrusherSettings) {
        self.fade.set(s.on);
        self.crush = crusher_settings(s, self.sample_rate);
        self.mix = s.mix.clamp(0.0, 1.0);
        self.lows = s.lows.clamp(0.0, 1.0);
        self.level = db_to_gain(s.level_db);
        self.alias_on = s.alias;
        // The anti-alias follows the held rate, as the crusher's own filter does (ADR 0048).
        let at = CRUSH_ALIAS_AT * s.rate_hz;
        for (section, &q) in CRUSH_ALIAS_Q.iter().enumerate() {
            let c = Coeffs::lowpass(self.sample_rate, at, q);
            for channel in &mut self.alias {
                channel[section].set(c);
            }
        }
    }

    pub fn process(&mut self, frame: &mut Frame, n: usize) {
        let fade = self.fade.next();
        if fade == 0.0 {
            return;
        }
        let dry = *frame;
        // The bass splits at CRUSH_LOWS_HZ into a low band and a high band (ADR 0048). The high
        // band is crushed, and the low band is added back clean by Lows, so the fundamental stays
        // solid however far the rest is crushed. The low and high bands sum to an allpass of the
        // input, so the dry signal for the Mix is that sum: its phase matches the wet's, and a Mix
        // below 100 % doesn't comb the fundamental.
        let mut feed = [0.0f32; MAX_CHANNELS];
        let mut low = [0.0f32; MAX_CHANNELS];
        let mut allpass = [0.0f32; MAX_CHANNELS];
        for c in 0..n {
            let [l0, l1] = &mut self.low[c];
            let lo = l1.process(l0.process(dry[c]));
            let [h0, h1] = &mut self.high[c];
            let hi = h1.process(h0.process(dry[c]));
            low[c] = lo;
            allpass[c] = lo + hi;
            let high = hi + (1.0 - self.lows) * lo;
            let filtered = self.alias[c].iter_mut().fold(high, |v, s| s.process(v));
            feed[c] = if self.alias_on { filtered } else { high };
        }
        self.crusher.process(&self.crush, &mut feed[..n]);
        for c in 0..n {
            let crushed = feed[c] + self.lows * low[c];
            let wet = allpass[c] * (1.0 - self.mix) + crushed * self.mix;
            frame[c] += (wet * self.level - frame[c]) * fade;
        }
    }

    pub fn reset(&mut self) {
        self.crusher.reset(&self.crush);
        for channel in &mut self.low {
            for b in channel {
                b.reset();
            }
        }
        for channel in &mut self.high {
            for b in channel {
                b.reset();
            }
        }
        for channel in &mut self.alias {
            for b in channel {
                b.reset();
            }
        }
    }
}

// ------------------------------------------------------------------ DI preamp

/// The bass DI preamp's controls (ADR 0055, Pedal 22).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DiSettings {
    pub on: bool,
    /// The clean bass mixed back in after the tone, 0 to 1: at 1 the bass is untouched.
    pub blend: f32,
    /// Drive into the clipper, 0 to 1, through `drive_gain`.
    pub drive: f32,
    /// Valve: an asymmetric clipper, so even harmonics. Off is Tight: a symmetric clipper.
    pub valve: bool,
    /// A high-pass before the clipper, in Hz; 0 is off.
    pub low_cut_hz: f32,
    pub grunt_db: f32,
    pub mid_db: f32,
    /// The Mid band at 800 Hz instead of 500 Hz.
    pub mid_high: bool,
    pub attack_db: f32,
    pub presence_db: f32,
    pub level_db: f32,
}

/// The Valve clipper's bias: it makes the curve lopsided, so it adds even harmonics (ADR 0055).
pub const DI_VALVE_BIAS: f32 = 0.3;
/// The cabinet stand-in's low-pass after the clipper.
pub const DI_CAB_HZ: f32 = 6_000.0;
pub const DI_GRUNT_HZ: f32 = 100.0;
pub const DI_MID_HZ: f32 = 500.0;
pub const DI_MID_HIGH_HZ: f32 = 800.0;
pub const DI_ATTACK_HZ: f32 = 1_800.0;
pub const DI_PRESENCE_HZ: f32 = 3_000.0;

fn di_bias(valve: bool) -> f32 {
    if valve {
        DI_VALVE_BIAS
    } else {
        0.0
    }
}

/// The clipper: a `tanh` with a bias, zero at zero input.
fn di_curve(x: f32, bias: f32) -> f32 {
    (x + bias).tanh() - bias.tanh()
}

/// An antiderivative of `di_curve` that is 0 at 0, for anti-aliasing (ADR 0025).
fn di_antiderivative(x: f32, bias: f32) -> f32 {
    ln_cosh(x + bias) - ln_cosh(bias) - x * bias.tanh()
}

/// The four tone bands after the clipper: grunt (low shelf), mid (peak), attack (peak), presence
/// (high shelf).
pub fn di_tone_stack(sample_rate: f32, s: &DiSettings) -> [Coeffs; 4] {
    [
        Coeffs::low_shelf(sample_rate, DI_GRUNT_HZ, s.grunt_db),
        Coeffs::peaking(sample_rate, if s.mid_high { DI_MID_HIGH_HZ } else { DI_MID_HZ }, 0.9, s.mid_db),
        Coeffs::peaking(sample_rate, DI_ATTACK_HZ, 1.2, s.attack_db),
        Coeffs::high_shelf(sample_rate, DI_PRESENCE_HZ, s.presence_db),
    ]
}

#[derive(Clone, Copy)]
struct DiChannel {
    /// The low cut before the clipper.
    cut: Biquad,
    cab: Biquad,
    dc: Biquad,
    tone: [Biquad; 4],
    /// Anti-aliases the clipper without oversampling, so it adds no latency (ADR 0025).
    adaa: Adaa,
}

/// A bass DI preamp: an optional low cut, a clipper (symmetric Tight or biased Valve), a DC
/// block and a cabinet stand-in, then the tone bands, with the clean bass blended back in
/// (ADR 0055). No latency, and all memory is allocated in `new`.
pub struct DiPreamp {
    pub(crate) fade: Fade,
    sample_rate: f32,
    channels: [DiChannel; MAX_CHANNELS],
    gain: f32,
    bias: f32,
    blend: f32,
    level: f32,
}

impl DiPreamp {
    pub fn new(sample_rate: f32) -> Self {
        let c = DiChannel {
            cut: Biquad::new(Coeffs::PASS),
            cab: Biquad::new(Coeffs::lowpass(sample_rate, DI_CAB_HZ, 0.707)),
            dc: Biquad::new(Coeffs::highpass(sample_rate, 25.0, 0.707)),
            tone: [Biquad::new(Coeffs::PASS); 4],
            adaa: Adaa::default(),
        };
        Self { fade: Fade::new(false, sample_rate), sample_rate, channels: [c; MAX_CHANNELS], gain: drive_gain(0.5), bias: 0.0, blend: 0.0, level: 1.0 }
    }

    pub fn set(&mut self, s: &DiSettings) {
        self.fade.set(s.on);
        self.gain = drive_gain(s.drive);
        self.bias = di_bias(s.valve);
        self.blend = s.blend.clamp(0.0, 1.0);
        self.level = db_to_gain(s.level_db);
        let sr = self.sample_rate;
        let cut = if s.low_cut_hz > 0.0 { Coeffs::highpass(sr, s.low_cut_hz, 0.707) } else { Coeffs::PASS };
        let stack = di_tone_stack(sr, s);
        for c in &mut self.channels {
            c.cut.set(cut);
            for (b, k) in c.tone.iter_mut().zip(stack) {
                b.set(k);
            }
        }
    }

    pub fn process(&mut self, frame: &mut Frame, n: usize) {
        let fade = self.fade.next();
        if fade == 0.0 {
            return;
        }
        let bias = self.bias;
        for (x, c) in frame[..n].iter_mut().zip(&mut self.channels) {
            let dry = *x;
            let driven = c.cut.process(dry) * self.gain;
            let clipped = c.adaa.process(driven, |v| di_curve(v, bias), |v| di_antiderivative(v, bias));
            let shaped = c.cab.process(c.dc.process(clipped));
            let toned = c.tone.iter_mut().fold(shaped, |v, b| b.process(v));
            // Blend at 1 returns the dry bass exactly.
            let wet = (1.0 - self.blend) * (toned * self.level) + self.blend * dry;
            *x += (wet - *x) * fade;
        }
    }

    pub fn reset(&mut self) {
        for c in &mut self.channels {
            c.cut.reset();
            c.cab.reset();
            c.dc.reset();
            c.adaa.reset();
            for b in &mut c.tone {
                b.reset();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn sine(i: usize, hz: f32, amp: f32) -> f32 {
        amp * (TAU * hz * i as f32 / SR).sin()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    fn run<F: FnMut(&mut Frame)>(samples: usize, input: impl Fn(usize) -> f32, mut process: F) -> Vec<f32> {
        (0..samples)
            .map(|i| {
                let mut frame = [input(i), 0.0];
                process(&mut frame);
                frame[0]
            })
            .collect()
    }

    #[test]
    fn tuner_finds_a_low_e_and_mutes() {
        let mut t = Tuner::new(SR);
        t.set(&TunerSettings { on: true, mute: true, reference_hz: 440.0 });
        let out = run(48_000, |i| sine(i, 41.2, 0.3) + sine(i, 82.4, 0.15), |f| t.process(f, 1));
        assert!((t.freq() - 41.2).abs() < 0.3, "{}", t.freq());
        assert!(rms(&out[24_000..]) < 1e-6);
        t.set(&TunerSettings { on: true, mute: false, reference_hz: 440.0 });
        let out = run(4_800, |i| sine(i, 41.2, 0.3), |f| t.process(f, 1));
        assert!(rms(&out) > 0.15);
    }

    #[test]
    fn synth_plays_at_the_note_s_pitch_for_every_voice() {
        for voice in 0..SYNTH_VOICES {
            let mut s = Synth::new(SR);
            s.set(&SynthSettings { on: true, dry: 0.0, synth: 1.0, sens: 0.6, ctrl: 0.5, voice });
            let out = run(48_000, |i| sine(i, 55.0, 0.4), |f| s.process(f, 1));
            assert!((s.freq() - 55.0).abs() < 1.5, "voice {voice}: {} Hz", s.freq());
            assert!(rms(&out[24_000..]) > 0.01, "voice {voice} is silent");
            assert!(out.iter().all(|v| v.is_finite() && v.abs() < 4.0), "voice {voice}");
        }
    }

    #[test]
    fn synth_goes_quiet_when_the_note_stops() {
        let mut s = Synth::new(SR);
        s.set(&SynthSettings { on: true, dry: 0.0, synth: 1.0, sens: 0.6, ctrl: 0.5, voice: 0 });
        let out = run(48_000, |i| if i < 24_000 { sine(i, 55.0, 0.4) } else { 0.0 }, |f| s.process(f, 1));
        assert!(rms(&out[44_000..]) < rms(&out[10_000..20_000]) * 0.01);
    }

    /// A plucked bass note as ADR 0034 measured it: harmonics at `1/k^tilt`, each decaying faster
    /// than the one below, the fundamental at `fund` against the rest.
    fn pluck(hz: f32, tilt: f32, fund: f32, len: usize) -> Vec<f32> {
        (0..len)
            .map(|i| {
                let t = i as f32 / SR;
                let mut v = 0.0;
                for k in 1..=8 {
                    let kf = k as f32;
                    let decay = 0.6 / (1.0 + 0.3 * (kf - 1.0));
                    let level = if k == 1 { fund } else { 1.0 };
                    v += level * kf.powf(-tilt) * (-t / decay).exp() * (TAU * kf * hz * t).sin();
                }
                0.4 * v / (1.0 + tilt)
            })
            .collect()
    }

    /// The tracker's pitch for each sample of `x`, before the oscillator's glide (ADR 0034 measured
    /// the tracker, so the glide's ~13 ms slide over an octave is not counted here).
    fn synth_pitch(x: &[f32]) -> Vec<f32> {
        let mut s = Synth::new(SR);
        s.set(&SynthSettings { on: true, dry: 0.0, synth: 1.0, sens: 0.6, ctrl: 0.5, voice: 0 });
        x.iter()
            .map(|&v| {
                let mut frame: Frame = [v, 0.0];
                s.process(&mut frame, 1);
                s.tracked_hz()
            })
            .collect()
    }

    /// The share of `track` (in percent) more than 50 cents off `hz`, and more than an octave off.
    fn glitch_and_octave_pct(track: &[f32], hz: f32) -> (f32, f32) {
        let off = |h: f32| 1200.0 * (h / hz).log2().abs();
        let n = track.len() as f32;
        let glitch = track.iter().filter(|&&h| off(h) > 50.0).count() as f32;
        let octave = track.iter().filter(|&&h| off(h) > 600.0).count() as f32;
        (100.0 * glitch / n, 100.0 * octave / n)
    }

    #[test]
    fn synth_does_not_play_a_weak_fundamental_an_octave_up() {
        // The second harmonic is the strongest, so zero crossings count two per period. ADR 0034's
        // MPM check with the sub-octave guard has no steady errors on these (it was 100 % before).
        for hz in [41.2, 30.87] {
            let mut x = vec![0.0; 9_600];
            x.extend(pluck(hz, 0.8, 0.25, 24_000));
            let track = synth_pitch(&x);
            // 100 to 350 ms into the note.
            let steady = &track[9_600 + 4_800..9_600 + 16_800];
            let (glitch, octave) = glitch_and_octave_pct(steady, hz);
            assert!(glitch < 1.0 && octave < 1.0, "{hz} Hz weak fundamental: glitch {glitch} %, octave {octave} %");
        }
    }

    #[test]
    fn synth_holds_plucks_and_a_melody_without_octave_errors() {
        // Each plucked note's steady part, 100 to 700 ms, in a melody of E1, A1, B0, E1 (ADR 0034).
        let seq = [(41.2, 1.0), (55.0, 1.0), (30.87, 1.0), (41.2, 1.0)];
        let mut x = Vec::new();
        for (hz, fund) in seq {
            x.extend(pluck(hz, 1.0, fund, 38_400));
        }
        let track = synth_pitch(&x);
        for (k, (hz, _)) in seq.iter().enumerate() {
            let steady = &track[k * 38_400 + 4_800..k * 38_400 + 33_600];
            let (glitch, octave) = glitch_and_octave_pct(steady, *hz);
            assert!(glitch < 1.0 && octave < 1.0, "melody note {hz} Hz: glitch {glitch} %, octave {octave} %");
        }
    }

    #[test]
    fn synth_locks_on_the_first_period_of_a_pluck() {
        // The first pitch comes from the zero crossings, about one period after onset (ADR 0034).
        let mut x = vec![0.0; 9_600];
        x.extend(pluck(55.0, 1.0, 1.0, 24_000));
        let track = synth_pitch(&x);
        let at = |ms: usize| track[9_600 + ms * 48];
        assert!((at(120) - 55.0).abs() < 2.0, "{}", at(120));
    }

    #[test]
    fn fuzz_adds_upper_harmonics_and_stays_bounded() {
        let upper_share = |fuzz: f32| {
            let mut fz = Fuzz::new(SR);
            fz.set(&FuzzSettings { on: true, fuzz, tone: 1.0, blend: 0.0, level_db: 0.0, bias: 0.0 });
            let out = run(24_000, |i| sine(i, 55.0, 0.3), |f| fz.process(f, 1));
            assert!(out.iter().all(|v| v.abs() < 2.0));
            let mut hp = [Biquad::new(Coeffs::highpass(SR, 400.0, 0.707)), Biquad::new(Coeffs::highpass(SR, 400.0, 0.707))];
            let upper: Vec<f32> = out.iter().map(|&v| {
                let y = hp[0].process(v);
                hp[1].process(y)
            }).collect();
            rms(&upper[12_000..]) / rms(&out[12_000..])
        };
        // A 55 Hz sine has nothing above 400 Hz. A perfect square wave would have about 22 % of
        // its level up there; fuzzed hard, this gets most of the way.
        assert!(upper_share(1.0) > 0.15, "{}", upper_share(1.0));
        assert!(upper_share(1.0) > upper_share(0.0));
    }

    #[test]
    fn fuzz_blend_brings_back_clean_lows_only() {
        let level = |blend: f32, hz: f32| {
            let mut fz = Fuzz::new(SR);
            fz.set(&FuzzSettings { on: true, fuzz: 0.0, tone: 1.0, blend, level_db: -60.0, bias: 0.0 });
            rms(&run(24_000, |i| sine(i, hz, 0.1), |f| fz.process(f, 1))[12_000..])
        };
        // With the fuzz turned right down, Blend lets the fundamental of a low E through but
        // not the highs.
        assert!(level(1.0, 41.2) > 0.08, "{}", level(1.0, 41.2));
        assert!(level(1.0, 2_000.0) < 0.01, "{}", level(1.0, 2_000.0));
    }

    /// The amplitude of a `hz` component in `out`, over the whole buffer.
    fn tone(out: &[f32], hz: f32) -> f32 {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &y) in out.iter().enumerate() {
            let ph = TAU as f64 * hz as f64 * i as f64 / SR as f64;
            re += y as f64 * ph.cos();
            im += y as f64 * ph.sin();
        }
        (2.0 * (re * re + im * im).sqrt() / out.len() as f64) as f32
    }

    /// The steady-state gain in dB at `hz` with the LFO held at its middle (rate 0).
    fn phaser_gain_db(hz: f32, depth: f32, amp: f32) -> f32 {
        let mut ph = Phaser::new(SR);
        ph.set(&PhaserSettings { on: true, rate_hz: 0.0, depth, feedback: 0.0, mix: 1.0 });
        let out = run(38_400, |i| sine(i, hz, amp), |f| ph.process(f, 1));
        20.0 * (tone(&out[14_400..], hz) / amp).max(1e-9).log10()
    }

    /// Amplitude of a sine at `hz` in `x`, from a Hann-windowed DFT (calibrated: a sine of
    /// amplitude A reads A).
    fn amp_at(x: &[f32], hz: f64) -> f64 {
        let n = x.len();
        let w = std::f64::consts::TAU * hz / SR as f64;
        let (mut re, mut im, mut wsum) = (0.0f64, 0.0f64, 0.0f64);
        for (i, &v) in x.iter().enumerate() {
            let h = 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / (n as f64 - 1.0)).cos();
            let (s, c) = (w * i as f64).sin_cos();
            re += v as f64 * h * c;
            im += v as f64 * h * s;
            wsum += h;
        }
        2.0 * (re * re + im * im).sqrt() / wsum
    }

    fn fuzz_with_bias(bias: f32) -> Fuzz {
        let mut fz = Fuzz::new(SR);
        fz.set(&FuzzSettings { on: true, fuzz: 1.0, tone: 1.0, blend: 0.0, level_db: 0.0, bias });
        fz
    }

    /// dBc of whatever lands at `at_hz` from a 7.3 kHz sine at fuzz 1, tone 1, blend 0 (the
    /// ADR 0025 setting). 18.8 kHz is the folded 4th harmonic.
    fn folded_dbc(bias: f32, at_hz: f64) -> f64 {
        let mut fz = fuzz_with_bias(bias);
        let out = run(24_000 + 14_400, |i| sine(i, 7_300.0, 0.3), |f| fz.process(f, 1));
        let x = &out[14_400..];
        20.0 * (amp_at(x, at_hz).max(1e-12) / amp_at(x, 7_300.0).max(1e-12)).log10()
    }

    /// The share of the 2nd to 8th harmonics' power that sits in the even ones, for a plucked
    /// low E 1.5 s into its decay (decay constant 0.6 s).
    fn even_share_late_in_a_pluck(bias: f32) -> f64 {
        let mut fz = fuzz_with_bias(bias);
        let pluck = |i: usize| {
            let t = i as f64 / SR as f64;
            (0.3 * (-t / 0.6).exp() * (std::f64::consts::TAU * 41.2 * t).sin()) as f32
        };
        let out = run(2 * 48_000, pluck, |f| fz.process(f, 1));
        let x = &out[72_000..84_000];
        let pows: Vec<f64> = (1..=8).map(|k| amp_at(x, 41.2 * k as f64).powi(2)).collect();
        let total: f64 = pows[1..].iter().sum();
        let even: f64 = [1usize, 3, 5, 7].iter().map(|&i| pows[i]).sum();
        even / total
    }

    #[test]
    fn fuzz_bias_stays_bounded_and_finite() {
        let mut fz = fuzz_with_bias(1.0);
        let out = run(48_000, |i| sine(i, 41.2, 1.0), |f| fz.process(f, 1));
        assert!(out.iter().all(|s| s.is_finite() && s.abs() < 2.0));
    }

    #[test]
    fn fuzz_bias_does_not_alias_more_than_the_clean_fuzz() {
        // ADR 0036: the drifting bias makes even harmonics that fold back to 18.8 kHz. The
        // anti-alias low-pass after the clip keeps the full bias within 1 dB of the static fuzz's
        // folded 4th as it stood before ADR 0036 (-87.2 dBc, measured here). Relative to the
        // current static fuzz the bias still costs about 6 dB, so this bar is absolute.
        const STATIC_FOLDED_4TH_DBC: f64 = -87.2;
        let biased = folded_dbc(1.0, 18_800.0);
        assert!(biased <= STATIC_FOLDED_4TH_DBC + 1.0, "biased {biased:.1} dBc");
        assert!(folded_dbc(1.0, 11_500.0) <= folded_dbc(0.0, 11_500.0) + 1.0);
    }

    #[test]
    fn fuzz_bias_makes_a_decaying_note_break_up() {
        // The static fuzz's even share stays at zero as the note dies; the biased one's grows.
        assert!(even_share_late_in_a_pluck(0.0) < 0.01, "{}", even_share_late_in_a_pluck(0.0));
        assert!(even_share_late_in_a_pluck(1.0) > 0.02, "{}", even_share_late_in_a_pluck(1.0));
    }

    /// Prints the measurements ADR 0036 quotes. Run with `cargo test --lib print_fuzz_bias -- --nocapture --ignored`.
    #[test]
    #[ignore]
    fn print_fuzz_bias_measurements() {
        for bias in [0.0f32, 0.25, 0.5, 1.0] {
            eprintln!(
                "bias {bias}: folded 3rd {:.1}, 4th {:.1}, 5th {:.1} dBc; late pluck even share {:.3}",
                folded_dbc(bias, 26_100.0),
                folded_dbc(bias, 18_800.0),
                folded_dbc(bias, 11_500.0),
                even_share_late_in_a_pluck(bias)
            );
        }
    }

    #[test]
    fn phaser_leaves_the_low_end_alone() {
        let mut ph = Phaser::new(SR);
        ph.set(&PhaserSettings { on: true, rate_hz: 1.0, depth: 1.0, feedback: 0.9, mix: 1.0 });
        let out = run(48_000, |i| sine(i, 41.2, 0.3), |f| ph.process(f, 1));
        let level: Vec<f32> = out[4_800..].chunks(4_800).map(rms).collect();
        let (lo, hi) = level.iter().fold((f32::MAX, 0.0f32), |(a, b), &v| (a.min(v), b.max(v)));
        // A low E barely moves as the phaser sweeps.
        assert!(hi < lo * 1.15, "{lo} {hi}");
    }

    #[test]
    fn phaser_keeps_the_bass_fundamentals() {
        // The E and its octave pass at about unity (ADR 0033: within a couple of dB at every
        // LFO position); the crossover at 120 Hz keeps the lows out of the sweep.
        for hz in [41.2, 82.4] {
            let gain = phaser_gain_db(hz, 0.5, 0.1);
            assert!(gain.abs() < 2.0, "{hz} Hz: {gain} dB");
        }
    }

    #[test]
    fn phaser_stage_adds_mild_odd_harmonics_at_bass_levels() {
        // A 165 Hz note at -12 dBFS. ADR 0033 measured H2 near -25 dBc and H3 near -47 dBc,
        // where the ideal stage adds almost nothing.
        let (amp, hz) = (0.25, 165.0);
        let mut ph = Phaser::new(SR);
        ph.set(&PhaserSettings { on: true, rate_hz: 0.0, depth: 0.5, feedback: 0.0, mix: 1.0 });
        let out = run(38_400, |i| sine(i, hz, amp), |f| ph.process(f, 1));
        let body = &out[14_400..];
        let fund = tone(body, hz);
        let h2 = 20.0 * (tone(body, 2.0 * hz) / fund).log10();
        let h3 = 20.0 * (tone(body, 3.0 * hz) / fund).log10();
        assert!(h2 < -20.0, "H2 {h2} dBc");
        assert!(h3 < -35.0, "H3 {h3} dBc");
    }

    #[test]
    fn phaser_stays_bounded_at_full_resonance() {
        let mut ph = Phaser::new(SR);
        ph.set(&PhaserSettings { on: true, rate_hz: 1.0, depth: 1.0, feedback: 0.9, mix: 1.0 });
        let out = run(48_000, |i| sine(i, 165.0, 0.3), |f| ph.process(f, 1));
        // Without the saturated feedback this peaked near 8 (a 0.3 note in, a 9 dB jump out).
        assert!(out.iter().all(|v| v.is_finite() && v.abs() < 1.5), "{}", out.iter().fold(0.0f32, |a, v| a.max(v.abs())));
    }

    /// The gate's default settings with a threshold, for the tests below.
    fn gate_at(threshold_db: f32) -> GateSettings {
        GateSettings { on: true, threshold_db, release_ms: 50.0, range_db: GATE_SILENCE_DB, hold_ms: 0.0, mains: GateMains::Off }
    }

    /// A plucked low E (41.2 Hz) from 0.5 s, decaying with a 0.9 s time constant from about
    /// -6 dBFS peak, with a few harmonics, as the gate's research scene (ADR 0039).
    fn gate_pluck(i: usize) -> f32 {
        let t = i as f32 / SR - 0.5;
        if t < 0.0 {
            return 0.0;
        }
        let env = (1.0 - (-t / 0.002).exp()) * (-t / 0.9).exp();
        let f = 41.2;
        let s = (TAU * f * t).sin() + 0.35 * (TAU * 2.0 * f * t).sin() + 0.15 * (TAU * 3.0 * f * t).sin() + 0.05 * (TAU * 4.0 * f * t).sin();
        0.5 * env * s / 1.55
    }

    /// Mains hum at `hz` with a second harmonic, at `db`.
    fn gate_hum(i: usize, hz: f32, db: f32) -> f32 {
        let t = i as f32 / SR;
        db_to_gain(db) * ((TAU * hz * t).sin() + 0.4 * (TAU * 2.0 * hz * t).sin())
    }

    /// Counts the closes of the gate over a run, from one frame to the next.
    fn gate_closes(open: &[bool]) -> usize {
        open.windows(2).filter(|w| w[0] && !w[1]).count()
    }

    #[test]
    fn gate_closes_on_quiet_noise_and_opens_on_a_note() {
        let mut g = Gate::new(SR);
        g.set(&gate_at(-40.0));
        let hum = run(24_000, |i| sine(i, 60.0, 0.003), |f| g.process(f, 1));
        assert!(rms(&hum[12_000..]) < 1e-4, "{}", rms(&hum[12_000..]));
        assert!(!g.is_open());
        let note = run(24_000, |i| sine(i, 55.0, 0.3), |f| g.process(f, 1));
        assert!(g.is_open());
        assert!(rms(&note[4_800..]) > 0.2);
    }

    #[test]
    fn the_peak_window_does_not_chatter_on_a_decaying_low_e() {
        // The old 10 ms peak follower closed 18 times on this note (ADR 0039). The 25 ms window
        // closes once, when the note has died away.
        let mut g = Gate::new(SR);
        g.set(&gate_at(-45.0));
        let mut open = Vec::new();
        for i in 0..(6.5 * SR) as usize {
            let mut f: Frame = [gate_pluck(i), 0.0];
            g.process(&mut f, 1);
            open.push(g.is_open());
        }
        assert!(gate_closes(&open[(0.5 * SR) as usize..]) <= 1, "{}", gate_closes(&open));
        assert!(!open[open.len() - 1]);
    }

    #[test]
    fn mains_hum_holds_the_gate_open_unless_the_detector_filters_it() {
        // Hum at -42 dB is above the close threshold, so with no filter the gate never closes.
        let scene = |mains: GateMains| {
            let mut g = Gate::new(SR);
            g.set(&GateSettings { mains, ..gate_at(-45.0) });
            let mut last = false;
            for i in 0..(4.0 * SR) as usize {
                let mut f: Frame = [gate_hum(i, if mains == GateMains::Sixty { 60.0 } else { 50.0 }, -42.0), 0.0];
                g.process(&mut f, 1);
                last = g.is_open();
            }
            last
        };
        assert!(scene(GateMains::Off));
        assert!(!scene(GateMains::Fifty));
        assert!(!scene(GateMains::Sixty));
    }

    #[test]
    fn the_mains_filter_leaves_the_low_e_alone() {
        // The notches are true notches, so the note the gate listens to is not dented at 41.2 Hz.
        for mains in [GateMains::Fifty, GateMains::Sixty] {
            let mut g = Gate::new(SR);
            g.set(&GateSettings { mains, ..gate_at(-45.0) });
            let note = run(24_000, |i| sine(i, 41.2, 0.3), |f| g.process(f, 1));
            assert!(g.is_open(), "{mains:?}");
            assert!(rms(&note[4_800..]) > 0.2, "{mains:?} {}", rms(&note[4_800..]));
        }
    }

    #[test]
    fn a_range_of_silence_is_exactly_silent_and_a_smaller_range_leaves_some_signal() {
        let mut silent = Gate::new(SR);
        silent.set(&gate_at(-40.0));
        let quiet = run(24_000, |i| sine(i, 60.0, 0.003), |f| silent.process(f, 1));
        // After the footswitch fade has finished (the fade-in takes a few thousand samples).
        assert!(quiet[12_000..].iter().all(|&v| v == 0.0));

        let mut ranged = Gate::new(SR);
        ranged.set(&GateSettings { range_db: -40.0, ..gate_at(-40.0) });
        let out = run(48_000, |i| sine(i, 60.0, 0.003), |f| ranged.process(f, 1));
        let input: Vec<f32> = (0..48_000).map(|i| sine(i, 60.0, 0.003)).collect();
        let ratio = rms(&out[24_000..]) / rms(&input[24_000..]);
        // A closed gate at -40 dB passes 1 percent of the input.
        assert!((0.008..0.012).contains(&ratio), "{ratio}");
    }

    #[test]
    fn hold_keeps_the_gate_open_after_the_note_falls_away() {
        let mut g = Gate::new(SR);
        g.set(&GateSettings { hold_ms: 100.0, ..gate_at(-40.0) });
        let note_end = 9_600;
        for i in 0..24_000 {
            let x = if i < note_end { sine(i, 55.0, 0.3) } else { 0.0 };
            let mut f: Frame = [x, 0.0];
            g.process(&mut f, 1);
            if i == note_end + 2_400 {
                // 50 ms after the note: still inside the 100 ms hold.
                assert!(g.is_open());
            }
        }
        assert!(!g.is_open());
    }

    #[test]
    fn phaser_and_flanger_change_the_sound_and_stay_bounded() {
        let mut ph = Phaser::new(SR);
        ph.set(&PhaserSettings { on: true, rate_hz: 1.0, depth: 1.0, feedback: 0.9, mix: 1.0 });
        let out = run(48_000, |i| sine(i, 440.0, 0.3), |f| ph.process(f, 1));
        let level: Vec<f32> = out.chunks(2_400).map(rms).collect();
        let (lo, hi) = level.iter().fold((f32::MAX, 0.0f32), |(a, b), &v| (a.min(v), b.max(v)));
        assert!(hi > lo * 1.5, "{lo} {hi}");
        let mut fl = Flanger::new(SR);
        fl.set(&FlangerSettings { on: true, rate_hz: 0.5, depth: 1.0, feedback: 0.9, mix: 1.0, ..FL_OFF });
        let out = run(48_000, |i| sine(i, 1_000.0, 0.3), |f| fl.process(f, 1));
        assert!(out.iter().all(|v| v.is_finite() && v.abs() < 5.0));
    }

    #[test]
    fn flanger_keeps_the_lows_out_of_the_flanged_copy() {
        let mut fl = Flanger::new(SR);
        fl.set(&FlangerSettings { on: true, rate_hz: 0.2, depth: 0.0, feedback: 0.0, mix: 1.0, ..FL_OFF });
        let out = run(48_000, |i| sine(i, 40.0, 0.3), |f| fl.process(f, 1));
        // At 40 Hz the 0.5 ms copy is in phase, but the low cut takes most of it away.
        assert!(rms(&out[24_000..]) < 0.3 / 2f32.sqrt() * 1.3);
    }

    /// The flanger's switches off, for tests that set only the knobs they need.
    const FL_OFF: FlangerSettings = FlangerSettings {
        on: true,
        rate_hz: 0.25,
        depth: 0.6,
        feedback: 0.5,
        mix: 0.6,
        log_sweep: false,
        through_zero: false,
        regen_invert: false,
    };

    /// The fractional-delay error of a read, against the ideal sine at 8 kHz (sum of squares).
    fn read_error(hermite: bool, delay: f32) -> f32 {
        let mut line = DelayLine::new(512);
        let w = TAU * 8_000.0 / SR;
        let mut err = 0.0f32;
        for n in 0..2_000usize {
            line.push((w * n as f32).sin());
            if n >= 200 {
                let y = if hermite { line.read_hermite(delay) } else { line.read(delay) };
                let want = (w * (n as f32 + 1.0 - delay)).sin();
                err += (y - want) * (y - want);
            }
        }
        err
    }

    #[test]
    fn hermite_read_tracks_the_top_end_better_than_linear() {
        for &d in &[24.25f32, 60.5, 120.37] {
            assert!(read_error(true, d) < read_error(false, d) * 0.5, "{d}");
        }
    }

    #[test]
    fn through_zero_with_no_sweep_cancels_the_wet() {
        let mut fl = Flanger::new(SR);
        fl.set(&FlangerSettings { depth: 0.0, mix: 1.0, through_zero: true, ..FL_OFF });
        let out = run(48_000, |i| sine(i, 1_000.0, 0.3), |f| fl.process(f, 1));
        assert!(rms(&out[24_000..]) < 1e-4, "{}", rms(&out[24_000..]));
    }

    #[test]
    fn through_zero_keeps_the_lows_out_of_the_wet() {
        let mut fl = Flanger::new(SR);
        fl.set(&FlangerSettings { rate_hz: 0.2, depth: 1.0, mix: 1.0, through_zero: true, ..FL_OFF });
        let out = run(48_000, |i| sine(i, 40.0, 0.3), |f| fl.process(f, 1));
        assert!(rms(&out[24_000..]) < 0.1, "{}", rms(&out[24_000..]));
    }

    #[test]
    fn the_log_sweep_moves_in_equal_steps_of_octaves() {
        let oct = |lfo: f32| (flanger_delay_ms(1.0, lfo + 1e-3, true) / flanger_delay_ms(1.0, lfo - 1e-3, true)).log2() / 2e-3;
        assert!((oct(0.1) - oct(0.9)).abs() < 1e-2, "{} {}", oct(0.1), oct(0.9));
        let lin = |lfo: f32| (flanger_delay_ms(1.0, lfo + 1e-3, false) / flanger_delay_ms(1.0, lfo - 1e-3, false)).log2() / 2e-3;
        assert!(lin(0.1) > 2.0 * lin(0.9));
    }

    #[test]
    fn inverted_regen_stays_bounded_and_changes_the_sound() {
        let input = |i| sine(i, 55.0, 0.3);
        let mut a = Flanger::new(SR);
        a.set(&FlangerSettings { feedback: 0.9, ..FL_OFF });
        let plain = run(48_000, input, |f| a.process(f, 1));
        let mut b = Flanger::new(SR);
        b.set(&FlangerSettings { feedback: 0.9, regen_invert: true, ..FL_OFF });
        let inverted = run(48_000, input, |f| b.process(f, 1));
        assert!(inverted.iter().all(|v| v.is_finite() && v.abs() < 5.0));
        let diff: f32 = plain.iter().zip(&inverted).map(|(p, q)| (p - q).abs()).sum();
        assert!(diff > 1.0, "{diff}");
    }

    #[test]
    fn tremolo_dips_by_its_depth() {
        assert_eq!(tremolo_gain(0.25, 1.0, TremoloShape::Sine), 0.0);
        assert_eq!(tremolo_gain(0.75, 1.0, TremoloShape::Sine), 1.0);
        assert!((tremolo_gain(0.25, 0.5, TremoloShape::Sine) - 0.5).abs() < 1e-6);
        assert!(tremolo_gain(0.1, 1.0, TremoloShape::Square) < 0.05);
    }

    /// The tremolo's channel-0 output for `secs` of a tone at `f`, with the settings given.
    fn tremolo_run(s: TremoloSettings, tempo: Option<f64>, f: f32, secs: f32) -> Vec<f32> {
        let sr = 48_000.0;
        let mut t = Tremolo::new(sr);
        t.set(&s);
        t.set_tempo(tempo);
        let n = (secs * sr) as usize;
        (0..n)
            .map(|i| {
                let x = 0.5 * (TAU as f64 * f as f64 * i as f64 / sr as f64).sin() as f32;
                let mut frame = [x, x];
                t.process(&mut frame, 2);
                frame[0]
            })
            .collect()
    }

    /// The tremolo's test settings: on, 4 Hz, the default depth.
    fn on_at_4hz() -> TremoloSettings {
        TremoloSettings {
            on: true,
            rate_hz: 4.0,
            depth: 0.6,
            shape: TremoloShape::Sine,
            lows: TremoloLows::Pulse,
            stereo: TremoloStereo::Same,
            sync: TremoloSync::Free,
        }
    }

    /// The amplitude envelope of the tone at `f` in `y`: a sliding quadrature sum over one tone
    /// cycle, so it follows the amplitude and not the phase.
    fn envelope(y: &[f32], f: f32) -> Vec<f32> {
        let sr = 48_000.0f64;
        let n = ((sr / f as f64).round() as usize).max(2);
        let w = TAU as f64 * f as f64 / sr;
        let (mut c, mut s) = (0.0f64, 0.0f64);
        let mut out = vec![0.0f32; y.len()];
        for i in 0..y.len() {
            c += y[i] as f64 * (w * i as f64).cos();
            s += y[i] as f64 * (w * i as f64).sin();
            if i >= n {
                let j = i - n;
                c -= y[j] as f64 * (w * j as f64).cos();
                s -= y[j] as f64 * (w * j as f64).sin();
            }
            out[i] = (2.0 / n as f64 * (c * c + s * s).sqrt()) as f32;
        }
        out
    }

    /// The envelope's swing in dB after 2 s of warm-up: 0 is steady, -8 is the 0.6 depth.
    fn swing_db(y: &[f32], f: f32) -> f32 {
        let env = envelope(y, f);
        let s = &env[96_000..];
        let lo = s.iter().cloned().fold(f32::MAX, f32::min);
        let hi = s.iter().cloned().fold(f32::MIN, f32::max);
        20.0 * (lo / hi).log10()
    }

    #[test]
    fn steady_lows_keep_the_bass_and_pulse_the_top() {
        let s = TremoloSettings { lows: TremoloLows::Steady, ..on_at_4hz() };
        let bass = swing_db(&tremolo_run(s, None, 41.2, 6.0), 41.2);
        let top = swing_db(&tremolo_run(s, None, 1000.0, 6.0), 1000.0);
        assert!(bass.abs() < 0.5, "bass swing {bass} dB");
        assert!((top + 7.96).abs() < 0.3, "top swing {top} dB");
    }

    #[test]
    fn pulse_moves_the_whole_band_as_the_old_tremolo_did() {
        let s = on_at_4hz();
        for f in [41.2f32, 1000.0] {
            let db = swing_db(&tremolo_run(s, None, f, 6.0), f);
            assert!((db + 7.96).abs() < 0.3, "{f} Hz swing {db} dB");
        }
    }

    #[test]
    fn opposite_lows_move_against_the_top() {
        let s = TremoloSettings { lows: TremoloLows::Opposite, ..on_at_4hz() };
        let bass = envelope(&tremolo_run(s, None, 41.2, 6.0), 41.2);
        let top = envelope(&tremolo_run(s, None, 1000.0, 6.0), 1000.0);
        let (b, t) = (&bass[96_000..], &top[96_000..]);
        let mb = b.iter().sum::<f32>() / b.len() as f32;
        let mt = t.iter().sum::<f32>() / t.len() as f32;
        let (mut sbt, mut sbb, mut stt) = (0.0f32, 0.0f32, 0.0f32);
        for (x, y) in b.iter().zip(t) {
            sbt += (x - mb) * (y - mt);
            sbb += (x - mb) * (x - mb);
            stt += (y - mt) * (y - mt);
        }
        let r = sbt / (sbb * stt).sqrt();
        assert!(r < -0.9, "bass and top envelopes correlate at {r}");
    }

    #[test]
    fn stereo_opposite_keeps_the_mono_sum_steady() {
        let s = TremoloSettings { stereo: TremoloStereo::Opposite, ..on_at_4hz() };
        let sr = 48_000.0;
        let mut t = Tremolo::new(sr);
        t.set(&s);
        let n = (6.0 * sr) as usize;
        let mut mono = Vec::with_capacity(n);
        for i in 0..n {
            let x = 0.5 * (TAU as f64 * 1000.0 * i as f64 / sr as f64).sin() as f32;
            let mut frame = [x, x];
            t.process(&mut frame, 2);
            mono.push((frame[0] + frame[1]) * 0.5);
        }
        let db = swing_db(&mono, 1000.0);
        assert!(db.abs() < 0.3, "mono sum swing {db} dB");
    }

    #[test]
    fn tempo_sync_runs_one_cycle_per_division() {
        let mut t = Tremolo::new(48_000.0);
        t.set(&TremoloSettings { sync: TremoloSync::Quarter, ..on_at_4hz() });
        t.set_tempo(Some(120.0));
        assert!((t.rate() - 2.0).abs() < 1e-9);
        t.set(&TremoloSettings { sync: TremoloSync::DottedQuarter, ..on_at_4hz() });
        assert!((t.rate() - 120.0 / 60.0 / 1.5).abs() < 1e-9);
        t.set(&TremoloSettings { sync: TremoloSync::TripletEighth, ..on_at_4hz() });
        assert!((t.rate() - 6.0).abs() < 1e-9);
        // Held to the rate range, and the knob is used when the host reports no tempo.
        t.set(&TremoloSettings { sync: TremoloSync::Sixteenth, ..on_at_4hz() });
        t.set_tempo(Some(600.0));
        assert_eq!(t.rate(), TREMOLO_RATE_HZ.1 as f64);
        t.set_tempo(None);
        assert_eq!(t.rate(), 4.0);
        t.set(&TremoloSettings { sync: TremoloSync::Free, ..on_at_4hz() });
        t.set_tempo(Some(120.0));
        assert_eq!(t.rate(), 4.0);
    }

    #[test]
    fn the_f64_phase_stays_on_the_beat_for_ten_minutes() {
        // Accumulating in f64 matches the exact phase to well under a sample at 15 Hz.
        let (rate, sr) = (15.0f64, 48_000.0f64);
        let mut phase = 0.0f64;
        for _ in 0..(600.0 * sr) as usize {
            phase = (phase + rate / sr).fract();
        }
        let exact = (rate * 600.0).fract();
        let drift = (phase - exact).abs().min(1.0 - (phase - exact).abs());
        assert!(drift < 1e-6, "drift {drift} of a cycle");
    }

    #[test]
    fn the_optical_dip_reaches_its_depth_at_the_default_rate() {
        let s = TremoloSettings { shape: TremoloShape::Optical, depth: 1.0, ..on_at_4hz() };
        let y = tremolo_run(s, None, 1000.0, 6.0);
        let env = envelope(&y, 1000.0);
        let steady = &env[96_000..];
        let lo = steady.iter().cloned().fold(f32::MAX, f32::min);
        let hi = steady.iter().cloned().fold(f32::MIN, f32::max);
        assert!(lo / hi < 0.2, "optical dips only to {}", lo / hi);
    }

    #[test]
    fn the_steady_split_is_flat_at_zero_depth() {
        // The Linkwitz-Riley sum has a flat magnitude, so at zero depth the bass and the top
        // pass at their own level.
        let s = TremoloSettings { depth: 0.0, lows: TremoloLows::Steady, ..on_at_4hz() };
        for f in [41.2f32, 1000.0] {
            let db = swing_db(&tremolo_run(s, None, f, 6.0), f);
            assert!(db.abs() < 0.1, "{f} Hz at zero depth: {db} dB");
        }
    }

    #[test]
    fn reverb_has_a_tail_that_dies_away() {
        let mut rv = Reverb::new(SR);
        rv.set(&ReverbSettings { on: true, decay: 0.5, tone: 0.5, low_cut: 0.3, mix: 1.0, duck: 0.0, trails: true });
        let out = run(96_000, |i| if i < 4_800 { sine(i, 220.0, 0.5) } else { 0.0 }, |f| rv.process(f, 1));
        let tail = rms(&out[9_600..19_200]);
        assert!(tail > 1e-3, "{tail}");
        assert!(rms(&out[86_000..]) < tail * 0.1);
        assert!(out.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn hadamard_rows_are_orthonormal() {
        for i in 0..8 {
            for j in 0..8 {
                let d: f32 = (0..8).map(|k| hadamard(i, k) * hadamard(j, k)).sum::<f32>() * HADAMARD_SCALE * HADAMARD_SCALE;
                let want = if i == j { 1.0 } else { 0.0 };
                assert!((d - want).abs() < 1e-5, "{i} {j} {d}");
            }
        }
    }

    /// The broadband T60 from the Schroeder integral, fitted between -5 and -25 dB.
    fn t60_of(ir: &[f32]) -> f64 {
        let n = ir.len();
        let mut edc = vec![0f64; n];
        let mut acc = 0f64;
        for i in (0..n).rev() {
            acc += (ir[i] * ir[i]) as f64;
            edc[i] = acc;
        }
        let db0 = 10.0 * edc[0].log10();
        let (mut ts, mut ds) = (Vec::new(), Vec::new());
        for (i, e) in edc.iter().enumerate() {
            let db = 10.0 * e.max(1e-30).log10() - db0;
            if (-25.0..=-5.0).contains(&db) {
                ts.push(i as f64 / SR as f64);
                ds.push(db);
            }
        }
        let n = ts.len() as f64;
        let (mt, my) = (ts.iter().sum::<f64>() / n, ds.iter().sum::<f64>() / n);
        let num: f64 = ts.iter().zip(&ds).map(|(a, b)| (a - mt) * (b - my)).sum();
        let den: f64 = ts.iter().map(|a| (a - mt) * (a - mt)).sum();
        -60.0 / (num / den)
    }

    #[test]
    fn dense_decays_at_the_time_it_is_set_for() {
        let mut d = Dense::new(SR);
        d.set(1.5, 0.0);
        let mut ir = vec![0f32; (5.0 * SR) as usize];
        for (i, v) in ir.iter_mut().enumerate() {
            *v = d.frame(if i == 0 { 1.0 } else { 0.0 })[0];
        }
        assert!(ir.iter().all(|v| v.is_finite()));
        let t = t60_of(&ir);
        assert!((t - 1.5).abs() < 0.15, "t60 {t}");
    }

    #[test]
    fn dense_builds_its_echoes_into_a_dense_tail_quickly() {
        let mut d = Dense::new(SR);
        d.set(dense_t60(0.5), 0.4);
        let ir: Vec<f32> = (0..(0.2 * SR) as usize).map(|i| d.frame(if i == 0 { 1.0 } else { 0.0 })[0]).collect();
        // Normalized echo density over 20 ms at 0.1 s: 1 is what a fully mixed tail gives.
        let start = (0.1 * SR) as usize;
        let seg = &ir[start..start + (0.02 * SR) as usize];
        let rms = (seg.iter().map(|x| x * x).sum::<f32>() / seg.len() as f32).sqrt();
        let density = seg.iter().filter(|x| x.abs() > rms).count() as f32 / seg.len() as f32 / 0.3173;
        assert!(density > 0.8, "density {density}");
    }

    #[test]
    fn dense_stays_bounded_and_decays() {
        let mut rv = Reverb::new(SR);
        rv.set(&ReverbSettings { on: true, decay: 1.0, tone: 0.0, low_cut: 0.0, mix: 1.0, duck: 0.0, trails: true });
        let out = run(6 * 44_100, |i| if i < 4_800 { sine(i, 41.2, 0.9) } else { 0.0 }, |f| rv.process(f, 2));
        assert!(out.iter().all(|v| v.is_finite() && v.abs() < 10.0));
        assert!(rms(&out[5 * 44_100..]) < 1e-2);
    }

    #[test]
    fn ducking_pulls_the_wet_down_while_the_bass_plays() {
        let mut rv = Reverb::new(SR);
        rv.set(&ReverbSettings { on: true, decay: 0.5, tone: 0.5, low_cut: 0.0, mix: 1.0, duck: 1.0, trails: true });
        for _ in 0..4_800 {
            rv.duck_gain(0.5);
        }
        assert!(rv.duck_gain(0.5) < 0.05);
        for _ in 0..SR as usize {
            rv.duck_gain(0.0);
        }
        assert!(rv.duck_gain(0.0) > 0.95);
    }

    /// The steady level of a sine through a wah at a fixed position and settings.
    fn wah_level(s: WahSettings, hz: f32) -> f32 {
        let mut w = Wah::new(SR);
        w.set(&s);
        rms(&run(24_000, |i| sine(i, hz, 0.1), |f| w.process(f, 1))[12_000..])
    }

    fn wah_at(position: f32, range: usize, lows: f32, q_follow: f32) -> WahSettings {
        WahSettings { on: true, position, q: 0.5, mix: 1.0, range, lows, q_follow }
    }

    #[test]
    fn wah_peaks_where_its_position_says() {
        let (lo, hi) = WAH_RANGES[0];
        let level_at = |position: f32, hz: f32| wah_level(wah_at(position, 0, 0.0, 0.0), hz);
        // Heel down favours the low-mids, toe down the highs.
        assert!(level_at(0.0, lo) > level_at(1.0, lo) * 2.0);
        assert!(level_at(1.0, hi) > level_at(0.0, hi) * 2.0);
    }

    #[test]
    fn the_low_pass_share_keeps_the_low_e_under_the_wah() {
        // A low E (41.2 Hz) sits far below the band-pass centre. The low-pass share keeps it.
        let band_only = wah_level(wah_at(0.0, 0, 0.0, 0.0), 41.2);
        let with_lows = wah_level(wah_at(0.0, 0, 0.5, 0.0), 41.2);
        assert!(with_lows > band_only * 2.0, "{band_only} {with_lows}");
    }

    #[test]
    fn q_follow_leaves_the_heel_alone_and_thins_the_toe() {
        // At the heel the centre is the bottom of the range, so Q is the base Q either way.
        let heel_fixed = wah_level(wah_at(0.0, 0, 0.5, 0.0), 180.0);
        let heel_follow = wah_level(wah_at(0.0, 0, 0.5, 1.0), 180.0);
        assert!((heel_fixed - heel_follow).abs() < 1e-4, "{heel_fixed} {heel_follow}");
        // At the toe Q falls, so the peak widens and the level away from it rises.
        let off_peak = 900.0;
        let toe_fixed = wah_level(wah_at(1.0, 0, 0.5, 0.0), off_peak);
        let toe_follow = wah_level(wah_at(1.0, 0, 0.5, 1.0), off_peak);
        assert!(toe_follow > toe_fixed * 1.05, "{toe_fixed} {toe_follow}");
    }

    #[test]
    fn the_guitar_range_sweeps_higher_than_the_bass_range() {
        // At the toe, the guitar range is centred near 2.2 kHz, where a bass wah is past its peak.
        let guitar = wah_level(wah_at(1.0, 1, 0.5, 1.0), 2_000.0);
        let bass = wah_level(wah_at(1.0, 0, 0.5, 1.0), 2_000.0);
        assert!(guitar > bass, "{guitar} {bass}");
        assert!((wah_hz(1, 0.0) - 350.0).abs() < 0.01);
        assert!((wah_hz(0, 1.0) - 1_600.0).abs() < 0.01);
    }

    #[test]
    fn the_wah_stays_finite_at_its_extremes() {
        for range in [0, 1] {
            for position in [0.0, 1.0] {
                for lows in [0.0, 1.0] {
                    for q_follow in [0.0, 1.0] {
                        for q in [0.0, 1.0] {
                            let mut w = Wah::new(SR);
                            w.set(&WahSettings { on: true, position, q, mix: 1.0, range, lows, q_follow });
                            let out = run(4_800, |i| sine(i, 41.2, 1.0), |f| w.process(f, 1));
                            assert!(out.iter().all(|v| v.is_finite()));
                        }
                    }
                }
            }
        }
    }

    /// A sustained bass note: harmonics 1/k^1.3 for k = 1..8, as the freeze research used (ADR 0045).
    fn bass_note(i: usize, f0: f32) -> f32 {
        let t = i as f32 / SR;
        let (mut sum, mut norm) = (0.0f32, 0.0f32);
        for k in 1..=8 {
            let a = (k as f32).powf(-1.3);
            sum += a * (TAU * k as f32 * f0 * t).sin();
            norm += a;
        }
        0.3 * sum / norm
    }

    fn samples_of(seconds: f32) -> usize {
        (seconds * SR) as usize
    }

    fn freeze_settings(on: bool, level: f32, dry: f32, octave: f32, octave_up: bool) -> FreezeSettings {
        FreezeSettings { on, level, dry, swell_ms: 300.0, octave, octave_up }
    }

    #[test]
    fn the_period_finder_finds_each_bass_note() {
        let mut finder = PeriodFinder::new(SR);
        for f0 in [30.0, 41.2, 55.0, 110.0] {
            for (i, w) in finder.window.iter_mut().enumerate() {
                *w = bass_note(i, f0);
            }
            let est = finder.estimate();
            assert!((est - SR / f0).abs() < 0.5, "{f0} Hz: {est} vs {}", SR / f0);
        }
    }

    #[test]
    fn the_held_loop_does_not_ripple_at_any_bass_note() {
        // The loop is a whole number of periods, so the one-cycle level stays flat at every note
        // (the old fixed quarter-second loop rippled 3.8 dB at 30 Hz, ADR 0045).
        for f0 in [30.0, 41.2, 55.0, 110.0] {
            let mut fr = Freeze::new(SR);
            fr.set(&freeze_settings(false, 1.0, 0.0, 0.0, false));
            run(samples_of(1.0), |i| bass_note(i, f0), |f| fr.process(f, 1));
            fr.set(&freeze_settings(true, 1.0, 0.0, 0.0, false));
            let out = run(samples_of(1.5), |_| 0.0, |f| fr.process(f, 1));
            let window = (SR / f0).round() as usize;
            let cycles: Vec<f32> = out[samples_of(0.5)..].chunks(window).filter(|c| c.len() == window).map(rms).collect();
            let (lo, hi) = cycles.iter().fold((f32::MAX, 0f32), |(lo, hi), &v| (lo.min(v), hi.max(v)));
            let ripple = 20.0 * (hi / lo).log10();
            assert!(ripple < 0.5, "{f0} Hz: {ripple} dB");
        }
    }

    #[test]
    fn the_octave_layer_plays_an_octave_down_and_up() {
        for (up, expect_hz) in [(false, 27.5), (true, 110.0)] {
            let mut fr = Freeze::new(SR);
            fr.set(&freeze_settings(false, 0.0, 0.0, 1.0, up));
            run(samples_of(1.0), |i| bass_note(i, 55.0), |f| fr.process(f, 1));
            fr.set(&freeze_settings(true, 0.0, 0.0, 1.0, up));
            let out = run(samples_of(1.5), |_| 0.0, |f| fr.process(f, 1));
            let mut finder = PeriodFinder::new(SR);
            for (w, &x) in finder.window.iter_mut().zip(&out[samples_of(0.5)..]) {
                *w = x;
            }
            let est = finder.estimate();
            let expect = SR / expect_hz;
            assert!((est - expect).abs() < 2.0, "up {up}: {est} vs {expect}");
        }
    }

    #[test]
    fn the_octave_layer_has_no_clicks_at_the_seam() {
        for up in [false, true] {
            let mut fr = Freeze::new(SR);
            fr.set(&freeze_settings(false, 0.0, 0.0, 1.0, up));
            run(samples_of(1.0), |i| bass_note(i, 55.0), |f| fr.process(f, 1));
            fr.set(&freeze_settings(true, 0.0, 0.0, 1.0, up));
            let out = run(samples_of(2.0), |_| 0.0, |f| fr.process(f, 1));
            let worst = out[samples_of(0.5)..].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
            assert!(worst < 0.05, "up {up}: {worst}");
        }
    }

    #[test]
    fn the_period_finder_timing() {
        // Run with --ignored --nocapture: the switch-on cost is one search over the window.
        let mut finder = PeriodFinder::new(SR);
        for (i, w) in finder.window.iter_mut().enumerate() {
            *w = bass_note(i, 41.2);
        }
        let t = std::time::Instant::now();
        let mut acc = 0.0;
        for _ in 0..100 {
            acc += finder.estimate();
        }
        println!("estimate: {:.3} ms per call ({acc:.1})", t.elapsed().as_secs_f64() * 1e3 / 100.0);
    }

    #[test]
    fn freeze_holds_the_note_after_it_stops() {
        let mut fr = Freeze::new(SR);
        fr.set(&freeze_settings(false, 1.0, 1.0, 0.0, false));
        run(24_000, |i| sine(i, 110.0, 0.3), |f| fr.process(f, 1));
        fr.set(&freeze_settings(true, 1.0, 1.0, 0.0, false));
        // The note stops, and the held sound carries on.
        let out = run(48_000, |_| 0.0, |f| fr.process(f, 1));
        assert!(rms(&out[24_000..]) > 0.1, "{}", rms(&out[24_000..]));
        // And it loops without clicks.
        let worst = out[2_000..].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        assert!(worst < 0.1, "{worst}");
    }

    fn crush_settings(bits: f32, rate_hz: f32, lows: f32, mix: f32) -> BitcrusherSettings {
        BitcrusherSettings { on: true, bits, rate_hz, mix, lows, level_db: 0.0, alias: false }
    }

    /// The amplitude of the sine at `hz` in `out[from..]`, and the RMS of what a sine at `hz`
    /// doesn't explain (distortion, aliasing, leakage), both as a best fit with its phase free.
    fn fit(out: &[f32], from: usize, hz: f32) -> (f32, f32) {
        let (mut sc, mut ss) = (0.0f64, 0.0f64);
        let n = (out.len() - from) as f64;
        for (j, &v) in out.iter().enumerate().skip(from) {
            let p = TAU as f64 * hz as f64 * j as f64 / SR as f64;
            sc += v as f64 * p.cos();
            ss += v as f64 * p.sin();
        }
        let (a, b) = (2.0 * sc / n, 2.0 * ss / n);
        let mut e2 = 0.0f64;
        for (j, &v) in out.iter().enumerate().skip(from) {
            let p = TAU as f64 * hz as f64 * j as f64 / SR as f64;
            let r = v as f64 - (a * p.cos() + b * p.sin());
            e2 += r * r;
        }
        ((a * a + b * b).sqrt() as f32, (e2 / n).sqrt() as f32)
    }

    #[test]
    fn the_bass_below_the_split_is_clean_at_full_lows() {
        // A low E crushed to 2 bits at 1 kHz with Lows and Mix at 1. The bass is all in the clean
        // low band, so the crush leaves no error on it (the old 2nd-order split leaked about -31 dB).
        let mut bc = Bitcrusher::new(SR);
        bc.set(&crush_settings(2.0, 1_000.0, 1.0, 1.0));
        let out = run(96_000, |i| sine(i, 41.0, 0.5), |f| bc.process(f, 1));
        let (amp, residual) = fit(&out, 48_000, 41.0);
        assert!((amp - 0.5).abs() < 0.005, "{amp}");
        assert!(residual < 1e-3, "{residual}");
    }

    #[test]
    fn the_dry_at_half_mix_keeps_the_fundamental_level() {
        // At Lows 1 and Mix 50 %, the dry is the split's allpass sum, so its phase matches the
        // wet's and a 100 Hz tone isn't combed. A plain dry would cancel part of it.
        let mut bc = Bitcrusher::new(SR);
        bc.set(&crush_settings(16.0, 22_000.0, 1.0, 0.5));
        let out = run(96_000, |i| sine(i, 100.0, 0.5), |f| bc.process(f, 1));
        let (amp, _) = fit(&out, 48_000, 100.0);
        assert!((amp - 0.5).abs() < 0.01, "{amp}");
    }

    #[test]
    fn the_extra_anti_alias_cuts_the_alias() {
        // A 4.7 kHz tone held at 6 kHz folds down to 1.3 kHz. At 16 bits the quantizer doesn't
        // mask it. The 8th-order filter cuts it about 40 dB more than the crusher's own 4th.
        let alias_at_1_3_khz = |alias: bool| {
            let mut bc = Bitcrusher::new(SR);
            bc.set(&BitcrusherSettings { alias, ..crush_settings(16.0, 6_000.0, 0.0, 1.0) });
            let out = run(96_000, |i| sine(i, 4_700.0, 0.5), |f| bc.process(f, 1));
            fit(&out, 48_000, 1_300.0).0
        };
        let fourth = alias_at_1_3_khz(false);
        let eighth = alias_at_1_3_khz(true);
        assert!(fourth > 0.01, "{fourth}");
        assert!(eighth < fourth / 10.0, "4th {fourth}, 8th {eighth}");
    }

    #[test]
    fn crushing_takes_away_resolution() {
        // The error against the same pipeline at 24 bits, so the filters' delay cancels out and
        // what's left is the bit depth's alone. The rate is at full, so nothing is held.
        let run_at = |bits: f32| {
            let mut bc = Bitcrusher::new(SR);
            bc.set(&crush_settings(bits, SR, 0.0, 1.0));
            run(24_000, |i| sine(i, 110.0, 0.5), |f| bc.process(f, 1))
        };
        let reference = run_at(24.0);
        let error = |bits: f32| {
            let out = run_at(bits);
            (out[12_000..].iter().zip(&reference[12_000..]).map(|(y, r)| (y - r).powi(2)).sum::<f32>() / 12_000.0).sqrt()
        };
        let coarse = error(3.0);
        let fine = error(12.0);
        assert!(coarse > 0.02, "3 bits: {coarse}");
        assert!(coarse > 10.0 * fine, "3 bits {coarse}, 12 bits {fine}");
    }

    #[test]
    fn rate_reduction_holds_each_sample() {
        // The rate's hold, as the crusher's own settings give it: 8 kHz at 48 kHz holds for 6.
        let settings = crusher_settings(&crush_settings(24.0, 8_000.0, 0.0, 1.0), SR);
        assert_eq!(settings.period, 6.0);
        // The filters off, so the holds show as they are.
        let plain = CrusherSettings { pre_filter: false, post_filter: false, dc_blocker: false, ..settings };
        let mut c = Crusher::new(SR, &plain);
        let mut runs = Vec::new();
        let mut last = f32::NAN;
        let mut length = 0;
        for i in 0..4_800 {
            let mut frame = [i as f32 / 4_800.0, 0.0];
            c.process(&plain, &mut frame[..1]);
            if frame[0] == last {
                length += 1;
            } else {
                if length > 0 {
                    runs.push(length);
                }
                last = frame[0];
                length = 1;
            }
        }
        // The first run starts before the first hold is taken, so it may be short.
        assert!(runs[1..].iter().all(|&r| r == 6), "{runs:?}");
    }

    #[test]
    fn lows_keep_a_low_e_through_the_crush() {
        // A low E (41.2 Hz) crushed to 2 bits at 1 kHz. Compared below 100 Hz with the note that
        // went in: with Lows up the low end is the clean note, with Lows down the crush takes it
        // and its square-ish shape comes back.
        let e = 41.2;
        let low_error = |lows: f32| {
            let mut bc = Bitcrusher::new(SR);
            bc.set(&crush_settings(2.0, 1_000.0, lows, 1.0));
            let out = run(96_000, |i| sine(i, e, 0.5), |f| bc.process(f, 1));
            // The reference is the clean note through the pedal's own crossover, and both sides
            // then go through a low pass at 100 Hz, so only what the crush leaves in the low end counts.
            // The crossover is the pedal's own 4th-order split (ADR 0048), so the clean low band
            // has the same phase on both sides.
            let mut crossover = [Biquad::new(Coeffs::lowpass(SR, CRUSH_LOWS_HZ, 0.707)); 2];
            let lowpass = || [Biquad::new(Coeffs::lowpass(SR, 100.0, 0.707)); 2];
            let (mut wet_lp, mut dry_lp) = (lowpass(), lowpass());
            let mut sum = 0.0;
            for (i, &y) in out.iter().enumerate().skip(24_000) {
                let mut wet_now = wet_lp[0].process(y);
                wet_now = wet_lp[1].process(wet_now);
                let [c0, c1] = &mut crossover;
                let mut dry_now = c1.process(c0.process(sine(i, e, 0.5)));
                dry_now = dry_lp[0].process(dry_now);
                dry_now = dry_lp[1].process(dry_now);
                sum += (wet_now - dry_now).powi(2);
            }
            (sum / 72_000.0).sqrt()
        };
        let with_lows = low_error(1.0);
        let without = low_error(0.0);
        assert!(with_lows < 0.02, "lows up: {with_lows}");
        assert!(without > 3.0 * with_lows, "lows up {with_lows}, down {without}");
    }

    #[test]
    fn off_is_a_bit_exact_bypass() {
        let mut bc = Bitcrusher::new(SR);
        bc.set(&BitcrusherSettings { on: false, ..crush_settings(2.0, 1_000.0, 0.0, 1.0) });
        let out = run(4_800, |i| sine(i, 110.0, 0.4), |f| bc.process(f, 1));
        for (i, y) in out.iter().enumerate() {
            assert_eq!(y.to_bits(), sine(i, 110.0, 0.4).to_bits());
        }
        assert!(bc.fade.off());
    }

    #[test]
    fn stays_finite_at_the_extremes() {
        for (bits, rate, lows, mix, level) in [
            (1.0, 1_000.0, 0.0, 0.0, -24.0),
            (1.0, 1_000.0, 1.0, 1.0, 12.0),
            (16.0, 22_000.0, 1.0, 1.0, 12.0),
            (16.0, 22_000.0, 0.5, 0.5, -24.0),
            (6.0, 1_000.0, 1.0, 1.0, 0.0),
        ] {
            let mut bc = Bitcrusher::new(SR);
            bc.set(&BitcrusherSettings { alias: true, ..crush_settings(bits, rate, lows, mix) });
            bc.level = db_to_gain(level);
            let out = run(20_000, |i| (if i % 97 < 48 { 1.0 } else { -1.0 }) * (i as f32 * 0.01).sin(), |f| bc.process(f, 1));
            assert!(out.iter().all(|v| v.is_finite()), "{bits} {rate} {lows} {mix} {level}");
        }
    }
}

/// The DI preamp's tests (ADR 0055): ported from the research prototype, run on the real pedal.
#[cfg(test)]
mod di_tests {
    use super::*;

    const SR: f32 = 48_000.0;
    const LEN: usize = 96_000;
    const SETTLE: usize = 24_000;

    fn flat(valve: bool) -> DiSettings {
        DiSettings { on: true, blend: 0.0, drive: 0.5, valve, low_cut_hz: 0.0, grunt_db: 0.0, mid_db: 0.0, mid_high: false, attack_db: 0.0, presence_db: 0.0, level_db: 0.0 }
    }

    fn sines(parts: &[(f32, f32)], n: usize) -> Vec<f32> {
        (0..n).map(|i| parts.iter().map(|&(f, a)| a * (TAU * f * i as f32 / SR).sin()).sum()).collect()
    }

    fn run(s: DiSettings, input: &[f32]) -> Vec<f32> {
        let mut d = DiPreamp::new(SR);
        d.set(&s);
        input
            .iter()
            .map(|&x| {
                let mut f = [x, 0.0];
                d.process(&mut f, 1);
                f[0]
            })
            .collect()
    }

    /// The amplitude of one frequency in a Hann-windowed block, by a single-bin DFT.
    fn amp_at(y: &[f32], freq: f32) -> f32 {
        let n = y.len();
        let (mut re, mut im, mut wsum) = (0f64, 0f64, 0f64);
        for (i, &s) in y.iter().enumerate() {
            let w = 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / (n - 1) as f64).cos();
            let ph = 2.0 * std::f64::consts::PI * freq as f64 * i as f64 / SR as f64;
            re += s as f64 * w * ph.cos();
            im += s as f64 * w * ph.sin();
            wsum += w;
        }
        (2.0 * (re * re + im * im).sqrt() / wsum) as f32
    }

    /// Harmonics 2, 3 and 4 in dB relative to the fundamental.
    fn harmonics(s: DiSettings, f0: f32, amp: f32) -> (f32, f32, f32) {
        let y = run(s, &sines(&[(f0, amp)], LEN));
        let y = &y[SETTLE..];
        let fund = amp_at(y, f0);
        let db = |a: f32| 20.0 * (a / fund).log10();
        (db(amp_at(y, 2.0 * f0)), db(amp_at(y, 3.0 * f0)), db(amp_at(y, 4.0 * f0)))
    }

    /// The 27, 28, 109 and 137 Hz products of a 55 and 82 Hz pair at 0.15 each, in dB relative to 0.15.
    fn intermod(s: DiSettings) -> [f32; 4] {
        let a = 0.15;
        let y = run(s, &sines(&[(55.0, a), (82.0, a)], LEN));
        let y = &y[SETTLE..];
        [27.0, 28.0, 109.0, 137.0].map(|f| 20.0 * (amp_at(y, f) / a).max(1e-9).log10())
    }

    fn tone_db(s: &DiSettings, freq: f32) -> f32 {
        di_tone_stack(SR, s).iter().map(|c| c.magnitude_db(SR, freq)).sum()
    }

    #[test]
    fn full_blend_is_the_bass_untouched() {
        // Blend at 1 returns the input bit for bit, whatever the other controls are.
        let s = DiSettings { blend: 1.0, drive: 1.0, grunt_db: 12.0, mid_db: -12.0, presence_db: 9.0, low_cut_hz: 160.0, valve: true, ..flat(true) };
        let input = sines(&[(55.0, 0.2), (220.0, 0.05)], 4_096);
        assert_eq!(run(s, &input), input);
    }

    #[test]
    fn valve_is_the_even_harmonic_voicing() {
        let (valve_h2, _, _) = harmonics(DiSettings { drive: 0.3, ..flat(true) }, 55.0, 0.15);
        let (tight_h2, tight_h3, _) = harmonics(DiSettings { drive: 0.3, ..flat(false) }, 55.0, 0.15);
        assert!(valve_h2 > tight_h2 + 5.0, "valve H2 {valve_h2} vs tight H2 {tight_h2}");
        assert!(tight_h3 > tight_h2, "tight should be odd-dominated: H2 {tight_h2}, H3 {tight_h3}");
    }

    #[test]
    fn the_low_cut_takes_the_109_hz_product_down() {
        // Absolute levels: the cut also lowers the fundamentals linearly (ADR 0055), so this only
        // checks that the product falls by more than 3 dB.
        let open = intermod(DiSettings { drive: 0.7, ..flat(false) });
        let cut = intermod(DiSettings { drive: 0.7, low_cut_hz: 120.0, ..flat(false) });
        assert!(cut[2] < open[2] - 3.0, "109 Hz open {} dB, with the cut {} dB", open[2], cut[2]);
    }

    #[test]
    fn the_mid_switch_moves_the_mid_band() {
        let off = DiSettings { mid_db: 6.0, ..flat(false) };
        let high = DiSettings { mid_db: 6.0, mid_high: true, ..flat(false) };
        assert!(tone_db(&off, 500.0) > tone_db(&high, 500.0) + 2.0);
        assert!(tone_db(&high, 800.0) > tone_db(&off, 800.0) + 2.0);
    }

    #[test]
    fn every_control_at_its_extremes_stays_finite() {
        for valve in [false, true] {
            for low_cut in [0.0, 200.0] {
                let s = DiSettings {
                    on: true,
                    blend: 0.0,
                    drive: 1.0,
                    valve,
                    low_cut_hz: low_cut,
                    grunt_db: 12.0,
                    mid_db: 12.0,
                    mid_high: true,
                    attack_db: 12.0,
                    presence_db: 12.0,
                    level_db: 12.0,
                };
                let out = run(s, &sines(&[(27.0, 1.0), (1_000.0, 1.0)], 20_000));
                assert!(out.iter().all(|v| v.is_finite()), "valve {valve} cut {low_cut} produced a non-finite sample");
            }
        }
    }

    #[test]
    fn off_is_a_bit_exact_bypass() {
        let input = sines(&[(110.0, 0.4)], 4_800);
        let out = run(DiSettings { on: false, drive: 1.0, valve: true, ..flat(false) }, &input);
        for (y, x) in out.iter().zip(&input) {
            assert_eq!(y.to_bits(), x.to_bits());
        }
    }
}
