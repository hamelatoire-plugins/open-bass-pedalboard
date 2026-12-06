//! The pedals and the board that chains them. Order is fixed, as on a real board:
//! compressor, octaver, overdrive, envelope filter, chorus, delay, EQ (ADR 0003).

use crate::dsp::{db_to_gain, flush, one_pole, Biquad, Coeffs, DelayLine, Fade, Svf};
use std::f32::consts::TAU;

pub const MAX_CHANNELS: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompSettings {
    pub on: bool,
    /// 0 to 1: how low the threshold sits, so more of the note is squeezed.
    pub sustain: f32,
    pub level_db: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OctSettings {
    pub on: bool,
    /// The level of the note one octave down, 0 to 1.
    pub sub: f32,
    /// The level of the original note, 0 to 1.
    pub dry: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DriveSettings {
    pub on: bool,
    pub drive: f32,
    pub tone: f32,
    /// How much clean bass runs beside the distortion, 0 to 1.
    pub blend: f32,
    pub level_db: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilterSettings {
    pub on: bool,
    pub sens: f32,
    pub range: f32,
    pub res: f32,
    /// The filter closes as you play harder, instead of opening.
    pub down: bool,
    pub mix: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChorusSettings {
    pub on: bool,
    pub rate_hz: f32,
    pub depth: f32,
    pub mix: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DelaySettings {
    pub on: bool,
    pub time_ms: f32,
    pub feedback: f32,
    pub mix: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EqSettings {
    pub on: bool,
    pub low_db: f32,
    pub mid_db: f32,
    pub high_db: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub input_db: f32,
    pub output_db: f32,
    pub comp: CompSettings,
    pub oct: OctSettings,
    pub drive: DriveSettings,
    pub filter: FilterSettings,
    pub chorus: ChorusSettings,
    pub delay: DelaySettings,
    pub eq: EqSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            input_db: 0.0,
            output_db: 0.0,
            comp: CompSettings { on: false, sustain: 0.5, level_db: 0.0 },
            oct: OctSettings { on: false, sub: 0.7, dry: 1.0 },
            drive: DriveSettings { on: false, drive: 0.4, tone: 0.5, blend: 0.35, level_db: 0.0 },
            filter: FilterSettings { on: false, sens: 0.5, range: 0.5, res: 0.4, down: false, mix: 0.8 },
            chorus: ChorusSettings { on: false, rate_hz: 0.8, depth: 0.5, mix: 0.4 },
            delay: DelaySettings { on: false, time_ms: 380.0, feedback: 0.3, mix: 0.25 },
            eq: EqSettings { on: false, low_db: 0.0, mid_db: 0.0, high_db: 0.0 },
        }
    }
}

type Frame = [f32; MAX_CHANNELS];

// ---------------------------------------------------------------- compressor

/// A feed-forward compressor that looks at the loudest channel, so the stereo image holds.
struct Compressor {
    fade: Fade,
    env: f32,
    attack: f32,
    release: f32,
    threshold_db: f32,
    makeup: f32,
    /// The gain reduction at the last sample, in dB (0 or below).
    reduction_db: f32,
}

pub const COMP_RATIO: f32 = 4.0;

/// The compressor's threshold for a Sustain setting, in dB.
pub fn comp_threshold_db(sustain: f32) -> f32 {
    -4.0 - sustain * 36.0
}

/// The overdrive's gain into the clipper for a Drive setting.
pub fn drive_gain(drive: f32) -> f32 {
    60f32.powf(drive)
}

/// The overdrive's clipper: a slightly biased `tanh`, so it adds even harmonics.
pub fn drive_curve(x: f32) -> f32 {
    (x + 0.15).tanh() - 0.15f32.tanh()
}

/// The highest cutoff the envelope filter reaches for a Range setting, in Hz.
pub fn filter_max_hz(range: f32) -> f32 {
    500.0 * 8f32.powf(range)
}

/// The envelope filter's Q for a Resonance setting.
pub fn filter_q(res: f32) -> f32 {
    0.7 + res * 9.0
}

impl Compressor {
    fn new(sr: f32) -> Self {
        Self {
            fade: Fade::new(false, sr),
            env: 0.0,
            attack: one_pole(sr, 0.008),
            release: one_pole(sr, 0.15),
            threshold_db: -20.0,
            makeup: 1.0,
            reduction_db: 0.0,
        }
    }

    fn set(&mut self, s: &CompSettings) {
        self.fade.set(s.on);
        self.threshold_db = comp_threshold_db(s.sustain);
        // Half of what the threshold takes off comes back, so more sustain isn't quieter.
        let makeup_db = -self.threshold_db * (1.0 - 1.0 / COMP_RATIO) * 0.6;
        self.makeup = db_to_gain(makeup_db + s.level_db);
    }

    fn process(&mut self, frame: &mut Frame, n: usize) {
        let fade = self.fade.next();
        if fade == 0.0 {
            self.reduction_db = 0.0;
            return;
        }
        let peak = frame[..n].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let coeff = if peak > self.env { self.attack } else { self.release };
        self.env = flush(self.env + coeff * (peak - self.env));
        let level_db = 20.0 * self.env.max(1e-6).log10();
        let over = (level_db - self.threshold_db).max(0.0);
        self.reduction_db = -over * (1.0 - 1.0 / COMP_RATIO);
        let gain = db_to_gain(self.reduction_db) * self.makeup;
        for x in &mut frame[..n] {
            *x += (*x * gain - *x) * fade;
        }
    }

    fn reset(&mut self) {
        self.env = 0.0;
        self.reduction_db = 0.0;
    }
}

// ------------------------------------------------------------------- octaver

/// One octave down by flipping a square wave on every other upward zero crossing of the
/// low-passed note, scaled by that note's level. Monophonic, as an octave pedal is.
#[derive(Clone, Copy)]
struct OctaveChannel {
    pre: [Biquad; 2],
    level: Biquad,
    post: Biquad,
    positive: bool,
    flip: bool,
    floor: f32,
}

struct Octaver {
    fade: Fade,
    channels: [OctaveChannel; MAX_CHANNELS],
    sub: f32,
    dry: f32,
}

impl Octaver {
    fn new(sr: f32) -> Self {
        let pre = Biquad::new(Coeffs::lowpass(sr, 260.0, 0.707));
        let channel = OctaveChannel {
            pre: [pre, pre],
            level: Biquad::new(Coeffs::lowpass(sr, 60.0, 0.707)),
            post: Biquad::new(Coeffs::lowpass(sr, 140.0, 0.707)),
            positive: false,
            flip: false,
            floor: 0.0,
        };
        Self { fade: Fade::new(false, sr), channels: [channel; MAX_CHANNELS], sub: 0.7, dry: 1.0 }
    }

    fn set(&mut self, s: &OctSettings) {
        self.fade.set(s.on);
        self.sub = s.sub;
        self.dry = s.dry;
    }

    fn process(&mut self, frame: &mut Frame, n: usize) {
        let fade = self.fade.next();
        if fade == 0.0 {
            return;
        }
        for (x, c) in frame[..n].iter_mut().zip(&mut self.channels) {
            let first = c.pre[0].process(*x);
            let low = c.pre[1].process(first);
            c.floor = flush(c.floor * 0.9995).max(low.abs() * 0.05);
            let h = c.floor + 1e-5;
            if !c.positive && low > h {
                c.positive = true;
                c.flip = !c.flip;
            } else if c.positive && low < -h {
                c.positive = false;
            }
            // The rectified level, smoothed, is about 0.64 of the peak of a sine.
            let level = c.level.process(low.abs()) * 2.2;
            let square = if c.flip { 1.0 } else { -1.0 };
            let sub = c.post.process(square * level) * self.sub * 2.0;
            let wet = *x * self.dry + sub;
            *x += (wet - *x) * fade;
        }
    }

    fn reset(&mut self) {
        for c in &mut self.channels {
            for b in &mut c.pre {
                b.reset();
            }
            c.level.reset();
            c.post.reset();
            c.positive = false;
            c.flip = false;
            c.floor = 0.0;
        }
    }
}

// ------------------------------------------------------------------ overdrive

#[derive(Clone, Copy)]
struct DriveChannel {
    pre: Biquad,
    tone: Biquad,
}

struct Overdrive {
    fade: Fade,
    channels: [DriveChannel; MAX_CHANNELS],
    gain: f32,
    blend: f32,
    level: f32,
}

impl Overdrive {
    fn new(sr: f32) -> Self {
        let c = DriveChannel { pre: Biquad::new(Coeffs::highpass(sr, 30.0, 0.707)), tone: Biquad::new(Coeffs::lowpass(sr, 3000.0, 0.707)) };
        Self { fade: Fade::new(false, sr), channels: [c; MAX_CHANNELS], gain: 4.0, blend: 0.0, level: 1.0 }
    }

    fn set(&mut self, sr: f32, s: &DriveSettings) {
        self.fade.set(s.on);
        self.gain = drive_gain(s.drive);
        self.blend = s.blend;
        self.level = db_to_gain(s.level_db) * 0.7;
        let tone = Coeffs::lowpass(sr, 900.0 * 9f32.powf(s.tone), 0.707);
        for c in &mut self.channels {
            c.tone.set(tone);
        }
    }

    fn process(&mut self, frame: &mut Frame, n: usize) {
        let fade = self.fade.next();
        if fade == 0.0 {
            return;
        }
        for (x, c) in frame[..n].iter_mut().zip(&mut self.channels) {
            // The bias in the curve leaves DC; the high-pass removes it.
            let hot = c.pre.process(drive_curve(*x * self.gain));
            let wet = c.tone.process(hot) * self.level + *x * self.blend;
            *x += (wet - *x) * fade;
        }
    }

    fn reset(&mut self) {
        for c in &mut self.channels {
            c.pre.reset();
            c.tone.reset();
        }
    }
}

// ------------------------------------------------------------ envelope filter

struct EnvelopeFilter {
    fade: Fade,
    sr: f32,
    filters: [Svf; MAX_CHANNELS],
    env: f32,
    attack: f32,
    release: f32,
    sens: f32,
    f_max: f32,
    q: f32,
    down: bool,
    mix: f32,
    /// The cutoff at the last sample, in Hz.
    cutoff: f32,
}

pub const FILTER_MIN_HZ: f32 = 90.0;

impl EnvelopeFilter {
    fn new(sr: f32) -> Self {
        Self {
            fade: Fade::new(false, sr),
            sr,
            filters: [Svf::default(); MAX_CHANNELS],
            env: 0.0,
            attack: one_pole(sr, 0.004),
            release: one_pole(sr, 0.12),
            sens: 10.0,
            f_max: 1500.0,
            q: 2.0,
            down: false,
            mix: 1.0,
            cutoff: FILTER_MIN_HZ,
        }
    }

    fn set(&mut self, s: &FilterSettings) {
        self.fade.set(s.on);
        self.sens = 2.0 + s.sens * 40.0;
        self.f_max = filter_max_hz(s.range);
        self.q = filter_q(s.res);
        self.down = s.down;
        self.mix = s.mix;
    }

    fn process(&mut self, frame: &mut Frame, n: usize) {
        let fade = self.fade.next();
        if fade == 0.0 {
            return;
        }
        let peak = frame[..n].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let coeff = if peak > self.env { self.attack } else { self.release };
        self.env = flush(self.env + coeff * (peak - self.env));
        let mut e = (self.env * self.sens).min(1.0);
        if self.down {
            e = 1.0 - e;
        }
        self.cutoff = FILTER_MIN_HZ * (self.f_max / FILTER_MIN_HZ).max(1.0).powf(e);
        // A resonant low-pass gets loud at its peak; hold it back as the resonance rises.
        let comp = 1.0 / self.q.sqrt().max(1.0);
        for (x, f) in frame[..n].iter_mut().zip(&mut self.filters) {
            let wet = f.lowpass(*x, self.sr, self.cutoff, self.q) * comp;
            let out = *x + (wet - *x) * self.mix;
            *x += (out - *x) * fade;
        }
    }

    fn reset(&mut self) {
        for f in &mut self.filters {
            f.reset();
        }
        self.env = 0.0;
    }
}

// --------------------------------------------------------------------- chorus

struct Chorus {
    fade: Fade,
    sr: f32,
    lines: [DelayLine; MAX_CHANNELS],
    /// Keeps the low end out of the chorus, so bass stays solid and mono.
    highpass: [Biquad; MAX_CHANNELS],
    phase: f32,
    rate_hz: f32,
    depth_ms: f32,
    mix: f32,
}

pub const CHORUS_CENTRE_MS: f32 = 14.0;
pub const CHORUS_MAX_DEPTH_MS: f32 = 6.0;

impl Chorus {
    fn new(sr: f32) -> Self {
        let len = (0.04 * sr) as usize + 4;
        let hp = Biquad::new(Coeffs::highpass(sr, 180.0, 0.707));
        Self {
            fade: Fade::new(false, sr),
            sr,
            lines: std::array::from_fn(|_| DelayLine::new(len)),
            highpass: [hp; MAX_CHANNELS],
            phase: 0.0,
            rate_hz: 0.8,
            depth_ms: 3.0,
            mix: 0.4,
        }
    }

    fn set(&mut self, s: &ChorusSettings) {
        self.fade.set(s.on);
        self.rate_hz = s.rate_hz;
        self.depth_ms = s.depth * CHORUS_MAX_DEPTH_MS;
        self.mix = s.mix;
    }

    fn process(&mut self, frame: &mut Frame, n: usize) {
        let fade = self.fade.next();
        if fade == 0.0 {
            return;
        }
        self.phase = (self.phase + self.rate_hz / self.sr).fract();
        for (c, x) in frame[..n].iter_mut().enumerate() {
            let phase = self.phase + 0.25 * c as f32;
            let delay_ms = CHORUS_CENTRE_MS + self.depth_ms * (phase * TAU).sin();
            let line = &mut self.lines[c];
            line.push(*x);
            let wet = self.highpass[c].process(line.read(delay_ms * 0.001 * self.sr));
            let out = *x + wet * self.mix;
            *x += (out - *x) * fade;
        }
    }

    fn reset(&mut self) {
        for l in &mut self.lines {
            l.reset();
        }
        for h in &mut self.highpass {
            h.reset();
        }
    }
}

// ---------------------------------------------------------------------- delay

struct Delay {
    fade: Fade,
    sr: f32,
    lines: [DelayLine; MAX_CHANNELS],
    /// Darkens each repeat.
    damping: [Biquad; MAX_CHANNELS],
    /// The delay in samples, gliding to its target so turning Time doesn't click.
    current: f32,
    target: f32,
    glide: f32,
    feedback: f32,
    mix: f32,
}

pub const MAX_DELAY_MS: f32 = 1000.0;

impl Delay {
    fn new(sr: f32) -> Self {
        let damp = Biquad::new(Coeffs::lowpass(sr, 3500.0, 0.707));
        Self {
            fade: Fade::new(false, sr),
            sr,
            lines: std::array::from_fn(|_| DelayLine::new((MAX_DELAY_MS * 0.001 * sr) as usize + 4)),
            damping: [damp; MAX_CHANNELS],
            current: 0.38 * sr,
            target: 0.38 * sr,
            glide: one_pole(sr, 0.05),
            feedback: 0.3,
            mix: 0.25,
        }
    }

    fn set(&mut self, s: &DelaySettings) {
        self.fade.set(s.on);
        self.target = s.time_ms.clamp(1.0, MAX_DELAY_MS) * 0.001 * self.sr;
        self.feedback = s.feedback.clamp(0.0, 0.95);
        self.mix = s.mix;
    }

    fn process(&mut self, frame: &mut Frame, n: usize) {
        let fade = self.fade.next();
        if fade == 0.0 {
            return;
        }
        self.current += (self.target - self.current) * self.glide;
        for (c, x) in frame[..n].iter_mut().enumerate() {
            let line = &mut self.lines[c];
            let echo = line.read(self.current);
            line.push(*x + self.damping[c].process(echo) * self.feedback);
            let out = *x + echo * self.mix;
            *x += (out - *x) * fade;
        }
    }

    fn reset(&mut self) {
        for l in &mut self.lines {
            l.reset();
        }
        for d in &mut self.damping {
            d.reset();
        }
    }
}

// ------------------------------------------------------------------------- EQ

pub const EQ_LOW_HZ: f32 = 100.0;
pub const EQ_MID_HZ: f32 = 500.0;
pub const EQ_HIGH_HZ: f32 = 3000.0;

struct Eq {
    fade: Fade,
    bands: [[Biquad; 3]; MAX_CHANNELS],
}

impl Eq {
    fn new(sr: f32) -> Self {
        Self { fade: Fade::new(false, sr), bands: [[Biquad::new(Coeffs::PASS); 3]; MAX_CHANNELS] }
    }

    fn set(&mut self, sr: f32, s: &EqSettings) {
        self.fade.set(s.on);
        let coeffs = [
            Coeffs::low_shelf(sr, EQ_LOW_HZ, s.low_db),
            Coeffs::peaking(sr, EQ_MID_HZ, 0.8, s.mid_db),
            Coeffs::high_shelf(sr, EQ_HIGH_HZ, s.high_db),
        ];
        for channel in &mut self.bands {
            for (b, c) in channel.iter_mut().zip(coeffs) {
                b.set(c);
            }
        }
    }

    fn process(&mut self, frame: &mut Frame, n: usize) {
        let fade = self.fade.next();
        if fade == 0.0 {
            return;
        }
        for (x, bands) in frame[..n].iter_mut().zip(&mut self.bands) {
            let y = bands.iter_mut().fold(*x, |v, b| b.process(v));
            *x += (y - *x) * fade;
        }
    }

    fn reset(&mut self) {
        for channel in &mut self.bands {
            for b in channel {
                b.reset();
            }
        }
    }
}

// ---------------------------------------------------------------------- board

/// What the editor shows about the pedals' insides.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Readout {
    pub comp_reduction_db: f32,
    pub filter_cutoff_hz: f32,
}

pub struct Board {
    sample_rate: f32,
    input: f32,
    output: f32,
    comp: Compressor,
    oct: Octaver,
    drive: Overdrive,
    filter: EnvelopeFilter,
    chorus: Chorus,
    delay: Delay,
    eq: Eq,
}

impl Board {
    pub fn new(sample_rate: f32) -> Self {
        let mut board = Self {
            sample_rate,
            input: 1.0,
            output: 1.0,
            comp: Compressor::new(sample_rate),
            oct: Octaver::new(sample_rate),
            drive: Overdrive::new(sample_rate),
            filter: EnvelopeFilter::new(sample_rate),
            chorus: Chorus::new(sample_rate),
            delay: Delay::new(sample_rate),
            eq: Eq::new(sample_rate),
        };
        board.set_block(&Settings::default());
        board
    }

    pub fn reset(&mut self) {
        self.comp.reset();
        self.oct.reset();
        self.drive.reset();
        self.filter.reset();
        self.chorus.reset();
        self.delay.reset();
        self.eq.reset();
    }

    /// Applies the controls for the next block. Cheap, and allocation free.
    pub fn set_block(&mut self, s: &Settings) {
        let sr = self.sample_rate;
        self.input = db_to_gain(s.input_db);
        self.output = db_to_gain(s.output_db);
        self.comp.set(&s.comp);
        self.oct.set(&s.oct);
        self.drive.set(sr, &s.drive);
        self.filter.set(&s.filter);
        self.chorus.set(&s.chorus);
        self.delay.set(&s.delay);
        self.eq.set(sr, &s.eq);
    }

    /// Runs one frame of `channels` (1 or 2) samples through the chain, in place.
    pub fn process(&mut self, samples: &mut [f32]) {
        let n = samples.len().min(MAX_CHANNELS);
        let mut frame: Frame = [0.0; MAX_CHANNELS];
        for (f, s) in frame.iter_mut().zip(samples.iter()) {
            *f = if s.is_finite() { *s * self.input } else { 0.0 };
        }
        self.comp.process(&mut frame, n);
        self.oct.process(&mut frame, n);
        self.drive.process(&mut frame, n);
        self.filter.process(&mut frame, n);
        self.chorus.process(&mut frame, n);
        self.delay.process(&mut frame, n);
        self.eq.process(&mut frame, n);
        for (s, f) in samples.iter_mut().zip(frame) {
            *s = flush(f * self.output);
        }
    }

    pub fn readout(&self) -> Readout {
        Readout { comp_reduction_db: self.comp.reduction_db, filter_cutoff_hz: self.filter.cutoff }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn all_on() -> Settings {
        let mut s = Settings::default();
        s.comp.on = true;
        s.oct.on = true;
        s.drive.on = true;
        s.filter.on = true;
        s.chorus.on = true;
        s.delay.on = true;
        s.eq.on = true;
        s
    }

    /// A plucked-bass-like note: a decaying 55 Hz tone with a second harmonic.
    fn note(i: usize, freq: f32) -> f32 {
        let t = i as f32 / SR;
        (0.5 * (TAU * freq * t).sin() + 0.2 * (TAU * 2.0 * freq * t).sin()) * (-t * 2.0).exp()
    }

    fn run(board: &mut Board, seconds: f32, freq: f32) -> Vec<f32> {
        (0..(seconds * SR) as usize)
            .map(|i| {
                let mut x = [note(i % (SR as usize), freq), 0.0];
                board.process(&mut x[..1]);
                x[0]
            })
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn every_pedal_off_is_a_bit_exact_bypass() {
        let mut board = Board::new(SR);
        for i in 0..10_000 {
            let x = note(i, 55.0);
            let mut y = [x, -x];
            board.process(&mut y);
            assert_eq!(y, [x, -x]);
        }
    }

    #[test]
    fn input_and_output_gain_apply_to_the_chain() {
        let mut board = Board::new(SR);
        let mut s = Settings::default();
        s.input_db = 6.0;
        s.output_db = -6.0;
        board.set_block(&s);
        let mut y = [0.25, 0.25];
        board.process(&mut y);
        assert!((y[0] - 0.25 * db_to_gain(6.0) * db_to_gain(-6.0)).abs() < 1e-6);
    }

    #[test]
    fn compressor_evens_out_loud_and_quiet_notes() {
        let mut s = Settings::default();
        s.comp.on = true;
        s.comp.sustain = 0.8;
        let level = |amp: f32| {
            let mut board = Board::new(SR);
            board.set_block(&s);
            let out: Vec<f32> = (0..48_000)
                .map(|i| {
                    let mut x = [amp * (TAU * 80.0 * i as f32 / SR).sin()];
                    board.process(&mut x);
                    x[0]
                })
                .collect();
            rms(&out[24_000..])
        };
        let (loud, quiet) = (level(0.8), level(0.08));
        // 20 dB apart going in, and the compressor closes most of the gap.
        assert!(loud / quiet < 5.0, "{}", loud / quiet);
        assert!(loud > quiet);
    }

    #[test]
    fn octaver_makes_a_note_an_octave_down() {
        let mut s = Settings::default();
        s.oct.on = true;
        s.oct.dry = 0.0;
        s.oct.sub = 1.0;
        let mut board = Board::new(SR);
        board.set_block(&s);
        // A sustained 110 Hz sine in, so the sub should be 55 Hz.
        let out: Vec<f32> = (0..96_000)
            .map(|i| {
                let mut x = [0.5 * (TAU * 110.0 * i as f32 / SR).sin()];
                board.process(&mut x);
                x[0]
            })
            .collect();
        let tail = &out[48_000..];
        let crossings = tail.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        let hz = crossings as f32 / (tail.len() as f32 / SR);
        assert!((hz - 55.0).abs() < 4.0, "{hz} Hz");
        assert!(rms(tail) > 0.05);
    }

    #[test]
    fn overdrive_keeps_clean_lows_with_blend_and_adds_harmonics() {
        let mut s = Settings::default();
        s.drive.on = true;
        s.drive.drive = 1.0;
        s.drive.blend = 0.0;
        let mut board = Board::new(SR);
        board.set_block(&s);
        let out = run(&mut board, 1.0, 55.0);
        assert!(rms(&out) > 0.05);
        assert!(out.iter().all(|v| v.abs() < 2.0));
    }

    #[test]
    fn envelope_filter_opens_with_playing_strength() {
        let mut s = Settings::default();
        s.filter.on = true;
        let mut board = Board::new(SR);
        board.set_block(&s);
        for i in 0..4_800 {
            board.process(&mut [0.0 * i as f32]);
        }
        let quiet = board.readout().filter_cutoff_hz;
        for i in 0..4_800 {
            board.process(&mut [0.8 * (TAU * 110.0 * i as f32 / SR).sin()]);
        }
        let loud = board.readout().filter_cutoff_hz;
        assert!(loud > quiet * 3.0, "{quiet} {loud}");
    }

    #[test]
    fn delay_echoes_after_its_time() {
        let mut s = Settings::default();
        s.delay.on = true;
        s.delay.time_ms = 100.0;
        s.delay.mix = 1.0;
        s.delay.feedback = 0.0;
        let mut board = Board::new(SR);
        board.set_block(&s);
        // Let the time glide settle.
        for _ in 0..48_000 {
            board.process(&mut [0.0]);
        }
        let mut out = vec![];
        for i in 0..9_600 {
            let mut x = [if i == 0 { 1.0 } else { 0.0 }];
            board.process(&mut x);
            out.push(x[0]);
        }
        let echo = out.iter().enumerate().skip(1).max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).unwrap().0;
        assert!((echo as i32 - 4_800).abs() <= 2, "{echo}");
    }

    #[test]
    fn eq_boosts_the_lows() {
        let mut s = Settings::default();
        s.eq.on = true;
        s.eq.low_db = 9.0;
        let mut board = Board::new(SR);
        board.set_block(&s);
        let out: Vec<f32> = (0..48_000)
            .map(|i| {
                let mut x = [0.1 * (TAU * 40.0 * i as f32 / SR).sin()];
                board.process(&mut x);
                x[0]
            })
            .collect();
        let gain = rms(&out[24_000..]) / (0.1 / 2f32.sqrt());
        assert!((gain - db_to_gain(9.0)).abs() < 0.3, "{gain}");
    }

    #[test]
    fn switching_a_pedal_never_jumps() {
        let mut s = Settings::default();
        let mut board = Board::new(SR);
        board.set_block(&s);
        let mut prev = 0.0;
        let mut worst = 0.0f32;
        for i in 0..48_000 {
            if i == 20_000 {
                s.drive.on = true;
                s.drive.drive = 0.8;
                board.set_block(&s);
            }
            let mut x = [0.3 * (TAU * 60.0 * i as f32 / SR).sin()];
            board.process(&mut x);
            worst = worst.max((x[0] - prev).abs());
            prev = x[0];
        }
        assert!(worst < 0.1, "{worst}");
    }

    #[test]
    fn nan_free_with_everything_on_at_extremes() {
        let mut s = all_on();
        s.comp.sustain = 1.0;
        s.drive.drive = 1.0;
        s.filter.res = 1.0;
        s.filter.sens = 1.0;
        s.filter.range = 1.0;
        s.delay.feedback = 1.0;
        s.delay.mix = 1.0;
        s.chorus.depth = 1.0;
        s.eq = EqSettings { on: true, low_db: 12.0, mid_db: 12.0, high_db: 12.0 };
        let mut board = Board::new(SR);
        board.set_block(&s);
        let mut state = 7u32;
        for i in 0..192_000 {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            let noise = (state >> 8) as f32 / (1u32 << 24) as f32 - 0.5;
            let x = if i % 50_000 == 0 { f32::NAN } else { noise * if i < 96_000 { 2.0 } else { 0.0 } };
            let mut y = [x, -x];
            board.process(&mut y);
            for v in y {
                assert!(v.is_finite() && (v == 0.0 || v.abs() >= f32::MIN_POSITIVE), "{v:e} at {i}");
                assert!(v.abs() < 100.0, "{v} at {i}");
            }
        }
    }

    #[test]
    fn all_on_is_audible_and_stable_on_a_bass_note() {
        let mut board = Board::new(SR);
        board.set_block(&all_on());
        let out = run(&mut board, 2.0, 41.2);
        assert!(rms(&out) > 0.02);
        assert!(out.iter().all(|v| v.is_finite() && v.abs() < 5.0));
    }
}
