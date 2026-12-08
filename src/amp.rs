//! The NAM and Cab pedals (ADR 0021): a Neural Amp Modeler capture and a cabinet impulse
//! response, each played from an engine the loader builds off the audio thread and hands over
//! through the `Engines` mailboxes. A new engine crossfades with the old one, and the old one
//! goes back to the loader to be freed, so the audio thread never allocates or frees.

use crate::cabinet;
use crate::dsp::{db_to_gain, flush, Biquad, Coeffs, DelayLine, Fade};
use crate::engine::{CabEngine, Mailbox, ModelEngine};
use crate::loading::Engines;
use crate::pedals::{Frame, MAX_CHANNELS};

/// How many samples the board hands a pedal at once. The NAM network runs on blocks this big.
pub const CHUNK: usize = crate::nam::layers::BLOCK;
/// How long a new model or IR crossfades with the old one.
const CROSSFADE_SECONDS: f32 = 0.03;
/// The most latency the rate bridge can add, with room to spare.
pub const MAX_LATENCY: usize = 4_096;

/// An engine playing, and the one it replaced while they crossfade. Adapted from Open NAM
/// Player's `lib.rs`.
struct Slot<T> {
    current: Option<Box<T>>,
    fading: Option<Box<T>>,
    /// An engine done with, waiting for the mailbox's retired slot to be free.
    retiring: Option<Box<T>>,
    fade_pos: usize,
}

impl<T> Default for Slot<T> {
    fn default() -> Self {
        Self { current: None, fading: None, retiring: None, fade_pos: 0 }
    }
}

impl<T> Slot<T> {
    fn retire(&mut self, mailbox: &Mailbox<T>, engine: Box<T>) {
        if let Err(engine) = mailbox.retire(engine) {
            self.retiring = Some(engine);
        }
    }

    /// Picks up a new engine, unless one is still fading out or waiting to be retired.
    fn swap(&mut self, mailbox: &Mailbox<T>) -> bool {
        if let Some(engine) = self.retiring.take() {
            self.retire(mailbox, engine);
        }
        if self.fading.is_some() || self.retiring.is_some() {
            return false;
        }
        let Some(new) = mailbox.take() else { return false };
        if let Some(old) = self.current.replace(new) {
            self.fading = Some(old);
            self.fade_pos = 0;
        }
        true
    }

    /// Moves the crossfade on one sample and gives the new engine's share.
    fn fade(&mut self, mailbox: &Mailbox<T>, len: usize) -> f32 {
        if self.fading.is_none() {
            return 1.0;
        }
        self.fade_pos += 1;
        if self.fade_pos >= len {
            if let Some(old) = self.fading.take() {
                self.retire(mailbox, old);
            }
            return 1.0;
        }
        self.fade_pos as f32 / len as f32
    }
}

// ------------------------------------------------------------------------- NAM

/// The crossover's range: below it the bass skips the capture (ADR 0047).
pub const NAM_MIN_HZ: f32 = 80.0;
pub const NAM_MAX_HZ: f32 = 200.0;
/// Where the crossover starts unless the player moves it (ADR 0047).
pub const NAM_DEFAULT_HZ: f32 = 150.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NamSettings {
    pub on: bool,
    pub input_db: f32,
    pub output_db: f32,
    /// The clean-low crossover (ADR 0047): the lows below it skip the capture, as a DI under the
    /// amp, and the capture plays the rest. It replaces the full-band Clean blend.
    pub crossover_hz: f32,
    /// Bring every capture to the same loudness, from the file's metadata.
    pub normalize: bool,
}

pub struct NamPedal {
    pub(crate) fade: Fade,
    sr: f32,
    slot: Slot<ModelEngine>,
    crossfade: usize,
    /// The clean bass below the crossover: a fourth-order low-pass, run on the mono input.
    low: [Biquad; 2],
    /// The clean lows, delayed by the model's latency so they line up with the capture.
    low_line: DelayLine,
    /// The clean signal per channel, delayed by the model's latency: the fade's dry side.
    dry: [DelayLine; MAX_CHANNELS],
    s: NamSettings,
    /// The input above the crossover, which goes through the capture.
    xs: [f32; CHUNK],
    /// The input below the crossover, which skips it.
    lows: [f32; CHUNK],
    ys: [f32; CHUNK],
    olds: [f32; CHUNK],
}

impl NamPedal {
    pub fn new(sr: f32) -> Self {
        Self {
            fade: Fade::new(false, sr),
            sr,
            slot: Slot::default(),
            crossfade: ((CROSSFADE_SECONDS * sr) as usize).max(1),
            low: [Biquad::new(Coeffs::PASS); 2],
            low_line: DelayLine::new(MAX_LATENCY + 4),
            dry: std::array::from_fn(|_| DelayLine::new(MAX_LATENCY + 4)),
            s: NamSettings { on: false, input_db: 0.0, output_db: 0.0, crossover_hz: NAM_DEFAULT_HZ, normalize: true },
            xs: [0.0; CHUNK],
            lows: [0.0; CHUNK],
            ys: [0.0; CHUNK],
            olds: [0.0; CHUNK],
        }
    }

    pub fn set(&mut self, s: &NamSettings) {
        self.fade.set(s.on);
        let lo = Coeffs::lowpass(self.sr, s.crossover_hz.clamp(NAM_MIN_HZ, NAM_MAX_HZ), 0.707);
        self.low[0].set(lo);
        self.low[1].set(lo);
        self.s = *s;
    }

    /// The delay the model adds at this sample rate: 0 unless it has to be resampled.
    pub fn latency(&self) -> usize {
        self.slot.current.as_ref().map_or(0, |m| m.latency()).min(MAX_LATENCY)
    }

    pub fn has_model(&self) -> bool {
        self.slot.current.as_ref().is_some_and(|m| !m.is_empty())
    }

    /// Takes the engine the loader built, if there's one waiting. At the start of a chunk.
    pub fn swap(&mut self, engines: &Engines) {
        self.slot.swap(&engines.models);
    }

    fn delayed(line: &mut DelayLine, x: f32, latency: usize) -> f32 {
        line.push(x);
        if latency == 0 {
            x
        } else {
            // `read(1)` is the sample just pushed, so `latency` samples ago is `latency + 1`.
            line.read((latency + 1) as f32)
        }
    }

    pub fn process_chunk(&mut self, frames: &mut [Frame], n: usize, engines: &Engines) {
        let latency = self.latency();
        let len = frames.len().min(CHUNK);
        if self.fade.off() {
            // Off, it still delays by the model's latency, so the board's timing (and the
            // latency the host compensates) doesn't change with the footswitch.
            if latency > 0 {
                for frame in frames[..len].iter_mut() {
                    for (x, line) in frame[..n].iter_mut().zip(&mut self.dry) {
                        *x = Self::delayed(line, *x, latency);
                    }
                }
            } else {
                for frame in frames[..len].iter() {
                    for (x, line) in frame[..n].iter().zip(&mut self.dry) {
                        line.push(*x);
                    }
                }
            }
            return;
        }
        let input = db_to_gain(self.s.input_db);
        let output = db_to_gain(self.s.output_db);
        for (t, frame) in frames[..len].iter().enumerate() {
            // The model is mono: it plays the channels' average. The clean lows skip it (ADR 0047).
            let x = frame[..n].iter().sum::<f32>() / n.max(1) as f32 * input;
            let first = self.low[0].process(x);
            let low = self.low[1].process(first);
            self.lows[t] = low;
            self.xs[t] = x - low;
        }
        let Some(model) = self.slot.current.as_mut() else { return };
        model.process_block(&self.xs[..len], &mut self.ys[..len]);
        let level = |m: &ModelEngine, normalize: bool| if normalize && !m.is_empty() { m.normalize_gain } else { 1.0 };
        let new_level = level(model, self.s.normalize);
        let fading = self.slot.fading.is_some();
        let mut old_level = 1.0;
        if let Some(old) = self.slot.fading.as_mut() {
            old.process_block(&self.xs[..len], &mut self.olds[..len]);
            old_level = level(old, self.s.normalize);
        }
        for t in 0..len {
            let mut y = self.ys[t] * new_level;
            // The lows follow the capture's level, so they keep their balance with the model.
            let mut lows_level = new_level;
            if fading {
                let share = self.slot.fade(&engines.models, self.crossfade);
                let o = self.olds[t] * old_level;
                y = o + (y - o) * share;
                lows_level = old_level + (new_level - old_level) * share;
            }
            let low = Self::delayed(&mut self.low_line, self.lows[t] * lows_level, latency);
            let fade = self.fade.next();
            let frame = &mut frames[t];
            for (x, line) in frame[..n].iter_mut().zip(&mut self.dry) {
                let dry = Self::delayed(line, *x, latency);
                let wet = flush((y + low) * output);
                *x = dry + (wet - dry) * fade;
            }
        }
    }

    pub fn reset(&mut self) {
        if let Some(m) = self.slot.current.as_mut() {
            m.reset();
        }
        for b in &mut self.low {
            b.reset();
        }
        self.low_line.reset();
        for l in &mut self.dry {
            l.reset();
        }
    }
}

// ------------------------------------------------------------------------- Cab

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CabSettings {
    pub on: bool,
    /// The cabinet against the direct bass, 0 to 1: the DI blend.
    pub mix: f32,
    pub level_db: f32,
    /// 0 to 1: 20 to 200 Hz.
    pub low_cut: f32,
    /// 0 to 1: 2 to 16 kHz.
    pub high_cut: f32,
    /// The built-in cabinet, played when no IR is loaded (ADR 0040): indices into `cabinet`.
    pub cab_type: usize,
    pub enclosure: usize,
    pub mic: usize,
}

pub fn cab_low_cut_hz(low_cut: f32) -> f32 {
    20.0 * 10f32.powf(low_cut.clamp(0.0, 1.0))
}

pub fn cab_high_cut_hz(high_cut: f32) -> f32 {
    2_000.0 * 8f32.powf(high_cut.clamp(0.0, 1.0))
}

/// The Cab IR pedal. With no IR loaded it plays the built-in cabinet (ADR 0040); with one, the
/// IR, which takes over over the same crossfade as a new IR. The cut and level go after either.
pub struct CabPedal {
    pub(crate) fade: Fade,
    sr: f32,
    slot: Slot<CabEngine>,
    crossfade: usize,
    low: [Biquad; MAX_CHANNELS],
    high: [Biquad; MAX_CHANNELS],
    /// The built-in cabinet's biquads per channel, and how many of them are in use.
    built: [[Biquad; cabinet::MAX_STAGES]; MAX_CHANNELS],
    built_stages: usize,
    /// How much of the output is the IR rather than the built-in cabinet, 0 to 1.
    ir_share: f32,
    s: CabSettings,
}

impl CabPedal {
    pub fn new(sr: f32) -> Self {
        let (stages, count) = cabinet::stages(cabinet::DEFAULT_TYPE, cabinet::DEFAULT_ENCLOSURE, cabinet::DEFAULT_MIC, sr);
        let mut built = [[Biquad::new(Coeffs::PASS); cabinet::MAX_STAGES]; MAX_CHANNELS];
        for channel in built.iter_mut() {
            for (b, c) in channel.iter_mut().zip(stages.iter()) {
                b.set(*c);
            }
        }
        Self {
            fade: Fade::new(false, sr),
            sr,
            slot: Slot::default(),
            crossfade: ((CROSSFADE_SECONDS * sr) as usize).max(1),
            low: [Biquad::new(Coeffs::PASS); MAX_CHANNELS],
            high: [Biquad::new(Coeffs::PASS); MAX_CHANNELS],
            built,
            built_stages: count,
            ir_share: 0.0,
            s: CabSettings { on: false, mix: 1.0, level_db: 0.0, low_cut: 0.0, high_cut: 1.0, cab_type: cabinet::DEFAULT_TYPE, enclosure: cabinet::DEFAULT_ENCLOSURE, mic: cabinet::DEFAULT_MIC },
        }
    }

    pub fn set(&mut self, s: &CabSettings) {
        self.fade.set(s.on);
        let (lo, hi) = (Coeffs::highpass(self.sr, cab_low_cut_hz(s.low_cut), 0.707), Coeffs::lowpass(self.sr, cab_high_cut_hz(s.high_cut), 0.707));
        for c in 0..MAX_CHANNELS {
            self.low[c].set(lo);
            self.high[c].set(hi);
        }
        let (stages, count) = cabinet::stages(s.cab_type, s.enclosure, s.mic, self.sr);
        self.built_stages = count;
        for channel in self.built.iter_mut() {
            for (b, c) in channel.iter_mut().zip(stages.iter()) {
                b.set(*c);
            }
        }
        self.s = *s;
    }

    /// Whether an IR is loaded. Without one the pedal plays the built-in cabinet.
    pub fn has_ir(&self) -> bool {
        self.slot.current.as_ref().is_some_and(|c| !c.is_empty())
    }

    pub fn swap(&mut self, engines: &Engines) {
        self.slot.swap(&engines.cabs);
    }

    pub fn process_chunk(&mut self, frames: &mut [Frame], n: usize, engines: &Engines) {
        if self.fade.off() {
            return;
        }
        let level = db_to_gain(self.s.level_db);
        let ramp = 1.0 / self.crossfade as f32;
        for frame in frames.iter_mut() {
            let share = self.slot.fade(&engines.cabs, self.crossfade);
            let fade = self.fade.next();
            let has_ir = self.has_ir();
            self.ir_share = if has_ir { (self.ir_share + ramp).min(1.0) } else { (self.ir_share - ramp).max(0.0) };
            // The built-in cabinet, per channel.
            let mut built = [0.0f32; MAX_CHANNELS];
            for c in 0..n {
                let mut v = frame[c];
                for stage in self.built[c][..self.built_stages].iter_mut() {
                    v = stage.process(v);
                }
                built[c] = v;
            }
            // The IR, if one is loaded. Without one it's the built-in cabinet, so the blend is a no-op.
            let mut ir = built;
            if has_ir {
                // A mono IR plays the channels' average once; a stereo one plays each channel.
                let stereo = self.slot.current.as_ref().is_some_and(|c| c.is_stereo()) || self.slot.fading.as_ref().is_some_and(|o| o.is_stereo());
                let mono = frame[..n].iter().sum::<f32>() / n.max(1) as f32;
                if let Some(cab) = self.slot.current.as_mut() {
                    for c in 0..if stereo { n } else { 1 } {
                        let input = if stereo { frame[c] } else { mono };
                        let mut v = cab.process(c, input);
                        if let Some(old) = self.slot.fading.as_mut() {
                            // An empty old IR is the built-in cabinet, not a pass-through.
                            let o = if old.is_empty() { built[c] } else { old.process(c, input) };
                            v = o + (v - o) * share;
                        }
                        ir[c] = v;
                    }
                    if !stereo {
                        for c in 1..n {
                            ir[c] = ir[0];
                        }
                    }
                }
            }
            let mut wet = [0.0f32; MAX_CHANNELS];
            for c in 0..n {
                let w = built[c] + (ir[c] - built[c]) * self.ir_share;
                wet[c] = self.high[c].process(self.low[c].process(w)) * level;
            }
            for c in 0..n {
                let x = &mut frame[c];
                let mixed = *x + (wet[c] - *x) * self.s.mix;
                *x += (mixed - *x) * fade;
            }
        }
    }

    pub fn reset(&mut self) {
        if let Some(c) = self.slot.current.as_mut() {
            c.reset();
        }
        for b in self.low.iter_mut().chain(&mut self.high) {
            b.reset();
        }
        for b in self.built.iter_mut().flatten() {
            b.reset();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chain::{Layout, Pedal as P, DEFAULT_ORDER};
    use crate::engine::{block_for, CabEngine, ModelEngine};
    use crate::nam::NamFile;
    use crate::pedals::{Board, Settings};
    use serde_json::json;
    use std::f32::consts::TAU;

    const SR: f32 = 48_000.0;

    /// A Linear model: a plain gain, trained at `rate`.
    fn gain_model(gain: f32, rate: f32) -> NamFile {
        NamFile::from_json(&json!({
            "version": "0.5.4", "architecture": "Linear", "sample_rate": rate,
            "config": {"receptive_field": 1, "bias": false}, "weights": [gain]
        }))
        .expect("a Linear model")
    }

    fn post_model(board: &Board, file: NamFile) {
        board.engines().models.post(Box::new(ModelEngine::new(file.model, file.sample_rate, SR, None)));
    }

    fn sine(i: usize, hz: f32) -> f32 {
        0.3 * (TAU * hz * i as f32 / SR).sin()
    }

    /// Runs `samples` mono samples through the board in chunks of `chunk`.
    fn run(board: &mut Board, samples: usize, chunk: usize, input: impl Fn(usize) -> f32) -> Vec<f32> {
        let mut out = Vec::with_capacity(samples);
        let mut start = 0;
        while start < samples {
            let len = chunk.min(samples - start);
            let mut frames = [[0.0f32; MAX_CHANNELS]; CHUNK];
            for (t, f) in frames[..len].iter_mut().enumerate() {
                f[0] = input(start + t);
            }
            board.process_chunk(&mut frames[..len], 1);
            out.extend(frames[..len].iter().map(|f| f[0]));
            start += len;
        }
        out
    }

    #[test]
    fn chunks_sound_the_same_as_one_sample_at_a_time() {
        let mut s = Settings::default();
        s.comp.on = true;
        s.drive.on = true;
        s.chorus.on = true;
        s.delay.on = true;
        s.eq.on = true;
        s.eq.bands_db[1] = 6.0;
        let render = |chunk: usize| {
            let mut board = Board::new(SR);
            board.set_block(&s);
            run(&mut board, 9_600, chunk, |i| sine(i, 55.0))
        };
        assert_eq!(render(1), render(CHUNK));
        assert_eq!(render(1), render(37));
    }

    #[test]
    fn nam_plays_the_model_above_the_crossover() {
        let mut s = Settings::default();
        s.nam.on = true;
        let mut board = Board::new(SR);
        board.set_block(&s);
        board.set_order(&Layout::from([P::Nam, P::Oct, P::Drive, P::Filter, P::Chorus, P::Delay, P::Eq]));
        post_model(&board, gain_model(0.5, SR));
        let out = run(&mut board, 4_800, CHUNK, |i| sine(i, 1_000.0));
        assert!(board.has_model());
        assert_eq!(board.latency(), 0, "the same rate needs no resampling");
        // Past the footswitch's fade, the model halves a tone well above the crossover.
        for i in 2_000..4_800 {
            assert!((out[i] - 0.5 * sine(i, 1_000.0)).abs() < 1e-3, "{i}: {}", out[i]);
        }
    }

    #[test]
    fn the_clean_lows_skip_the_capture_and_keep_the_fundamental() {
        // A silent capture: what comes out below the crossover is the clean bass alone.
        let mut s = Settings::default();
        s.nam.on = true;
        s.nam.crossover_hz = 150.0;
        let mut board = Board::new(SR);
        board.set_block(&s);
        board.set_order(&Layout::from([P::Nam, P::Oct, P::Drive, P::Filter, P::Chorus, P::Delay, P::Eq]));
        post_model(&board, gain_model(0.0, SR));
        run(&mut board, 2_400, CHUNK, |i| sine(i, 40.0));
        let out = run(&mut board, 4_800, CHUNK, |i| sine(i + 2_400, 40.0));
        let peak = out[2_000..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!((0.28..0.31).contains(&peak), "40 Hz came out at {peak}");
    }

    #[test]
    fn a_thin_capture_keeps_the_fundamental_through_the_crossover() {
        // A two-tap difference loses the lows the way a thin capture does (ADR 0047).
        let mut s = Settings::default();
        s.nam.on = true;
        let mut board = Board::new(SR);
        board.set_block(&s);
        board.set_order(&Layout::from([P::Nam, P::Oct, P::Drive, P::Filter, P::Chorus, P::Delay, P::Eq]));
        let thin = NamFile::from_json(&json!({
            "version": "0.5.4", "architecture": "Linear", "sample_rate": SR,
            "config": {"receptive_field": 2, "bias": false}, "weights": [1.0, -1.0]
        }))
        .expect("a Linear model");
        post_model(&board, thin);
        run(&mut board, 2_400, CHUNK, |i| sine(i, 40.0));
        let out = run(&mut board, 4_800, CHUNK, |i| sine(i + 2_400, 40.0));
        let peak = out[2_000..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.27, "the fundamental came out at {peak}");
    }

    #[test]
    fn a_resampled_model_reports_latency_and_keeps_it_when_switched_off() {
        let mut s = Settings::default();
        s.nam.on = true;
        let mut board = Board::new(SR);
        board.set_block(&s);
        board.set_order(&Layout::from([P::Nam, P::Oct, P::Drive, P::Filter, P::Chorus, P::Delay, P::Eq]));
        post_model(&board, gain_model(1.0, 44_100.0));
        // Long enough for the board to fade through to the new layout.
        run(&mut board, 4_800, CHUNK, |_| 0.0);
        let latency = board.latency();
        assert!(latency > 0 && latency < MAX_LATENCY, "{latency}");
        // Off, an impulse still comes out `latency` samples late.
        s.nam.on = false;
        board.set_block(&s);
        run(&mut board, 4_800, CHUNK, |_| 0.0);
        let out = run(&mut board, 4_800, CHUNK, |i| if i == 100 { 1.0 } else { 0.0 });
        let peak = out.iter().enumerate().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).unwrap().0;
        assert_eq!(peak, 100 + latency);
        // A board without the NAM pedal has none.
        board.set_order(&Layout::from(DEFAULT_ORDER));
        run(&mut board, 4_800, CHUNK, |_| 0.0);
        assert_eq!(board.latency(), 0);
    }

    #[test]
    fn the_path_without_the_nam_pedal_waits_for_it() {
        // Split to both paths, NAM (resampled, so it has latency) on path A only, then Merge.
        let mut s = Settings::default();
        s.split.on = true;
        s.split.crossover = false;
        s.merge.on = true;
        s.nam.on = true;
        let mut board = Board::new(SR);
        board.set_block(&s);
        let layout = Layout::from([P::Split, P::Nam, P::Merge, P::Comp, P::Oct, P::Drive, P::Eq]);
        board.set_order(&layout);
        post_model(&board, gain_model(1.0, 44_100.0));
        run(&mut board, 9_600, CHUNK, |_| 0.0);
        let latency = board.latency();
        assert!(latency > 0);
        let out = run(&mut board, 9_600, CHUNK, |i| if i == 200 { 1.0 } else { 0.0 });
        // One arrival, not two: path B came out at the same time as path A.
        let peak = out.iter().enumerate().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).unwrap().0;
        assert_eq!(peak, 200 + latency);
        let early: f32 = out[..200 + latency - 8].iter().map(|v| v.abs()).fold(0.0, f32::max);
        assert!(early < 0.05, "path B arrived early: {early}");
    }

    #[test]
    fn cab_convolves_and_mix_brings_back_the_dry_bass() {
        let mut s = Settings::default();
        s.cab.on = true;
        s.cab.low_cut = 0.0;
        s.cab.high_cut = 1.0;
        let mut board = Board::new(SR);
        board.set_block(&s);
        board.set_order(&Layout::from([P::Cab, P::Oct, P::Drive, P::Filter, P::Chorus, P::Delay, P::Eq]));
        // An IR that's a 10-sample delay at half level.
        let mut ir = vec![0.0f32; 64];
        ir[10] = 0.5;
        board.engines().cabs.post(Box::new(CabEngine::new(&[ir], 2, block_for(SR))));
        run(&mut board, 4_800, CHUNK, |_| 0.0);
        assert!(board.has_ir());
        let out = run(&mut board, 4_800, CHUNK, |i| if i == 1_000 { 1.0 } else { 0.0 });
        let peak = out.iter().enumerate().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).unwrap();
        // The 16 kHz high cut adds under a sample of delay.
        assert!((1_010..=1_011).contains(&peak.0), "{}", peak.0);
        assert!(*peak.1 > 0.3, "{}", peak.1);
        s.cab.mix = 0.0;
        board.set_block(&s);
        run(&mut board, 4_800, CHUNK, |_| 0.0);
        let out = run(&mut board, 2_000, CHUNK, |i| if i == 500 { 1.0 } else { 0.0 });
        assert_eq!(out[500], 1.0, "Mix at 0 is the dry bass");
    }

    #[test]
    fn with_no_ir_the_cab_plays_the_built_in_cabinet() {
        let mut s = Settings::default();
        s.cab.on = true;
        let mut board = Board::new(SR);
        board.set_block(&s);
        board.set_order(&Layout::from([P::Cab, P::Oct, P::Drive, P::Filter, P::Chorus, P::Delay, P::Eq]));
        run(&mut board, 4_800, CHUNK, |_| 0.0);
        assert!(!board.has_ir());
        assert_eq!(board.latency(), 0, "the built-in cabinet adds no latency");
        let out = run(&mut board, 4_800, CHUNK, |i| if i == 100 { 1.0 } else { 0.0 });
        // Not a pass-through: the impulse comes out reshaped, and it arrives at once.
        assert!((out[100] - 1.0).abs() > 0.05, "{}", out[100]);
        let peak = out.iter().enumerate().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).unwrap().0;
        assert!((100..116).contains(&peak), "peak at {peak}");
        // The bass comes through: a 60 Hz sine keeps most of its level.
        let mut board = Board::new(SR);
        board.set_block(&s);
        board.set_order(&Layout::from([P::Cab, P::Oct, P::Drive, P::Filter, P::Chorus, P::Delay, P::Eq]));
        run(&mut board, 9_600, CHUNK, |i| sine(i, 60.0));
        let out = run(&mut board, 4_800, CHUNK, |i| sine(i + 9_600, 60.0));
        let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.2, "60 Hz came out at {peak}");
    }

    #[test]
    fn a_different_speaker_sounds_different_with_no_ir() {
        let render = |cab_type: usize| {
            let mut s = Settings::default();
            s.cab.on = true;
            s.cab.cab_type = cab_type;
            let mut board = Board::new(SR);
            board.set_block(&s);
            board.set_order(&Layout::from([P::Cab, P::Oct, P::Drive, P::Filter, P::Chorus, P::Delay, P::Eq]));
            run(&mut board, 4_800, CHUNK, |i| sine(i, 2_000.0))
        };
        let a = render(0);
        let b = render(2);
        let diff: f32 = a.iter().zip(&b).map(|(x, y)| (x - y).abs()).sum();
        assert!(diff > 1.0, "{diff}");
    }

    #[test]
    fn a_mono_ir_keeps_each_channel_s_own_dry() {
        let mut s = Settings::default();
        s.cab.on = true;
        s.cab.mix = 0.5;
        let mut board = Board::new(SR);
        board.set_block(&s);
        board.set_order(&Layout::from([P::Cab, P::Oct, P::Drive, P::Filter, P::Chorus, P::Delay, P::Eq]));
        board.engines().cabs.post(Box::new(CabEngine::new(&[vec![0.0; 32]], 2, block_for(SR))));
        // A silent IR: what's left is half of each channel's own input, once the IR has faded in.
        for _ in 0..3_000 {
            let mut frames = [[0.4, -0.2]; CHUNK];
            board.process_chunk(&mut frames, 2);
        }
        let mut frames = [[0.4, -0.2]; CHUNK];
        board.process_chunk(&mut frames, 2);
        assert!((frames[0][0] - 0.2).abs() < 1e-4 && (frames[0][1] + 0.1).abs() < 1e-4, "{:?}", frames[0]);
    }

    #[test]
    fn the_loader_reads_a_model_and_reports_a_bad_file() {
        use crate::loading::{Engines, Loader};
        use std::sync::{Arc, Mutex};
        let dir = std::env::temp_dir().join(format!("bass-pedalboard-nam-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let good = dir.join("Clean DI.nam");
        std::fs::write(&good, json!({
            "version": "0.5.4", "architecture": "Linear", "sample_rate": 48000,
            "config": {"receptive_field": 1, "bias": false}, "weights": [0.7],
            "metadata": {"gear_make": "Acme", "gear_model": "B-100"}
        }).to_string()).unwrap();
        let bad = dir.join("Broken.nam");
        std::fs::write(&bad, "{ not json").unwrap();

        let engines = Arc::new(Engines::default());
        let path = Arc::new(Mutex::new(good.to_string_lossy().into_owned()));
        let loader = Loader::new(engines.clone(), path.clone(), Arc::new(Mutex::new(String::new())));
        loader.build_model();
        let status = loader.model_status.lock().unwrap().clone();
        assert_eq!(status.name, "Clean DI.nam");
        assert_eq!(status.metadata.gear_model.as_deref(), Some("B-100"));
        assert!(engines.models.take().is_some_and(|m| !m.is_empty()));

        // A bad file keeps what was playing and says why.
        loader.set_model_path(bad.to_string_lossy().into_owned());
        loader.build_model();
        let status = loader.model_status.lock().unwrap().clone();
        assert_eq!(status.name, "Broken.nam");
        assert!(status.error.is_some());
        assert!(engines.models.take().is_none(), "nothing new was posted");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_heavy_model_is_warned_about_and_a_light_one_is_not() {
        assert!(crate::loading::heavy_warning(4_880).is_none(), "8 channels, 10 layers");
        assert!(crate::loading::heavy_warning(18_720).is_some(), "16 channels, 10 layers");
    }

    #[test]
    fn nam_and_cab_never_allocate_even_while_swapping_engines() {
        let mut s = Settings::default();
        s.nam.on = true;
        s.cab.on = true;
        s.split.on = true;
        s.split.crossover = false;
        s.merge.on = true;
        let mut board = Board::new(SR);
        board.set_block(&s);
        board.set_order(&Layout::from([P::Split, P::Nam, P::Cab, P::Merge, P::Comp, P::Oct, P::Eq]));
        let file = NamFile::from_json(&json!({
            "version": "0.5.0", "architecture": "WaveNet", "sample_rate": 44100,
            "config": {
                "layers": [{
                    "input_size": 1, "condition_size": 1, "channels": 2, "head_size": 1,
                    "kernel_size": 3, "dilations": [1, 2, 4], "activation": "Tanh", "gated": true, "head_bias": false
                }],
                "head_scale": 0.1
            },
            "weights": vec![0.1f32; 2 + 3 * (4 * 2 * 3 + 4 + 4 + 2 * 2 + 2) + 2 + 1]
        }))
        .expect("a small WaveNet");
        let ir: Vec<f32> = (0..20_000).map(|i| (-(i as f32) / 2000.0).exp() * ((i * 7) % 13) as f32 / 13.0).collect();
        board.engines().models.post(Box::new(ModelEngine::new(file.model.clone(), file.sample_rate, SR, None)));
        board.engines().cabs.post(Box::new(CabEngine::new(&[ir.clone(), ir.clone()], 2, block_for(SR))));
        run(&mut board, CHUNK, CHUNK, |_| 0.0);
        // The next ones wait in the mailboxes, and get swapped in under the allocator check.
        board.engines().models.post(Box::new(ModelEngine::new(file.model, file.sample_rate, SR, None)));
        board.engines().cabs.post(Box::new(CabEngine::new(&[ir.clone(), ir], 2, block_for(SR))));
        let mut frames = [[0.0f32; MAX_CHANNELS]; CHUNK];
        nice_assert_no_alloc::assert_no_alloc(|| {
            for block in 0..200 {
                for (t, f) in frames.iter_mut().enumerate() {
                    let v = ((block * CHUNK + t) as f32 * 0.03).sin() * 0.3;
                    *f = [v, v];
                }
                board.process_chunk(&mut frames, 2);
            }
        });
        board.engines().collect();
    }
}
