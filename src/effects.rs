//! The effects added beside the first seven pedals (ADR 0018): tuner, synth, fuzz, noise gate,
//! phaser, flanger, tremolo, reverb, wah and freeze, and the bitcrusher (ADR 0025). Each follows the same shape as the pedals
//! in `pedals.rs`: a `set` once a block, a `process` on one frame, and a footswitch fade. All
//! memory is allocated in `new`.

use crate::analogue::{ln_cosh, Adaa};
use crate::analyzer::Analyzer;
use crate::crusher::{period_for_hz, Crusher, Settings as CrusherSettings};
use crate::dsp::{db_to_gain, flush, one_pole, Biquad, Coeffs, DelayLine, Fade, Svf};
use crate::pedals::{Frame, MAX_CHANNELS};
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
}

pub fn reverb_low_cut_hz(low_cut: f32) -> f32 {
    20.0 * 25f32.powf(low_cut.clamp(0.0, 1.0))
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

pub struct Reverb {
    pub(crate) fade: Fade,
    sr: f32,
    combs: [Vec<Comb>; MAX_CHANNELS],
    allpasses: [Vec<Allpass>; MAX_CHANNELS],
    low_cut: Biquad,
    feedback: f32,
    damp: f32,
    mix: f32,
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
            feedback: 0.84,
            damp: 0.3,
            mix: 0.3,
        }
    }

    pub fn set(&mut self, s: &ReverbSettings) {
        self.fade.set(s.on);
        self.feedback = 0.7 + s.decay.clamp(0.0, 1.0) * 0.28;
        self.damp = 0.05 + (1.0 - s.tone.clamp(0.0, 1.0)) * 0.6;
        self.mix = s.mix;
        self.low_cut.set(Coeffs::highpass(self.sr, reverb_low_cut_hz(s.low_cut), 0.707));
    }

    pub fn process(&mut self, frame: &mut Frame, n: usize) {
        let fade = self.fade.next();
        if fade == 0.0 {
            return;
        }
        let input = self.low_cut.process(mono(frame, n)) * 0.03;
        for c in 0..n {
            let mut wet: f32 = self.combs[c].iter_mut().map(|comb| comb.process(input, self.feedback, self.damp)).sum();
            for ap in &mut self.allpasses[c] {
                wet = ap.process(wet);
            }
            let x = &mut frame[c];
            let out = *x + wet * self.mix * 3.0;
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

    /// The gate's default settings with a threshold, for the tests below.
    fn gate_at(threshold_db: f32) -> GateSettings {
        GateSettings { on: true, threshold_db, release_ms: 50.0, range_db: GATE_SILENCE_DB, hold_ms: 0.0, mains: GateMains::Off }
    }

    /// A plucked low E (41.2 Hz) from 0.5 s, decaying with a 0.9 s time constant from about
    /// -6 dBFS peak, with a few harmonics, as the gate's research scene (ADR 0039).
    fn pluck(i: usize) -> f32 {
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
    fn hum(i: usize, hz: f32, db: f32) -> f32 {
        let t = i as f32 / SR;
        db_to_gain(db) * ((TAU * hz * t).sin() + 0.4 * (TAU * 2.0 * hz * t).sin())
    }

    /// Counts the closes of the gate over a run, from one frame to the next.
    fn closes(open: &[bool]) -> usize {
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
            let mut f: Frame = [pluck(i), 0.0];
            g.process(&mut f, 1);
            open.push(g.is_open());
        }
        assert!(closes(&open[(0.5 * SR) as usize..]) <= 1, "{}", closes(&open));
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
                let mut f: Frame = [hum(i, if mains == GateMains::Sixty { 60.0 } else { 50.0 }, -42.0), 0.0];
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
        let mut rv = Reverb::new(SR);
        rv.set(&ReverbSettings { on: true, decay: 0.5, tone: 0.5, low_cut: 0.3, mix: 1.0 });
        let out = run(96_000, |i| if i < 4_800 { sine(i, 220.0, 0.5) } else { 0.0 }, |f| rv.process(f, 1));
        let tail = rms(&out[9_600..19_200]);
        assert!(tail > 1e-3, "{tail}");
        assert!(rms(&out[86_000..]) < tail * 0.1);
        assert!(out.iter().all(|v| v.is_finite()));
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
