//! The effects added beside the first seven pedals (ADR 0018): tuner, synth, fuzz, noise gate,
//! phaser, flanger, tremolo, reverb, wah and freeze, and the bitcrusher (ADR 0025). Each follows the same shape as the pedals
//! in `pedals.rs`: a `set` once a block, a `process` on one frame, and a footswitch fade. All
//! memory is allocated in `new`.

use crate::analogue::{ln_cosh, Adaa};
use crate::analyzer::Analyzer;
use crate::crusher::{period_for_hz, Crusher, Settings as CrusherSettings};
use crate::dsp::{db_to_gain, flush, one_pole, Biquad, Coeffs, DelayLine, Fade, Svf};
use crate::pedals::{Frame, MAX_CHANNELS};
use nice_plug::prelude::Enum;
use std::f32::consts::{PI, TAU};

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
}

pub struct Tuner {
    pub(crate) fade: Fade,
    analyzer: Analyzer,
    mute: bool,
    on: bool,
}

impl Tuner {
    pub fn new(sr: f32) -> Self {
        Self { fade: Fade::new(false, sr), analyzer: Analyzer::new(sr), mute: true, on: false }
    }

    pub fn set(&mut self, s: &TunerSettings) {
        self.fade.set(s.on);
        self.mute = s.mute;
        self.on = s.on;
    }

    /// The note being played, in Hz, or 0 with no clear note or the tuner off.
    pub fn freq(&self) -> f32 {
        if self.on {
            self.analyzer.freq().unwrap_or(0.0)
        } else {
            0.0
        }
    }

    pub fn process(&mut self, frame: &mut Frame, n: usize) {
        let fade = self.fade.next();
        if fade == 0.0 {
            return;
        }
        // It listens to what comes into it, and passes it on unless muted.
        self.analyzer.push(mono(frame, n));
        if self.mute {
            for x in &mut frame[..n] {
                *x -= *x * fade;
            }
        }
    }

    pub fn reset(&mut self) {
        self.analyzer.reset();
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

/// A monophonic bass synth: it follows the note's pitch from its zero crossings and plays an
/// oscillator through an envelope-swept filter, at the note's own dynamics.
pub struct Synth {
    pub(crate) fade: Fade,
    sr: f32,
    track: [Biquad; 2],
    positive: bool,
    floor: f32,
    since_crossing: f32,
    /// The tracked pitch, and where the oscillator's pitch is gliding.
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
                self.target_hz = hz;
            }
            self.since_crossing = 0.0;
        } else if self.positive && low < -h {
            self.positive = false;
        }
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
}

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
    /// Anti-aliases the clipper without oversampling, so it adds no latency (ADR 0025).
    adaa: [Adaa; MAX_CHANNELS],
    gain: f32,
    blend: f32,
    level: f32,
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
            adaa: [Adaa::default(); MAX_CHANNELS],
            gain: 10.0,
            blend: 0.0,
            level: 1.0,
        }
    }

    pub fn set(&mut self, s: &FuzzSettings) {
        self.fade.set(s.on);
        self.gain = fuzz_gain(s.fuzz);
        self.blend = s.blend;
        self.level = db_to_gain(s.level_db) * 0.6;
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
            let clipped = self.adaa[c].process(*x * self.gain, fuzz_curve, fuzz_antiderivative);
            let fuzzed = self.tone[c].process(self.dc[c].process(clipped));
            let first = self.lows[c][0].process(*x);
            let clean_lows = self.lows[c][1].process(first);
            let out = fuzzed * self.level + clean_lows * self.blend * 1.5;
            *x += (out - *x) * fade;
        }
    }

    pub fn reset(&mut self) {
        for b in self.dc.iter_mut().chain(&mut self.tone).chain(self.lows.iter_mut().flatten()) {
            b.reset();
        }
        for a in &mut self.adaa {
            a.reset();
        }
    }
}

// ------------------------------------------------------------------------ gate

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GateSettings {
    pub on: bool,
    pub threshold_db: f32,
    pub release_ms: f32,
}

/// How far under the threshold the level has to fall before the gate closes, so it doesn't
/// chatter on a note that hovers at the threshold.
pub const GATE_HYSTERESIS_DB: f32 = 6.0;

pub struct Gate {
    pub(crate) fade: Fade,
    sr: f32,
    env: f32,
    env_release: f32,
    open: bool,
    gain: f32,
    gain_attack: f32,
    gain_release: f32,
    threshold: f32,
    close_below: f32,
}

impl Gate {
    pub fn new(sr: f32) -> Self {
        Self {
            fade: Fade::new(false, sr),
            sr,
            env: 0.0,
            env_release: one_pole(sr, 0.01),
            open: false,
            gain: 0.0,
            gain_attack: one_pole(sr, 0.0008),
            gain_release: one_pole(sr, 0.08),
            threshold: db_to_gain(-60.0),
            close_below: db_to_gain(-66.0),
        }
    }

    pub fn set(&mut self, s: &GateSettings) {
        self.fade.set(s.on);
        self.threshold = db_to_gain(s.threshold_db);
        self.close_below = db_to_gain(s.threshold_db - GATE_HYSTERESIS_DB);
        self.gain_release = one_pole(self.sr, s.release_ms * 0.001);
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
        let peak = frame[..n].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        self.env = if peak > self.env { peak } else { flush(self.env + self.env_release * (peak - self.env)) };
        if !self.open && self.env > self.threshold {
            self.open = true;
        } else if self.open && self.env < self.close_below {
            self.open = false;
        }
        let target = if self.open { 1.0 } else { 0.0 };
        let coeff = if target > self.gain { self.gain_attack } else { self.gain_release };
        self.gain = flush(self.gain + coeff * (target - self.gain));
        for x in &mut frame[..n] {
            *x += (*x * self.gain - *x) * fade;
        }
    }

    pub fn reset(&mut self) {
        self.env = 0.0;
        self.open = false;
        self.gain = 0.0;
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
/// The phaser works above this; the lows pass under it untouched, so the bass stays solid.
pub const PHASER_CROSSOVER_HZ: f32 = 120.0;
pub const PHASER_MIN_HZ: f32 = 150.0;

/// The phaser's sweep at LFO position `lfo` (0 to 1) for a Depth setting, in Hz.
pub fn phaser_hz(lfo: f32, depth: f32) -> f32 {
    PHASER_MIN_HZ * (1.0 + depth * 15.0).powf(lfo)
}

pub struct Phaser {
    pub(crate) fade: Fade,
    sr: f32,
    /// One-pole allpass states, per channel and stage.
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
        for (c, x) in frame[..n].iter_mut().enumerate() {
            // The right channel's sweep runs a quarter cycle ahead.
            let lfo = 0.5 + 0.5 * ((self.phase + 0.25 * c as f32) * TAU).sin();
            let hz = phaser_hz(lfo, self.s.depth).min(self.sr * 0.4);
            let t = (PI * hz / self.sr).tan();
            let a = (t - 1.0) / (t + 1.0);
            let first = self.lows[c][0].process(*x);
            let lows = self.lows[c][1].process(first);
            let first = self.highs[c][0].process(*x);
            let highs = self.highs[c][1].process(first);
            let mut y = highs + self.last[c] * self.s.feedback.clamp(0.0, 0.9);
            for z in &mut self.state[c] {
                // A first-order allpass: y = a*x + z; z = x - a*y.
                let out = a * y + *z;
                *z = flush(y - a * out);
                y = out;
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
}

pub const FLANGER_MIN_MS: f32 = 0.5;
pub const FLANGER_MAX_DEPTH_MS: f32 = 7.0;
/// The flanged copy is high-passed here, so the lows stay solid.
pub const FLANGER_LOW_CUT_HZ: f32 = 150.0;

pub struct Flanger {
    pub(crate) fade: Fade,
    sr: f32,
    lines: [DelayLine; MAX_CHANNELS],
    low_cut: [Biquad; MAX_CHANNELS],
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
            last: [0.0; MAX_CHANNELS],
            phase: 0.0,
            s: FlangerSettings { on: false, rate_hz: 0.3, depth: 0.6, feedback: 0.5, mix: 0.5 },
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
        for (c, x) in frame[..n].iter_mut().enumerate() {
            let lfo = 0.5 + 0.5 * ((self.phase + 0.25 * c as f32) * TAU).sin();
            let ms = FLANGER_MIN_MS + self.s.depth * FLANGER_MAX_DEPTH_MS * lfo;
            let line = &mut self.lines[c];
            let delayed = line.read(ms * 0.001 * self.sr);
            line.push(*x + delayed * self.s.feedback.clamp(0.0, 0.9));
            let wet = self.low_cut[c].process(delayed);
            let out = *x + wet * self.s.mix;
            *x += (out - *x) * fade;
            self.last[c] = delayed;
        }
    }

    pub fn reset(&mut self) {
        for l in &mut self.lines {
            l.reset();
        }
        for b in &mut self.low_cut {
            b.reset();
        }
    }
}

// --------------------------------------------------------------------- tremolo

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TremoloSettings {
    pub on: bool,
    pub rate_hz: f32,
    pub depth: f32,
    /// A choppy square wave instead of a smooth sine.
    pub square: bool,
}

/// The tremolo's gain at LFO phase `phase` (0 to 1).
pub fn tremolo_gain(phase: f32, depth: f32, square: bool) -> f32 {
    let s = (phase * TAU).sin();
    let shape = if square { (6.0 * s).tanh() } else { s };
    1.0 - depth * (0.5 + 0.5 * shape)
}

pub struct Tremolo {
    pub(crate) fade: Fade,
    sr: f32,
    phase: f32,
    s: TremoloSettings,
}

impl Tremolo {
    pub fn new(sr: f32) -> Self {
        Self { fade: Fade::new(false, sr), sr, phase: 0.0, s: TremoloSettings { on: false, rate_hz: 4.0, depth: 0.5, square: false } }
    }

    pub fn set(&mut self, s: &TremoloSettings) {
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
        let gain = tremolo_gain(self.phase, self.s.depth, self.s.square);
        for x in &mut frame[..n] {
            *x += (*x * gain - *x) * fade;
        }
    }

    pub fn reset(&mut self) {}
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
    /// The network that makes the tail (ADR 0032).
    pub engine: ReverbEngine,
    /// How far the wet level dips while the bass plays, 0 to 1. 0 is off (ADR 0032).
    pub duck: f32,
}

/// The reverb's networks. The variant ids are saved in sessions and presets: add new ones at the end.
#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReverbEngine {
    /// The Schroeder-Moorer network the board has always had: a metallic, unevenly dense tail.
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

/// How long the tail of `engine` at `decay` takes to fall 60 dB, for the editor's display.
pub fn reverb_tail_seconds(engine: ReverbEngine, decay: f32) -> f32 {
    match engine {
        ReverbEngine::Dense => dense_t60(decay),
        ReverbEngine::Classic => {
            let feedback = 0.7 + decay.clamp(0.0, 1.0) * 0.28;
            // Each pass round the longest comb (about 31 ms) loses this much: the time to -60 dB.
            0.031 * (-60.0 / (20.0 * feedback.log10()))
        }
    }
}

/// The comb and allpass lengths of the classic Schroeder-Moorer reverb at 44.1 kHz.
const COMBS: [usize; 4] = [1116, 1188, 1277, 1356];
const ALLPASSES: [usize; 2] = [556, 441];
/// The right channel's lines are this much longer, for a wide tail.
const SPREAD: usize = 23;

struct Comb {
    buf: Vec<f32>,
    pos: usize,
    store: f32,
}

impl Comb {
    fn process(&mut self, x: f32, feedback: f32, damp: f32) -> f32 {
        let out = self.buf[self.pos];
        self.store = flush(out * (1.0 - damp) + self.store * damp);
        self.buf[self.pos] = flush(x + self.store * feedback);
        self.pos = (self.pos + 1) % self.buf.len();
        out
    }
}

struct Allpass {
    buf: Vec<f32>,
    pos: usize,
}

impl Allpass {
    fn process(&mut self, x: f32) -> f32 {
        let delayed = self.buf[self.pos];
        let out = delayed - x;
        self.buf[self.pos] = flush(x + delayed * 0.5);
        self.pos = (self.pos + 1) % self.buf.len();
        out
    }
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
    combs: [Vec<Comb>; MAX_CHANNELS],
    allpasses: [Vec<Allpass>; MAX_CHANNELS],
    dense: Dense,
    engine: ReverbEngine,
    low_cut: Biquad,
    feedback: f32,
    damp: f32,
    mix: f32,
    /// Ducking: how far the wet dips with the bass, its envelope and the ballistics.
    duck: f32,
    duck_env: f32,
    attack: f32,
    release: f32,
}

impl Reverb {
    pub fn new(sr: f32) -> Self {
        let scale = sr / 44_100.0;
        let len = |l: usize, c: usize| (((l + SPREAD * c) as f32 * scale) as usize).max(4);
        Self {
            fade: Fade::new(false, sr),
            sr,
            combs: std::array::from_fn(|c| COMBS.iter().map(|&l| Comb { buf: vec![0.0; len(l, c)], pos: 0, store: 0.0 }).collect()),
            allpasses: std::array::from_fn(|c| ALLPASSES.iter().map(|&l| Allpass { buf: vec![0.0; len(l, c)], pos: 0 }).collect()),
            low_cut: Biquad::new(Coeffs::PASS),
            dense: Dense::new(sr),
            engine: ReverbEngine::Dense,
            feedback: 0.84,
            damp: 0.3,
            mix: 0.3,
            duck: 0.0,
            duck_env: 0.0,
            attack: (-1.0 / (0.010 * sr)).exp(),
            release: (-1.0 / (0.250 * sr)).exp(),
        }
    }

    pub fn set(&mut self, s: &ReverbSettings) {
        self.fade.set(s.on);
        self.engine = s.engine;
        self.feedback = 0.7 + s.decay.clamp(0.0, 1.0) * 0.28;
        self.damp = 0.05 + (1.0 - s.tone.clamp(0.0, 1.0)) * 0.6;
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
        let fade = self.fade.next();
        if fade == 0.0 {
            return;
        }
        let dry = mono(frame, n);
        let duck = self.duck_gain(dry);
        let input = self.low_cut.process(dry);
        let mut wet = [0f32; MAX_CHANNELS];
        let gain = match self.engine {
            ReverbEngine::Classic => {
                for c in 0..n {
                    let mut w: f32 = self.combs[c].iter_mut().map(|comb| comb.process(input * 0.03, self.feedback, self.damp)).sum();
                    for ap in &mut self.allpasses[c] {
                        w = ap.process(w);
                    }
                    wet[c] = w;
                }
                3.0
            }
            ReverbEngine::Dense => {
                wet = self.dense.frame(input);
                DENSE_OUT
            }
        };
        for c in 0..n {
            let x = &mut frame[c];
            let out = *x + wet[c] * self.mix * gain * duck;
            *x += (out - *x) * fade;
        }
    }

    pub fn reset(&mut self) {
        for c in 0..MAX_CHANNELS {
            for comb in &mut self.combs[c] {
                comb.buf.fill(0.0);
                comb.store = 0.0;
            }
            for ap in &mut self.allpasses[c] {
                ap.buf.fill(0.0);
            }
        }
        self.dense.reset();
        self.duck_env = 0.0;
        self.low_cut.reset();
    }
}

// ------------------------------------------------------------------------- wah

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WahSettings {
    pub on: bool,
    /// The pedal's position, heel (0) to toe (1). Automate it from the host to rock it.
    pub position: f32,
    pub q: f32,
    pub mix: f32,
}

/// A bass wah's range: lower than a guitar wah's, so heel down still growls.
pub const WAH_LOW_HZ: f32 = 180.0;
pub const WAH_HIGH_HZ: f32 = 1_600.0;

pub fn wah_hz(position: f32) -> f32 {
    WAH_LOW_HZ * (WAH_HIGH_HZ / WAH_LOW_HZ).powf(position.clamp(0.0, 1.0))
}

pub fn wah_q(q: f32) -> f32 {
    2.0 + q * 8.0
}

pub struct Wah {
    pub(crate) fade: Fade,
    sr: f32,
    filters: [Svf; MAX_CHANNELS],
    position: f32,
    smooth: f32,
    s: WahSettings,
}

impl Wah {
    pub fn new(sr: f32) -> Self {
        Self {
            fade: Fade::new(false, sr),
            sr,
            filters: [Svf::default(); MAX_CHANNELS],
            position: 0.5,
            smooth: one_pole(sr, 0.01),
            s: WahSettings { on: false, position: 0.5, q: 0.4, mix: 1.0 },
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
        let (hz, q) = (wah_hz(self.position), wah_q(self.s.q));
        for (x, f) in frame[..n].iter_mut().zip(&mut self.filters) {
            // A band-pass alone loses the low end; a bit of dry keeps the bass under the wah.
            let wet = f.bandpass(*x, self.sr, hz, q) * 1.6 + *x * 0.25;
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
}

/// How much of the sound is held, in seconds.
pub const FREEZE_SECONDS: f32 = 0.25;

/// Holds the last quarter-second when switched on and loops it seamlessly: two read heads half
/// a loop apart, each under a sine-squared window, so their gains always add up to 1.
pub struct Freeze {
    pub(crate) fade: Fade,
    sr: f32,
    history: [Vec<f32>; MAX_CHANNELS],
    write: usize,
    held: [Vec<f32>; MAX_CHANNELS],
    read: usize,
    was_on: bool,
    swell: f32,
    swell_step: f32,
    s: FreezeSettings,
}

impl Freeze {
    pub fn new(sr: f32) -> Self {
        let len = (FREEZE_SECONDS * sr) as usize;
        Self {
            fade: Fade::new(false, sr),
            sr,
            history: std::array::from_fn(|_| vec![0.0; len]),
            write: 0,
            held: std::array::from_fn(|_| vec![0.0; len]),
            read: 0,
            was_on: false,
            swell: 0.0,
            swell_step: 1.0,
            s: FreezeSettings { on: false, level: 0.8, dry: 1.0, swell_ms: 300.0 },
        }
    }

    pub fn set(&mut self, s: &FreezeSettings) {
        self.fade.set(s.on);
        if s.on && !self.was_on {
            // Switching on takes the last quarter-second and starts holding it.
            for (held, history) in self.held.iter_mut().zip(&self.history) {
                let (newer, older) = history.split_at(self.write);
                held[..older.len()].copy_from_slice(older);
                held[older.len()..].copy_from_slice(newer);
            }
            self.read = 0;
            self.swell = 0.0;
        }
        self.was_on = s.on;
        self.swell_step = 1.0 / (s.swell_ms.max(1.0) * 0.001 * self.sr);
        self.s = *s;
    }

    pub fn holding(&self) -> bool {
        self.was_on
    }

    pub fn process(&mut self, frame: &mut Frame, n: usize) {
        // It always listens, so there's something to hold the moment it's switched on.
        for (c, history) in self.history.iter_mut().enumerate() {
            history[self.write] = if c < n { frame[c] } else { 0.0 };
        }
        let len = self.history[0].len();
        self.write = (self.write + 1) % len;
        let fade = self.fade.next();
        if fade == 0.0 {
            return;
        }
        self.swell = (self.swell + self.swell_step).min(1.0);
        let other = (self.read + len / 2) % len;
        let window = |i: usize| (PI * i as f32 / len as f32).sin().powi(2);
        let (wa, wb) = (window(self.read), window(other));
        for (c, x) in frame[..n].iter_mut().enumerate() {
            let held = self.held[c][self.read] * wa + self.held[c][other] * wb;
            let out = *x * self.s.dry + held * self.s.level * self.swell;
            *x += (out - *x) * fade;
        }
        self.read = (self.read + 1) % len;
    }

    pub fn reset(&mut self) {
        for b in self.history.iter_mut().chain(&mut self.held) {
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
}

/// Below this the bass comes through clean when Lows is up, so the fundamental stays solid.
pub const CRUSH_LOWS_HZ: f32 = 200.0;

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
    /// The bass's low band, below `CRUSH_LOWS_HZ`, for the Lows setting.
    low: [Biquad; MAX_CHANNELS],
    mix: f32,
    lows: f32,
    level: f32,
}

impl Bitcrusher {
    pub fn new(sample_rate: f32) -> Self {
        let crush = CrusherSettings::default();
        Self {
            fade: Fade::new(false, sample_rate),
            sample_rate,
            crusher: Crusher::new(sample_rate, &crush),
            crush,
            low: [Biquad::new(Coeffs::lowpass(sample_rate, CRUSH_LOWS_HZ, 0.707)); MAX_CHANNELS],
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
    }

    pub fn process(&mut self, frame: &mut Frame, n: usize) {
        let fade = self.fade.next();
        if fade == 0.0 {
            return;
        }
        let dry = *frame;
        // The crusher gets the bass above the low band, and the low band only as far as Lows
        // leaves it crushable. The low band itself is added back clean by Lows, so the
        // fundamental stays solid however far the rest is crushed.
        let mut feed = [0.0f32; MAX_CHANNELS];
        let mut low = [0.0f32; MAX_CHANNELS];
        for c in 0..n {
            low[c] = self.low[c].process(dry[c]);
            feed[c] = dry[c] - low[c] + (1.0 - self.lows) * low[c];
        }
        self.crusher.process(&self.crush, &mut feed[..n]);
        for c in 0..n {
            let crushed = feed[c] + self.lows * low[c];
            let wet = dry[c] * (1.0 - self.mix) + crushed * self.mix;
            frame[c] += (wet * self.level - frame[c]) * fade;
        }
    }

    pub fn reset(&mut self) {
        self.crusher.reset(&self.crush);
        for b in &mut self.low {
            b.reset();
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
        t.set(&TunerSettings { on: true, mute: true });
        let out = run(48_000, |i| sine(i, 41.2, 0.3) + sine(i, 82.4, 0.15), |f| t.process(f, 1));
        assert!((t.freq() - 41.2).abs() < 0.3, "{}", t.freq());
        assert!(rms(&out[24_000..]) < 1e-6);
        t.set(&TunerSettings { on: true, mute: false });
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

    #[test]
    fn fuzz_adds_upper_harmonics_and_stays_bounded() {
        let upper_share = |fuzz: f32| {
            let mut fz = Fuzz::new(SR);
            fz.set(&FuzzSettings { on: true, fuzz, tone: 1.0, blend: 0.0, level_db: 0.0 });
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
            fz.set(&FuzzSettings { on: true, fuzz: 0.0, tone: 1.0, blend, level_db: -60.0 });
            rms(&run(24_000, |i| sine(i, hz, 0.1), |f| fz.process(f, 1))[12_000..])
        };
        // With the fuzz turned right down, Blend lets the fundamental of a low E through but
        // not the highs.
        assert!(level(1.0, 41.2) > 0.08, "{}", level(1.0, 41.2));
        assert!(level(1.0, 2_000.0) < 0.01, "{}", level(1.0, 2_000.0));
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
    fn gate_closes_on_quiet_noise_and_opens_on_a_note() {
        let mut g = Gate::new(SR);
        g.set(&GateSettings { on: true, threshold_db: -40.0, release_ms: 50.0 });
        let hum = run(24_000, |i| sine(i, 60.0, 0.003), |f| g.process(f, 1));
        assert!(rms(&hum[12_000..]) < 1e-4, "{}", rms(&hum[12_000..]));
        assert!(!g.is_open());
        let note = run(24_000, |i| sine(i, 55.0, 0.3), |f| g.process(f, 1));
        assert!(g.is_open());
        assert!(rms(&note[4_800..]) > 0.2);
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
        fl.set(&FlangerSettings { on: true, rate_hz: 0.5, depth: 1.0, feedback: 0.9, mix: 1.0 });
        let out = run(48_000, |i| sine(i, 1_000.0, 0.3), |f| fl.process(f, 1));
        assert!(out.iter().all(|v| v.is_finite() && v.abs() < 5.0));
    }

    #[test]
    fn flanger_keeps_the_lows_out_of_the_flanged_copy() {
        let mut fl = Flanger::new(SR);
        fl.set(&FlangerSettings { on: true, rate_hz: 0.2, depth: 0.0, feedback: 0.0, mix: 1.0 });
        let out = run(48_000, |i| sine(i, 40.0, 0.3), |f| fl.process(f, 1));
        // At 40 Hz the 0.5 ms copy is in phase, but the low cut takes most of it away.
        assert!(rms(&out[24_000..]) < 0.3 / 2f32.sqrt() * 1.3);
    }

    #[test]
    fn tremolo_dips_by_its_depth() {
        assert_eq!(tremolo_gain(0.25, 1.0, false), 0.0);
        assert_eq!(tremolo_gain(0.75, 1.0, false), 1.0);
        assert!((tremolo_gain(0.25, 0.5, false) - 0.5).abs() < 1e-6);
        assert!(tremolo_gain(0.1, 1.0, true) < 0.05);
    }

    #[test]
    fn reverb_has_a_tail_that_dies_away() {
        for engine in [ReverbEngine::Classic, ReverbEngine::Dense] {
            let mut rv = Reverb::new(SR);
            rv.set(&ReverbSettings { on: true, decay: 0.5, tone: 0.5, low_cut: 0.3, mix: 1.0, engine, duck: 0.0 });
            let out = run(96_000, |i| if i < 4_800 { sine(i, 220.0, 0.5) } else { 0.0 }, |f| rv.process(f, 1));
            let tail = rms(&out[9_600..19_200]);
            assert!(tail > 1e-3, "{engine:?} {tail}");
            assert!(rms(&out[86_000..]) < tail * 0.1, "{engine:?}");
            assert!(out.iter().all(|v| v.is_finite()));
        }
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
        rv.set(&ReverbSettings { on: true, decay: 1.0, tone: 0.0, low_cut: 0.0, mix: 1.0, engine: ReverbEngine::Dense, duck: 0.0 });
        let out = run(6 * 44_100, |i| if i < 4_800 { sine(i, 41.2, 0.9) } else { 0.0 }, |f| rv.process(f, 2));
        assert!(out.iter().all(|v| v.is_finite() && v.abs() < 10.0));
        assert!(rms(&out[5 * 44_100..]) < 1e-2);
    }

    /// Wet energy of each network for the same burst, at a full mix.
    fn wet_energy(engine: ReverbEngine) -> f32 {
        let mut rv = Reverb::new(SR);
        rv.set(&ReverbSettings { on: true, decay: 0.5, tone: 0.5, low_cut: 0.0, mix: 1.0, engine, duck: 0.0 });
        let out = run(4 * SR as usize, |i| if i < 24_000 { sine(i, 110.0, 0.3) } else { 0.0 }, |f| rv.process(f, 1));
        out.iter().map(|v| v * v).sum()
    }

    #[test]
    fn dense_is_about_as_loud_as_classic() {
        let ratio = (wet_energy(ReverbEngine::Dense) / wet_energy(ReverbEngine::Classic)).sqrt();
        assert!((0.5..=2.0).contains(&ratio), "{ratio}");
    }

    #[test]
    fn ducking_pulls_the_wet_down_while_the_bass_plays() {
        let mut rv = Reverb::new(SR);
        rv.set(&ReverbSettings { on: true, decay: 0.5, tone: 0.5, low_cut: 0.0, mix: 1.0, engine: ReverbEngine::Dense, duck: 1.0 });
        for _ in 0..4_800 {
            rv.duck_gain(0.5);
        }
        assert!(rv.duck_gain(0.5) < 0.05);
        for _ in 0..SR as usize {
            rv.duck_gain(0.0);
        }
        assert!(rv.duck_gain(0.0) > 0.95);
    }

    #[test]
    fn wah_peaks_where_its_position_says() {
        let level_at = |position: f32, hz: f32| {
            let mut w = Wah::new(SR);
            w.set(&WahSettings { on: true, position, q: 0.5, mix: 1.0 });
            rms(&run(24_000, |i| sine(i, hz, 0.1), |f| w.process(f, 1))[12_000..])
        };
        // Heel down favours the low-mids, toe down the highs.
        assert!(level_at(0.0, WAH_LOW_HZ) > level_at(1.0, WAH_LOW_HZ) * 2.0);
        assert!(level_at(1.0, WAH_HIGH_HZ) > level_at(0.0, WAH_HIGH_HZ) * 2.0);
    }

    #[test]
    fn freeze_holds_the_note_after_it_stops() {
        let mut fr = Freeze::new(SR);
        fr.set(&FreezeSettings { on: false, level: 1.0, dry: 1.0, swell_ms: 10.0 });
        run(24_000, |i| sine(i, 110.0, 0.3), |f| fr.process(f, 1));
        fr.set(&FreezeSettings { on: true, level: 1.0, dry: 1.0, swell_ms: 10.0 });
        // The note stops, and the held sound carries on.
        let out = run(48_000, |_| 0.0, |f| fr.process(f, 1));
        assert!(rms(&out[24_000..]) > 0.1, "{}", rms(&out[24_000..]));
        // And it loops without clicks.
        let worst = out[2_000..].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
        assert!(worst < 0.1, "{worst}");
    }

    fn crush_settings(bits: f32, rate_hz: f32, lows: f32, mix: f32) -> BitcrusherSettings {
        BitcrusherSettings { on: true, bits, rate_hz, mix, lows, level_db: 0.0 }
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
            let mut crossover = Biquad::new(Coeffs::lowpass(SR, CRUSH_LOWS_HZ, 0.707));
            let lowpass = || [Biquad::new(Coeffs::lowpass(SR, 100.0, 0.707)); 2];
            let (mut wet_lp, mut dry_lp) = (lowpass(), lowpass());
            let mut sum = 0.0;
            for (i, &y) in out.iter().enumerate().skip(24_000) {
                let mut wet_now = wet_lp[0].process(y);
                wet_now = wet_lp[1].process(wet_now);
                let mut dry_now = dry_lp[0].process(crossover.process(sine(i, e, 0.5)));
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
            bc.set(&crush_settings(bits, rate, lows, mix));
            bc.level = db_to_gain(level);
            let out = run(20_000, |i| (if i % 97 < 48 { 1.0 } else { -1.0 }) * (i as f32 * 0.01).sin(), |f| bc.process(f, 1));
            assert!(out.iter().all(|v| v.is_finite()), "{bits} {rate} {lows} {mix} {level}");
        }
    }
}
