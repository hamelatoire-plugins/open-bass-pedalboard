//! The pedals and the board that chains them. Order is fixed, as on a real board:
//! compressor, octaver, overdrive, envelope filter, chorus, delay, EQ (ADR 0003).

use crate::chain::{Layout, Order, Pedal};
pub use crate::multiband::MultibandSettings;
use crate::multiband::Multiband;
pub use crate::amp::*;
use crate::analogue::{ln_cosh, tape_saturate, BucketBrigade, TapeWobble, BBD_TONE_HZ};
use crate::oversampling::{Aligned, Oversampler};
use crate::auto_gain::AutoGain;
use crate::output_tools::{OutputToolSettings, OutputTools};
use crate::loading::Engines;
use std::sync::Arc;
pub use crate::effects::*;
use crate::bass_overdrive::{BassOverdrive, BassOverdriveSettings};
use crate::dsp::{db_to_gain, flush, one_pole, Biquad, Coeffs, DelayLine, Fade, Svf, Trail};
pub use crate::pitch_shift::PitchSettings;
use crate::pitch_shift::PitchShifter;
use std::f32::consts::TAU;

pub const MAX_CHANNELS: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CompSettings {
    pub on: bool,
    /// Gain into the compressor: more input, more squeeze (the threshold is fixed).
    pub input_db: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub ratio: f32,
    pub output_db: f32,
    /// 0 is the input with no compression, 1 is fully compressed (a parallel mix).
    pub blend: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OctSettings {
    pub on: bool,
    /// The level of the note one octave down, 0 to 1.
    pub sub: f32,
    /// The level of the original note, 0 to 1.
    pub dry: f32,
    /// The level of the note one octave up, 0 to 1.
    pub up: f32,
    /// The level of the note two octaves down, 0 to 1.
    pub sub2: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DriveSettings {
    pub on: bool,
    pub drive: f32,
    /// How much clean bass runs beside the drive, 0 to 1.
    pub blend: f32,
    /// How much bass is cut before the clipper and put back after it, 0 to 1 (ADR 0035): less
    /// low-end flub under drive. 0 is the amp drive without the tilt.
    pub tight: f32,
    pub level_db: f32,
    pub bass_db: f32,
    pub mid_db: f32,
    pub treble_db: f32,
    pub presence_db: f32,
    /// The Mid band at 1 kHz instead of 500 Hz.
    pub mid_high: bool,
    /// The Bass band at 40 Hz instead of 80 Hz.
    pub bass_low: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FilterSettings {
    pub on: bool,
    pub sens: f32,
    /// Resonance, shown as Q.
    pub res: f32,
    /// The filter closes as you play harder, instead of opening.
    pub down: bool,
    /// The level of the unfiltered bass, 0 to 1.
    pub dry: f32,
    /// The level of the filtered bass, 0 to 1.
    pub fx: f32,
    /// How long the filter takes to close after a note, in ms.
    pub decay_ms: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChorusSettings {
    pub on: bool,
    pub rate_hz: f32,
    pub depth: f32,
    /// The effect level.
    pub mix: f32,
    /// How much low end the chorus keeps: 0 cuts everything under about 500 Hz, 1 is flat. The cut is 4th order (ADR 0041).
    pub low_filter: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DelaySettings {
    pub on: bool,
    /// The time in ms, when the delay isn't synced to the host's tempo.
    pub time_ms: f32,
    pub feedback: f32,
    /// The wet level.
    pub mix: f32,
    /// A high-pass in the loop, in Hz: a low cut on the repeats only (20 is flat). ADR 0042.
    pub low_cut_hz: f32,
    /// A bucket-brigade's band limit and sample-and-hold on the repeats, instead of a digital line.
    pub bbd: bool,
    /// Scales the tape wow and flutter: 1 is the shipped depth, 0 none.
    pub wobble: f32,
    /// Turns the repeats down while the dry bass plays.
    pub duck: bool,
    /// How far the repeats drop at full level: 0.6 is -8 dB.
    pub duck_depth: f32,
    /// How long the repeats take to come back after the bass stops, in seconds.
    pub duck_release_s: f32,
    /// Takes the time from the host's tempo, as `sync_beats` of a beat.
    pub sync: bool,
    pub sync_beats: f32,
    /// A sine on the delay time: depth in ms and rate in Hz.
    pub mod_ms: f32,
    pub mod_hz: f32,
    /// The repeats ring out after the footswitch goes off, instead of stopping (ADR 0062).
    pub trails: bool,
}

/// The delay's extra controls, where they're off or at the old sound's values (ADR 0042).
pub const DELAY_LOW_CUT_DEFAULT_HZ: f32 = 40.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EqSettings {
    pub on: bool,
    /// The gain of each band in `EQ_BANDS_HZ`, in dB.
    pub bands_db: [f32; EQ_BANDS],
    pub level_db: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub input_db: f32,
    pub output_db: f32,
    /// Keep the output as loud as the input (ADR 0022).
    pub auto_gain: bool,
    /// The Output column's listening tools (ADR 0064, ADR 0065), all off by default.
    pub output_tools: OutputToolSettings,
    pub comp: CompSettings,
    pub oct: OctSettings,
    pub drive: DriveSettings,
    pub filter: FilterSettings,
    pub chorus: ChorusSettings,
    pub delay: DelaySettings,
    pub eq: EqSettings,
    pub tuner: TunerSettings,
    pub synth: SynthSettings,
    pub fuzz: FuzzSettings,
    pub gate: GateSettings,
    pub phaser: PhaserSettings,
    pub flanger: FlangerSettings,
    pub tremolo: TremoloSettings,
    pub reverb: ReverbSettings,
    pub wah: WahSettings,
    pub freeze: FreezeSettings,
    pub bitcrusher: BitcrusherSettings,
    pub pitch: PitchSettings,
    pub overdrive: BassOverdriveSettings,
    pub multiband: MultibandSettings,
    pub di: DiSettings,
    pub split: SplitSettings,
    pub merge: MergeSettings,
    pub nam: NamSettings,
    pub cab: CabSettings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            input_db: 0.0,
            output_db: 0.0,
            auto_gain: false,
            output_tools: OutputToolSettings::default(),
            comp: CompSettings { on: false, input_db: 6.0, attack_ms: 5.0, release_ms: 200.0, ratio: 4.0, output_db: 6.0, blend: 1.0 },
            oct: OctSettings { on: false, sub: 0.7, dry: 1.0, up: 0.0, sub2: 0.0 },
            drive: DriveSettings { on: false, drive: 0.4, blend: 0.35, tight: 1.0, level_db: 0.0, bass_db: 0.0, mid_db: 0.0, treble_db: 0.0, presence_db: 0.0, mid_high: false, bass_low: false },
            filter: FilterSettings { on: false, sens: 0.5, res: 0.4, down: false, dry: 0.2, fx: 0.8, decay_ms: 120.0 },
            chorus: ChorusSettings { on: false, rate_hz: 0.8, depth: 0.5, mix: 0.4, low_filter: 0.3 },
            delay: DelaySettings {
                on: false,
                time_ms: 380.0,
                feedback: 0.3,
                mix: 0.25,
                low_cut_hz: DELAY_LOW_CUT_DEFAULT_HZ,
                bbd: false,
                wobble: 1.0,
                duck: false,
                duck_depth: 0.6,
                duck_release_s: 0.3,
                sync: false,
                sync_beats: 0.75,
                mod_ms: 0.0,
                mod_hz: 0.5,
                trails: true,
            },
            eq: EqSettings { on: false, bands_db: [0.0; EQ_BANDS], level_db: 0.0 },
            tuner: TunerSettings { on: false, mute: true, reference_hz: 440.0 },
            synth: SynthSettings { on: false, dry: 0.5, synth: 0.8, sens: 0.5, ctrl: 0.5, voice: 0 },
            fuzz: FuzzSettings { on: false, fuzz: 0.5, tone: 0.5, blend: 0.5, level_db: 0.0, bias: 1.0 },
            gate: GateSettings { on: false, threshold_db: -55.0, release_ms: 80.0, range_db: GATE_SILENCE_DB, hold_ms: 0.0, mains: GateMains::Off },
            phaser: PhaserSettings { on: false, rate_hz: 0.5, depth: 0.6, feedback: 0.4, mix: 1.0 },
            flanger: FlangerSettings { on: false, rate_hz: 0.25, depth: 0.6, feedback: 0.5, mix: 0.6, log_sweep: false, through_zero: false, regen_invert: false },
            tremolo: TremoloSettings {
                on: false,
                rate_hz: 4.0,
                depth: 0.6,
                shape: TremoloShape::Sine,
                lows: TremoloLows::Steady,
                stereo: TremoloStereo::Same,
                sync: TremoloSync::Free,
            },
            // A low cut around 190 Hz, so the reverb doesn't muddy the low end. The Dense network is the default (ADR 0032).
            reverb: ReverbSettings { on: false, decay: 0.5, tone: 0.5, low_cut: 0.7, mix: 0.25, duck: 0.0, trails: true },
            wah: WahSettings { on: false, position: 0.5, q: 0.25, mix: 1.0, range: 0, lows: 0.5, q_follow: 1.0 },
            freeze: FreezeSettings { on: false, level: 0.8, dry: 1.0, swell_ms: 300.0, octave: 0.0, octave_up: false },
            bitcrusher: BitcrusherSettings { on: false, bits: 6.0, rate_hz: 6_000.0, mix: 1.0, lows: 0.5, level_db: 0.0, alias: false },
            pitch: PitchSettings::default(),
            overdrive: BassOverdriveSettings { on: false, drive: 0.5, tone: 0.6, lows: 1.0, level_db: 0.0, thin: false },
            multiband: MultibandSettings { on: false, amount_db: 6.0, balance: 0.0, blend: 1.0, output_db: 6.0 },
            di: DiSettings { on: false, blend: 0.0, drive: 0.5, valve: false, low_cut_hz: 120.0, grunt_db: 0.0, mid_db: 0.0, mid_high: false, attack_db: 0.0, presence_db: 0.0, level_db: 0.0 },
            split: SplitSettings { on: false, crossover: true, freq_hz: 120.0 },
            merge: MergeSettings { on: false, level_a_db: 0.0, level_b_db: 0.0, pan_a: 0.0, pan_b: 0.0, flip_b: false },
            nam: NamSettings { on: false, input_db: 0.0, output_db: 0.0, crossover_hz: NAM_DEFAULT_HZ, normalize: true },
            // A cabinet's low cut around 30 Hz and high cut around 5.7 kHz: a bass cab's range. With no IR
            // loaded, the built-in 4x10 ported cabinet (ADR 0040).
            cab: CabSettings {
                on: false, mix: 1.0, level_db: 0.0, low_cut: 0.2, high_cut: 0.5,
                cab_type: crate::cabinet::DEFAULT_TYPE, enclosure: crate::cabinet::DEFAULT_ENCLOSURE, mic: crate::cabinet::DEFAULT_MIC,
            },
        }
    }
}

pub(crate) type Frame = [f32; MAX_CHANNELS];

// ---------------------------------------------------------------- compressor

/// The compressor's fixed threshold; Input sets how far over it the bass goes (ADR 0011).
pub const COMP_THRESHOLD_DB: f32 = -24.0;
/// A soft knee this wide, centred on the threshold.
pub const COMP_KNEE_DB: f32 = 6.0;
/// The ratios the Ratio knob steps through.
pub const COMP_RATIOS: [f32; 4] = [4.0, 8.0, 12.0, 20.0];

/// The gain change for a level `level_db` (after the input gain) at `ratio`: 0 or below.
pub fn comp_gain_db(level_db: f32, ratio: f32) -> f32 {
    let over = level_db - COMP_THRESHOLD_DB;
    let slope = 1.0 / ratio - 1.0;
    if 2.0 * over <= -COMP_KNEE_DB {
        0.0
    } else if 2.0 * over >= COMP_KNEE_DB {
        slope * over
    } else {
        slope * (over + COMP_KNEE_DB / 2.0).powi(2) / (2.0 * COMP_KNEE_DB)
    }
}

/// The detector reads this many dB above the mean square, so the Input knob keeps its
/// meaning from the peak detector it replaced: a sine's RMS sits 3 dB under its peak (ADR 0026).
pub const COMP_RMS_CAL_DB: f32 = 2.5;
/// The RMS detector's window (ADR 0026): one bass period or more, so a held note's ripple goes.
const COMP_RMS_MS: f32 = 20.0;
/// The fast release stage of the two-stage release (ADR 0026).
const COMP_FAST_RELEASE_MS: f32 = 50.0;
/// The slow stage builds up over this long while the fast stage is the deeper (ADR 0026).
const COMP_SLOW_BUILD_MS: f32 = 400.0;

/// A feed-forward compressor that looks at the loudest channel, so the stereo image holds.
///
/// It detects the mean square per sample (RMS) and smooths the gain reduction in dB after the
/// curve, decoupled (Open Compressor ADR 0003), so the detector and the release's shape stay
/// apart. The release has a fast stage and a slow stage (ADR 0026). The old peak detector and
/// one-stage release were removed in the next major version.
struct Compressor {
    fade: Fade,
    sr: f32,
    /// The mean square of the loudest channel, smoothed.
    ms: f32,
    /// The gain reduction's fast stage and slow stage, in dB (0 or below).
    fast: f32,
    slow: f32,
    /// One-pole coefficients (the increment per sample), as `one_pole` gives them.
    attack: f32,
    release: f32,
    ms_coeff: f32,
    fast_release: f32,
    slow_attack: f32,
    slow_release: f32,
    blend: f32,
    input: f32,
    ratio: f32,
    output: f32,
    /// The gain reduction the listener hears at the last sample, in dB (0 or below). With Blend
    /// below 1 this is the reduction of the mix, so the meter matches the sound.
    reduction_db: f32,
}

impl Compressor {
    fn new(sr: f32) -> Self {
        Self {
            fade: Fade::new(false, sr),
            sr,
            ms: 0.0,
            fast: 0.0,
            slow: 0.0,
            attack: 1.0,
            release: 1.0,
            ms_coeff: 1.0,
            fast_release: 1.0,
            slow_attack: 1.0,
            slow_release: 1.0,
            blend: 1.0,
            input: 1.0,
            ratio: 4.0,
            output: 1.0,
            reduction_db: 0.0,
        }
    }

    fn set(&mut self, s: &CompSettings) {
        self.fade.set(s.on);
        self.attack = one_pole(self.sr, s.attack_ms * 0.001);
        self.release = one_pole(self.sr, s.release_ms * 0.001);
        self.input = db_to_gain(s.input_db);
        self.ratio = s.ratio.max(1.0);
        self.output = db_to_gain(s.output_db);
        self.blend = s.blend.clamp(0.0, 1.0);
        self.ms_coeff = one_pole(self.sr, COMP_RMS_MS * 0.001);
        self.fast_release = one_pole(self.sr, COMP_FAST_RELEASE_MS * 0.001);
        self.slow_attack = one_pole(self.sr, COMP_SLOW_BUILD_MS * 0.001);
        self.slow_release = self.release;
    }

    fn process(&mut self, frame: &mut Frame, n: usize) {
        let fade = self.fade.next();
        if fade == 0.0 {
            self.reduction_db = 0.0;
            return;
        }
        let gr = self.detect(frame, n);
        // Blend mixes the uncompressed level back in. At 1 this is exactly the reduction.
        let wet = db_to_gain(gr);
        let mix = (1.0 - self.blend) + self.blend * wet;
        self.reduction_db = if self.blend >= 1.0 { gr } else { 20.0 * mix.max(1e-6).log10() };
        let gain = self.input * mix * self.output;
        for x in &mut frame[..n] {
            *x += (*x * gain - *x) * fade;
        }
    }

    /// The reduction: the mean square over 20 ms per sample, the curve, then the release and
    /// attack smoothed in dB.
    fn detect(&mut self, frame: &Frame, n: usize) -> f32 {
        let sq = frame[..n].iter().fold(0.0f32, |m, x| {
            let y = x * self.input;
            m.max(y * y)
        });
        self.ms = flush(self.ms + self.ms_coeff * (sq - self.ms));
        let level_db = 10.0 * self.ms.max(1e-12).log10() + COMP_RMS_CAL_DB;
        self.smooth(comp_gain_db(level_db, self.ratio))
    }

    /// The fast stage follows the target with the attack when the reduction deepens and the
    /// fast release otherwise. The slow stage builds up behind a deeper fast stage and releases
    /// at the Release time; the reduction applied is the deeper of the two.
    fn smooth(&mut self, target: f32) -> f32 {
        let inc = if target < self.fast { self.attack } else { self.fast_release };
        self.fast = flush(self.fast + inc * (target - self.fast));
        let inc = if self.fast < self.slow { self.slow_attack } else { self.slow_release };
        self.slow = flush(self.slow + inc * (self.fast - self.slow));
        self.fast.min(self.slow)
    }

    fn reset(&mut self) {
        self.ms = 0.0;
        self.fast = 0.0;
        self.slow = 0.0;
        self.reduction_db = 0.0;
    }
}

/// The overdrive's gain into the clipper for a Drive setting.
pub fn drive_gain(drive: f32) -> f32 {
    60f32.powf(drive)
}

/// The bias in the overdrive's clipper: it makes the curve lopsided, so it adds even harmonics.
pub const DRIVE_BIAS: f32 = 0.15;
/// The Tight tilt (ADR 0035): a low shelf this many dB at full Tight, at this frequency, cut
/// before the clipper and boosted back after it, so the clipper drives less bass.
pub const DRIVE_TIGHT_DB: f32 = 6.0;
pub const DRIVE_TIGHT_HZ: f32 = 200.0;
/// Full Tight lifts the bass under drive by about 5 dB, because the clipper no longer squashes
/// it (measured at drive 0.7, 55 Hz); this takes that back, at full Tight, from the level.
pub const DRIVE_TIGHT_MAKEUP_DB: f32 = -5.0;

/// The overdrive's clipper: a slightly biased `tanh`, so it adds even harmonics.
pub fn drive_curve(x: f32) -> f32 {
    (x + DRIVE_BIAS).tanh() - DRIVE_BIAS.tanh()
}

/// An antiderivative of `drive_curve` that is 0 at 0, for anti-aliasing (ADR 0025).
pub fn drive_antiderivative(x: f32) -> f32 {
    ln_cosh(x + DRIVE_BIAS) - ln_cosh(DRIVE_BIAS) - x * DRIVE_BIAS.tanh()
}

/// The highest cutoff the envelope filter reaches, in Hz (ADR 0015).
pub const FILTER_MAX_HZ: f32 = 1_400.0;

/// The envelope filter's Sens window, in dBFS (ADR 0031). At Sens 0 the envelope sweeps the
/// filter from -25 to +5 dBFS (hard to open), at 0.5 (the default) from -40 to -10, at 1 from
/// -55 to -25 (opens on a light touch).
pub const FILTER_SENS_SPAN_DB: f32 = 30.0;

/// How far the filter sweeps for a peak level in dBFS, from 0 (the bottom of the cutoff range)
/// to 1 (the top). `sens` is Sensitivity from 0 to 1. Linear in dB, so the sweep covers the
/// playing levels a bass actually reaches.
pub fn filter_open(peak_db: f32, sens: f32) -> f32 {
    let bottom = -25.0 - sens.clamp(0.0, 1.0) * FILTER_SENS_SPAN_DB;
    ((peak_db - bottom) / FILTER_SENS_SPAN_DB).clamp(0.0, 1.0)
}

/// The clean low that the band-pass adds back: a 120 Hz low-pass of the input at this level
/// (ADR 0031). Keeps the fundamental of a bass note, which a band-pass alone removes.
pub const FILTER_CLEAN_LOW_HZ: f32 = 120.0;
pub const FILTER_CLEAN_LOW_LEVEL: f32 = 0.5;

/// The chorus's low cut for a Low Filter setting, in Hz: 500 Hz at Cut down to 20 Hz (flat).
pub fn chorus_low_cut_hz(low_filter: f32) -> f32 {
    500.0 * (20.0f32 / 500.0).powf(low_filter.clamp(0.0, 1.0))
}

/// The amp drive's tone stack (ADR 0016).
pub const DRIVE_CAB_HZ: f32 = 6_000.0;
pub const DRIVE_TREBLE_HZ: f32 = 2_500.0;
pub const DRIVE_PRESENCE_HZ: f32 = 5_000.0;
pub fn drive_bass_hz(bass_low: bool) -> f32 {
    if bass_low { 40.0 } else { 80.0 }
}
pub fn drive_mid_hz(mid_high: bool) -> f32 {
    if mid_high { 1_000.0 } else { 500.0 }
}

/// The amp drive's four tone filters, in order: bass shelf, mid peak, treble shelf, presence.
pub fn drive_tone_stack(sample_rate: f32, s: &DriveSettings) -> [Coeffs; 4] {
    [
        Coeffs::low_shelf(sample_rate, drive_bass_hz(s.bass_low), s.bass_db),
        Coeffs::peaking(sample_rate, drive_mid_hz(s.mid_high), 0.9, s.mid_db),
        Coeffs::high_shelf(sample_rate, DRIVE_TREBLE_HZ, s.treble_db),
        Coeffs::peaking(sample_rate, DRIVE_PRESENCE_HZ, 0.7, s.presence_db),
    ]
}

/// The envelope filter's Q for a Resonance setting.
pub fn filter_q(res: f32) -> f32 {
    0.7 + res * 9.0
}

// ------------------------------------------------------------------- octaver

/// The tracked mode's dead time after a detected upward crossing, as a fraction of the tracked
/// period (ADR 0030).
const OCT_LOCK: f32 = 0.6;
/// The tracked mode's gate opens while the level is above this fraction of its slow peak (-40 dB).
const OCT_GATE_RATIO: f32 = 0.01;
/// The gate's slow peak falls by this factor per sample (about 21 s to 1/e at 48 kHz).
const OCT_PEAK_DECAY: f32 = 0.999_999_0;

/// One octave down by flipping a square wave on every other upward zero crossing of the
/// low-passed note, and two down by flipping a second square on every other flip of the
/// first, each scaled by the note's level. One octave up by full-wave rectifying the note.
/// Monophonic, as an analogue octave pedal is (ADR 0012).
///
/// The flip-flops are tracked (ADR 0030): a crossing that comes within 0.6 of the tracked period
/// of the last accepted one is ignored, so a pick click or a second harmonic doesn't flip the
/// square again, and the octaves down follow the lowest note of a chord. A gate closes them when
/// the note has gone. The old untracked flip was removed in the next major version.
#[derive(Clone, Copy)]
struct OctaveChannel {
    pre: [Biquad; 2],
    level: Biquad,
    post: Biquad,
    post2: Biquad,
    up_pre: Biquad,
    up_post: Biquad,
    positive: bool,
    flip: bool,
    flip2: bool,
    floor: f32,
    /// Samples so far, and the sample of the last crossing seen and of the last one accepted.
    n: u64,
    seen: u64,
    last: u64,
    /// The tracked period in samples, 0 until two crossings have been accepted.
    t_est: f32,
    gate_peak: f32,
    gate_lp: Biquad,
}

impl OctaveChannel {
    /// Whether an upward crossing at the current sample is accepted, and if so updates the
    /// period estimate. A note that has stopped for more than two periods starts
    /// the tracker again.
    fn accept_crossing(&mut self) -> bool {
        let since_seen = (self.n - self.seen) as f32;
        self.seen = self.n;
        if self.t_est > 0.0 && (self.n - self.last) as f32 > 2.0 * self.t_est {
            self.t_est = 0.0;
        }
        let blocked = self.t_est > 0.0 && since_seen < OCT_LOCK * self.t_est;
        if blocked {
            return false;
        }
        if self.last > 0 {
            let p = (self.n - self.last) as f32;
            self.t_est = if self.t_est == 0.0 { p } else { 0.8 * self.t_est + 0.2 * p };
        }
        self.last = self.n;
        true
    }

    /// 1 while the level is above the gate's threshold, smoothed, else 0.
    fn gate(&mut self, level: f32) -> f32 {
        self.gate_peak = level.max(self.gate_peak * OCT_PEAK_DECAY);
        let target = if level > OCT_GATE_RATIO * self.gate_peak { 1.0 } else { 0.0 };
        self.gate_lp.process(target)
    }
}

struct Octaver {
    fade: Fade,
    channels: [OctaveChannel; MAX_CHANNELS],
    sub: f32,
    dry: f32,
    up: f32,
    sub2: f32,
}

impl Octaver {
    fn new(sr: f32) -> Self {
        let pre = Biquad::new(Coeffs::lowpass(sr, 260.0, 0.707));
        let channel = OctaveChannel {
            pre: [pre, pre],
            level: Biquad::new(Coeffs::lowpass(sr, 60.0, 0.707)),
            post: Biquad::new(Coeffs::lowpass(sr, 140.0, 0.707)),
            post2: Biquad::new(Coeffs::lowpass(sr, 90.0, 0.707)),
            up_pre: Biquad::new(Coeffs::lowpass(sr, 1_500.0, 0.707)),
            up_post: Biquad::new(Coeffs::highpass(sr, 50.0, 0.707)),
            positive: false,
            flip: false,
            flip2: false,
            floor: 0.0,
            n: 0,
            seen: 0,
            last: 0,
            t_est: 0.0,
            gate_peak: 0.0,
            gate_lp: Biquad::new(Coeffs::lowpass(sr, 20.0, 0.707)),
        };
        Self { fade: Fade::new(false, sr), channels: [channel; MAX_CHANNELS], sub: 0.7, dry: 1.0, up: 0.0, sub2: 0.0 }
    }

    fn set(&mut self, s: &OctSettings) {
        self.fade.set(s.on);
        self.sub = s.sub;
        self.dry = s.dry;
        self.up = s.up;
        self.sub2 = s.sub2;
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
            c.n += 1;
            let rise = if !c.positive && low > h {
                c.positive = true;
                c.accept_crossing()
            } else {
                if c.positive && low < -h {
                    c.positive = false;
                }
                false
            };
            if rise {
                c.flip = !c.flip;
                if c.flip {
                    c.flip2 = !c.flip2;
                }
            }
            // The rectified level, smoothed, is about 0.64 of the peak of a sine.
            let level = c.level.process(low.abs()) * 2.2;
            let gate = c.gate(level);
            let square = if c.flip { 1.0 } else { -1.0 };
            let sub = c.post.process(square * level) * self.sub * 2.0 * gate;
            let square2 = if c.flip2 { 1.0 } else { -1.0 };
            let sub2 = c.post2.process(square2 * level) * self.sub2 * 2.0 * gate;
            // |x| doubles the frequency; the high-pass takes off the DC it leaves.
            let up = c.up_post.process(c.up_pre.process(*x).abs()) * self.up * 2.0;
            let wet = *x * self.dry + sub + sub2 + up;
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
            c.post2.reset();
            c.up_pre.reset();
            c.up_post.reset();
            c.gate_lp.reset();
            c.positive = false;
            c.flip = false;
            c.flip2 = false;
            c.floor = 0.0;
            c.n = 0;
            c.seen = 0;
            c.last = 0;
            c.t_est = 0.0;
            c.gate_peak = 0.0;
        }
    }
}

// ------------------------------------------------------------------ overdrive

/// An amp-style drive: gain into a soft clipper, a fixed speaker-like low-pass, then bass, mid,
/// treble and presence, with clean bass blended beside it (ADR 0016).
#[derive(Clone, Copy)]
struct DriveChannel {
    pre: Biquad,
    /// The Tight shelves: a cut before the clipper and its matching boost after.
    tight_pre: Biquad,
    tight_post: Biquad,
    cab: Biquad,
    tone: [Biquad; 4],
    /// Oversamples the clipper at 2x with ADAA (ADR 0053), so the wet path is `OVERSAMPLE_LATENCY` late.
    os: Oversampler,
    /// The dry path, delayed to line up with the wet one for the blend.
    dry: Aligned,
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
        let c = DriveChannel {
            pre: Biquad::new(Coeffs::highpass(sr, 30.0, 0.707)),
            tight_pre: Biquad::new(Coeffs::PASS),
            tight_post: Biquad::new(Coeffs::PASS),
            cab: Biquad::new(Coeffs::lowpass(sr, DRIVE_CAB_HZ, 0.707)),
            tone: [Biquad::new(Coeffs::PASS); 4],
            os: Oversampler::new(),
            dry: Aligned::default(),
        };
        Self { fade: Fade::new(false, sr), channels: [c; MAX_CHANNELS], gain: 4.0, blend: 0.0, level: 1.0 }
    }

    fn set(&mut self, sr: f32, s: &DriveSettings) {
        self.fade.set(s.on);
        self.gain = drive_gain(s.drive);
        self.blend = s.blend;
        self.level = db_to_gain(s.level_db + DRIVE_TIGHT_MAKEUP_DB * s.tight) * 0.7;
        // At Tight 0 both shelves are exact pass-throughs, so the drive is what it was.
        let (pre, post) = if s.tight > 0.0 {
            let db = DRIVE_TIGHT_DB * s.tight;
            (Coeffs::low_shelf(sr, DRIVE_TIGHT_HZ, -db), Coeffs::low_shelf(sr, DRIVE_TIGHT_HZ, db))
        } else {
            (Coeffs::PASS, Coeffs::PASS)
        };
        let stack = drive_tone_stack(sr, s);
        for c in &mut self.channels {
            c.tight_pre.set(pre);
            c.tight_post.set(post);
            for (b, coeffs) in c.tone.iter_mut().zip(stack) {
                b.set(coeffs);
            }
        }
    }

    fn process(&mut self, frame: &mut Frame, n: usize) {
        let fade = self.fade.next();
        if fade == 0.0 {
            return;
        }
        for (x, c) in frame[..n].iter_mut().zip(&mut self.channels) {
            // The bias in the curve leaves DC; the high-pass removes it.
            let driven = c.tight_pre.process(*x) * self.gain;
            let clipped = c.os.process(driven, drive_curve, drive_antiderivative);
            let hot = c.tight_post.process(c.cab.process(c.pre.process(clipped)));
            let toned = c.tone.iter_mut().fold(hot, |v, b| b.process(v));
            let wet = toned * self.level + c.dry.process(*x) * self.blend;
            *x += (wet - *x) * fade;
        }
    }

    fn reset(&mut self) {
        for c in &mut self.channels {
            c.pre.reset();
            c.tight_pre.reset();
            c.tight_post.reset();
            c.cab.reset();
            c.os.reset();
            c.dry.reset();
            for b in &mut c.tone {
                b.reset();
            }
        }
    }
}

// ------------------------------------------------------------ envelope filter

struct EnvelopeFilter {
    fade: Fade,
    sr: f32,
    filters: [Svf; MAX_CHANNELS],
    /// The clean-low blend's low-pass, per channel.
    lows: [Biquad; MAX_CHANNELS],
    env: f32,
    attack: f32,
    release: f32,
    sens: f32,
    q: f32,
    down: bool,
    dry: f32,
    fx: f32,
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
            lows: [Biquad::new(Coeffs::lowpass(sr, FILTER_CLEAN_LOW_HZ, 0.707)); MAX_CHANNELS],
            env: 0.0,
            attack: one_pole(sr, 0.004),
            release: one_pole(sr, 0.12),
            sens: 0.5,
            q: 2.0,
            down: false,
            dry: 0.0,
            fx: 1.0,
            cutoff: FILTER_MIN_HZ,
        }
    }

    fn set(&mut self, s: &FilterSettings) {
        self.fade.set(s.on);
        self.sens = s.sens;
        self.q = filter_q(s.res);
        self.down = s.down;
        self.dry = s.dry;
        self.fx = s.fx;
        self.release = one_pole(self.sr, s.decay_ms * 0.001);
    }

    fn process(&mut self, frame: &mut Frame, n: usize) {
        let fade = self.fade.next();
        if fade == 0.0 {
            return;
        }
        let peak = frame[..n].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let coeff = if peak > self.env { self.attack } else { self.release };
        self.env = flush(self.env + coeff * (peak - self.env));
        let mut e = filter_open(20.0 * self.env.max(1e-6).log10(), self.sens);
        if self.down {
            e = 1.0 - e;
        }
        self.cutoff = FILTER_MIN_HZ * (FILTER_MAX_HZ / FILTER_MIN_HZ).powf(e);
        for ((x, f), low) in frame[..n].iter_mut().zip(&mut self.filters).zip(&mut self.lows) {
            let clean = low.process(*x);
            // The band-pass peaks at unity. The clean low is part of the wet path, so FX off and
            // Dry up is the bass unchanged.
            let wet = f.bandpass(*x, self.sr, self.cutoff, self.q) + clean * FILTER_CLEAN_LOW_LEVEL;
            let out = *x * self.dry + wet * self.fx;
            *x += (out - *x) * fade;
        }
    }

    fn reset(&mut self) {
        for f in &mut self.filters {
            f.reset();
        }
        for l in &mut self.lows {
            l.reset();
        }
        self.env = 0.0;
    }
}

// --------------------------------------------------------------------- chorus

struct Chorus {
    fade: Fade,
    sr: f32,
    /// The bucket-brigade delay line of each channel (ADR 0041).
    brigade: [BucketBrigade; MAX_CHANNELS],
    /// The Low Filter: a 4th-order high-pass (two stages) on the wet, so the lows stay dry and mono.
    highpass: [[Biquad; 2]; MAX_CHANNELS],
    phase: f32,
    rate_hz: f32,
    depth_ms: f32,
    mix: f32,
}

/// Each channel's centre delay in ms: 12 ms left and 16 ms right, so the two channels' combs
/// don't line up and the mono sum comb-filters less (ADR 0041).
pub const CHORUS_CENTRE_MS: [f32; MAX_CHANNELS] = [12.0, 16.0];
pub const CHORUS_MAX_DEPTH_MS: f32 = 6.0;

impl Chorus {
    fn new(sr: f32) -> Self {
        let hp = Biquad::new(Coeffs::highpass(sr, 180.0, 0.707));
        Self {
            fade: Fade::new(false, sr),
            sr,
            brigade: std::array::from_fn(|_| BucketBrigade::new(sr)),
            highpass: [[hp; 2]; MAX_CHANNELS],
            phase: 0.0,
            rate_hz: 0.8,
            depth_ms: 3.0,
            mix: 0.4,
        }
    }

    fn set(&mut self, s: &ChorusSettings) {
        self.fade.set(s.on);
        let low_cut = Coeffs::highpass(self.sr, chorus_low_cut_hz(s.low_filter), 0.707);
        for stages in &mut self.highpass {
            for h in stages {
                h.set(low_cut);
            }
        }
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
            let delay_ms = CHORUS_CENTRE_MS[c] + self.depth_ms * (phase * TAU).sin();
            let delayed = self.brigade[c].process(*x, delay_ms);
            let [h1, h2] = &mut self.highpass[c];
            let wet = h2.process(h1.process(delayed));
            let out = *x + wet * self.mix;
            *x += (out - *x) * fade;
        }
    }

    fn reset(&mut self) {
        for b in &mut self.brigade {
            b.reset();
        }
        for h in self.highpass.iter_mut().flatten() {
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
    /// The low cut in the loop (ADR 0042): a high-pass, only when `low_cut_on`.
    low_cut: [Biquad; MAX_CHANNELS],
    low_cut_on: bool,
    low_cut_hz: f32,
    /// The bucket-brigade's band limit on the input and output of the loop (ADR 0042).
    bbd: bool,
    bbd_in: [Biquad; MAX_CHANNELS],
    bbd_out: [Biquad; MAX_CHANNELS],
    bbd_hold: [f32; MAX_CHANNELS],
    /// Samples the brigade takes per sample of audio, and its phase, which both channels share.
    bbd_rate: f32,
    bbd_phase: f32,
    /// The tape transport's wow and flutter on the delay time (ADR 0025).
    wobble: TapeWobble,
    wobble_scale: f32,
    /// The sine on the delay time: depth in samples and the phase step per sample.
    mod_depth: f32,
    mod_step: f32,
    mod_phase: f32,
    /// The ducker follows the dry level, and turns the repeats down (ADR 0042).
    duck: bool,
    duck_depth: f32,
    duck_attack: f32,
    duck_release: f32,
    duck_env: f32,
    /// The host's tempo, when it sends one (sync takes the time from it).
    tempo: Option<f32>,
    sync: bool,
    sync_beats: f32,
    /// The Time knob, in ms (used when sync is off, or the host sends no tempo).
    time_ms: f32,
    /// The delay in samples, gliding to its target so turning Time doesn't click. In f64: at two
    /// seconds an f32 glide stalls about ten samples short, since its steps are below the ulp.
    current: f64,
    target: f64,
    glide: f64,
    feedback: f32,
    mix: f32,
    /// The tail after the footswitch goes off (ADR 0062), and whether a switch-off starts one.
    trail: Trail,
    trails: bool,
    /// Set while the pedal is off the chain (moved out): it trails out and doesn't take the footswitch.
    out: bool,
}

pub const MAX_DELAY_MS: f32 = 2000.0;
/// The ducker's threshold on the dry level: the repeats are fully ducked at this peak (ADR 0042).
const DUCK_THRESHOLD: f32 = 0.1;
/// The brigade's stages, as in the chorus (ADR 0042). The band limit follows its clock.
const BBD_STAGES: f32 = 4096.0;

/// The band limit of the brigade: a fifth of its clock's Nyquist, capped at the chorus's
/// `BBD_TONE_HZ`, so a long delay (a slow clock) is darker.
fn bbd_band_hz(time_ms: f32) -> f32 {
    let clock = BBD_STAGES / (time_ms * 0.001);
    (0.45 * clock).min(BBD_TONE_HZ)
}

impl Delay {
    fn new(sr: f32) -> Self {
        let damp = Biquad::new(Coeffs::lowpass(sr, 3500.0, 0.707));
        let low = Biquad::new(Coeffs::highpass(sr, DELAY_LOW_CUT_DEFAULT_HZ, 0.707));
        let band = Biquad::new(Coeffs::lowpass(sr, bbd_band_hz(380.0), 0.707));
        Self {
            fade: Fade::new(false, sr),
            sr,
            // Room for the longest time plus the wobble and the modulation, so a read never clamps.
            lines: std::array::from_fn(|_| DelayLine::new(((MAX_DELAY_MS + 20.0) * 0.001 * sr) as usize + 4)),
            damping: [damp; MAX_CHANNELS],
            low_cut: [low; MAX_CHANNELS],
            low_cut_on: true,
            low_cut_hz: DELAY_LOW_CUT_DEFAULT_HZ,
            bbd: false,
            bbd_in: [band; MAX_CHANNELS],
            bbd_out: [band; MAX_CHANNELS],
            bbd_hold: [0.0; MAX_CHANNELS],
            bbd_rate: 1.0,
            bbd_phase: 0.0,
            wobble: TapeWobble::default(),
            wobble_scale: 1.0,
            mod_depth: 0.0,
            mod_step: 0.0,
            mod_phase: 0.0,
            duck: false,
            duck_depth: 0.6,
            duck_attack: one_pole(sr, 0.005),
            duck_release: one_pole(sr, 0.3),
            duck_env: 0.0,
            tempo: None,
            sync: false,
            sync_beats: 0.75,
            time_ms: 380.0,
            current: 0.38 * sr as f64,
            target: 0.38 * sr as f64,
            glide: one_pole(sr, 0.05) as f64,
            feedback: 0.3,
            mix: 0.25,
            trail: Trail::default(),
            trails: true,
            out: false,
        }
    }

    /// The controls for the next block. Coefficients change in place, so a moving knob doesn't
    /// click, and nothing here allocates.
    fn set(&mut self, s: &DelaySettings, tempo: Option<f32>) {
        let on = s.on && !self.out;
        // A switch-off with trails on starts the tail (ADR 0062): the pedal keeps running.
        if self.fade.wants_on() && !on && s.trails {
            self.trail.start();
        }
        self.fade.set(on);
        self.trails = s.trails;
        self.tempo = tempo;
        self.time_ms = s.time_ms.clamp(1.0, MAX_DELAY_MS);
        self.sync = s.sync;
        self.sync_beats = s.sync_beats;
        let ms = match tempo {
            Some(bpm) if s.sync && bpm > 0.0 => (60_000.0 / bpm * s.sync_beats).clamp(1.0, MAX_DELAY_MS),
            _ => self.time_ms,
        };
        self.target = (ms * 0.001 * self.sr) as f64;
        self.feedback = s.feedback.clamp(0.0, 0.95);
        self.mix = s.mix;
        self.wobble_scale = s.wobble.clamp(0.0, 2.0);
        self.mod_depth = s.mod_ms.clamp(0.0, 2.0) * 0.001 * self.sr;
        self.mod_step = s.mod_hz.clamp(0.0, 10.0) / self.sr;

        let hz = s.low_cut_hz.clamp(20.0, 150.0);
        self.low_cut_on = hz > 20.0;
        if self.low_cut_on && hz != self.low_cut_hz {
            let c = Coeffs::highpass(self.sr, hz, 0.707);
            for f in &mut self.low_cut {
                f.set(c);
            }
        }
        self.low_cut_hz = hz;

        self.bbd = s.bbd;
        if self.bbd {
            let band = bbd_band_hz(ms);
            let c = Coeffs::lowpass(self.sr, band, 0.707);
            for f in self.bbd_in.iter_mut().chain(self.bbd_out.iter_mut()) {
                f.set(c);
            }
            // Transfer rate over the sample rate: stages per delay sample, at most one per sample.
            self.bbd_rate = (BBD_STAGES / (self.target.max(1.0) as f32)).min(1.0);
        }

        self.duck = s.duck;
        self.duck_depth = s.duck_depth.clamp(0.0, 1.0);
        self.duck_release = one_pole(self.sr, s.duck_release_s);
    }

    fn process(&mut self, frame: &mut Frame, n: usize) {
        // The footswitch's fade feeds the input, so the repeats die out with it, while a tail
        // keeps the wet at full level until it parks (ADR 0062).
        let send = self.fade.next();
        if self.fade.wants_on() && send == 1.0 {
            self.trail.stop();
        }
        if send == 0.0 && !self.trail.active {
            return;
        }
        let wet_level = if self.trail.active { 1.0 } else { send };
        let mut level = 0.0f32;
        self.current += (self.target - self.current) * self.glide;
        // The transport wobbles once per sample, for both channels, and so does the modulation.
        let wobble = self.wobble.next(self.sr) * self.wobble_scale;
        self.mod_phase = (self.mod_phase + self.mod_step).fract();
        let delay = self.current as f32 * (1.0 + wobble) + self.mod_depth * (TAU * self.mod_phase).sin();

        // The ducker follows the loudest channel of the dry input.
        let mut gain = 1.0;
        if self.duck {
            let level = frame[..n].iter().fold(0f32, |m, v| m.max(v.abs()));
            let k = if level > self.duck_env { self.duck_attack } else { self.duck_release };
            self.duck_env += (level - self.duck_env) * k;
            gain = 1.0 - self.duck_depth * (self.duck_env / DUCK_THRESHOLD).min(1.0);
        }

        // The brigade's clock: one step per sample of audio, shared by both channels.
        let clock = if self.bbd {
            self.bbd_phase += self.bbd_rate;
            if self.bbd_phase >= 1.0 {
                self.bbd_phase -= 1.0;
                true
            } else {
                false
            }
        } else {
            false
        };

        for (c, x) in frame[..n].iter_mut().enumerate() {
            let line = &mut self.lines[c];
            let mut echo = line.read(delay);
            if self.bbd {
                echo = self.bbd_out[c].process(echo);
            }
            let mut fb = self.damping[c].process(echo);
            if self.low_cut_on {
                fb = self.low_cut[c].process(fb);
            }
            // The tape loop rounds off the loud repeats; quiet ones pass at unity.
            let mut write = *x * send + tape_saturate(fb * self.feedback);
            if self.bbd {
                let aa = self.bbd_in[c].process(write);
                if clock {
                    self.bbd_hold[c] = aa;
                }
                write = self.bbd_hold[c];
            }
            line.push(write);
            let wet = echo * self.mix * gain;
            level = level.max(wet.abs());
            *x += wet * wet_level;
        }
        if self.trail.active && !self.fade.wants_on() {
            self.trail.step(level, self.sr);
        }
    }

    fn reset(&mut self) {
        for l in &mut self.lines {
            l.reset();
        }
        for d in self.damping.iter_mut().chain(self.low_cut.iter_mut()).chain(self.bbd_in.iter_mut()).chain(self.bbd_out.iter_mut()) {
            d.reset();
        }
        self.bbd_hold = [0.0; MAX_CHANNELS];
        self.bbd_phase = 0.0;
        self.duck_env = 0.0;
        self.mod_phase = 0.0;
        self.wobble.reset();
        self.trail.stop();
    }

    /// Off, and with no tail left to ring out: the board can bypass it (ADR 0062).
    fn idle(&self) -> bool {
        self.fade.off() && !self.trail.active
    }

    /// Moved off the chain: a pedal that was on trails out, as if switched off.
    fn leave(&mut self) {
        if self.fade.wants_on() && self.trails {
            self.trail.start();
        }
        self.out = true;
        self.fade.set(false);
    }

    fn join(&mut self) {
        self.out = false;
    }
}

// ------------------------------------------------------------------------- EQ

/// A seven-band graphic EQ with its centres at the frequencies that matter on a bass (ADR 0010,
/// moved to these centres by ADR 0043).
pub const EQ_BANDS: usize = 7;
pub const EQ_BANDS_HZ: [f32; EQ_BANDS] = [40.0, 100.0, 250.0, 630.0, 1_600.0, 4_000.0, 10_000.0];
pub const EQ_RANGE_DB: f32 = 15.0;
/// Every band has the same width, a bit over an octave at the half-gain points.
pub const EQ_Q: f32 = 1.4;
/// The most a band's filter is driven to when the pre-warp solves for the sliders (ADR 0043).
/// The sliders stay at ±15 dB; the filters need more to make the summed response land on them.
pub const EQ_PREWARP_LIMIT_DB: f32 = 2.0 * EQ_RANGE_DB;
const EQ_PREWARP_SWEEPS: usize = 24;

/// The filter for band `i` at `gain_db`.
pub fn eq_band(sample_rate: f32, i: usize, gain_db: f32) -> Coeffs {
    Coeffs::peaking(sample_rate, EQ_BANDS_HZ[i], EQ_Q, gain_db)
}

/// The gain each band's filter runs at, for the slider gains `sliders` (ADR 0043). The bands
/// overlap, so a slider alone would read less or more than it says at its own centre; this
/// solves (Gauss-Seidel) for the filter gains that make the summed response at each centre
/// equal its slider. The editor draws the same response, from the same gains.
pub fn eq_prewarp(sample_rate: f32, sliders: &[f32; EQ_BANDS]) -> [f32; EQ_BANDS] {
    let mut gains = *sliders;
    let mut coeffs: [Coeffs; EQ_BANDS] = std::array::from_fn(|i| eq_band(sample_rate, i, gains[i]));
    for _ in 0..EQ_PREWARP_SWEEPS {
        let mut worst = 0.0f32;
        for i in 0..EQ_BANDS {
            let at: f32 = coeffs.iter().map(|c| c.magnitude_db(sample_rate, EQ_BANDS_HZ[i])).sum();
            let err = sliders[i] - at;
            worst = worst.max(err.abs());
            gains[i] = (gains[i] + err).clamp(-EQ_PREWARP_LIMIT_DB, EQ_PREWARP_LIMIT_DB);
            coeffs[i] = eq_band(sample_rate, i, gains[i]);
        }
        if worst < 0.01 {
            break;
        }
    }
    gains
}

struct Eq {
    fade: Fade,
    bands: [[Biquad; EQ_BANDS]; MAX_CHANNELS],
    level: f32,
    /// The rate and slider gains the filters were last set for. The pre-warp is solved only when
    /// one of them moves, not every block.
    set_for: Option<(f32, [f32; EQ_BANDS])>,
}

impl Eq {
    fn new(sr: f32) -> Self {
        Self {
            fade: Fade::new(false, sr),
            bands: [[Biquad::new(Coeffs::PASS); EQ_BANDS]; MAX_CHANNELS],
            level: 1.0,
            set_for: None,
        }
    }

    fn set(&mut self, sr: f32, s: &EqSettings) {
        self.fade.set(s.on);
        self.level = db_to_gain(s.level_db);
        if self.set_for == Some((sr, s.bands_db)) {
            return;
        }
        self.set_for = Some((sr, s.bands_db));
        let gains = eq_prewarp(sr, &s.bands_db);
        let coeffs: [Coeffs; EQ_BANDS] = std::array::from_fn(|i| eq_band(sr, i, gains[i]));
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
            let y = bands.iter_mut().fold(*x, |v, b| b.process(v)) * self.level;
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

// ------------------------------------------------------------ split and merge

/// The Split pedal's controls (ADR 0019).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplitSettings {
    pub on: bool,
    /// Crossover: lows to path A, highs to path B. Otherwise both paths get the whole signal.
    pub crossover: bool,
    pub freq_hz: f32,
}

/// The Merge pedal's controls (ADR 0019).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MergeSettings {
    pub on: bool,
    pub level_a_db: f32,
    pub level_b_db: f32,
    /// Balance, -1 (left) to 1 (right). A mono bass ignores it.
    pub pan_a: f32,
    pub pan_b: f32,
    pub flip_b: bool,
}

/// The butterworth stages that make a fourth-order Linkwitz-Riley crossover.
const LR_Q: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// The crossover's range, in Hz.
pub const SPLIT_MIN_HZ: f32 = 50.0;
pub const SPLIT_MAX_HZ: f32 = 400.0;

/// Splits the signal into two paths. Both crossover bands are always run, so switching mode
/// doesn't start from stale filter memory.
struct Splitter {
    crossover: bool,
    lo: [[Biquad; 2]; MAX_CHANNELS],
    hi: [[Biquad; 2]; MAX_CHANNELS],
}

impl Splitter {
    fn new() -> Self {
        Self { crossover: true, lo: [[Biquad::new(Coeffs::PASS); 2]; MAX_CHANNELS], hi: [[Biquad::new(Coeffs::PASS); 2]; MAX_CHANNELS] }
    }

    fn set(&mut self, sr: f32, s: &SplitSettings) {
        self.crossover = s.crossover;
        let lo = Coeffs::lowpass(sr, s.freq_hz, LR_Q);
        let hi = Coeffs::highpass(sr, s.freq_hz, LR_Q);
        for c in 0..MAX_CHANNELS {
            for b in &mut self.lo[c] {
                b.set(lo);
            }
            for b in &mut self.hi[c] {
                b.set(hi);
            }
        }
    }

    /// Fills `a` and `b` from `x`. The two crossover bands add back up flat in magnitude (an
    /// allpass), and each mode is half level per path in `Both`, so an unprocessed split and
    /// merge at 0 dB come back as the input.
    fn split(&mut self, x: &Frame, n: usize, a: &mut Frame, b: &mut Frame) {
        for c in 0..n {
            let lo = self.lo[c].iter_mut().fold(x[c], |v, f| f.process(v));
            let hi = self.hi[c].iter_mut().fold(x[c], |v, f| f.process(v));
            if self.crossover {
                a[c] = lo;
                b[c] = hi;
            } else {
                a[c] = x[c] * 0.5;
                b[c] = x[c] * 0.5;
            }
        }
    }

    fn reset(&mut self) {
        for c in 0..MAX_CHANNELS {
            for b in self.lo[c].iter_mut().chain(self.hi[c].iter_mut()) {
                b.reset();
            }
        }
    }
}

/// The gain on one channel of a path for its balance: unity at centre, the far side of the
/// other channel is turned down.
fn balance(pan: f32, channel: usize) -> f32 {
    if channel == 0 {
        (1.0 - pan).min(1.0)
    } else {
        (1.0 + pan).min(1.0)
    }
}

/// Joins the two paths. Its footswitch fades the controls in and out, so off is a plain sum.
struct Merger {
    fade: Fade,
    /// Each path's level, with the sign of B's phase flip.
    level: [f32; 2],
    pan: [f32; 2],
}

impl Merger {
    fn new(sr: f32) -> Self {
        Self { fade: Fade::new(false, sr), level: [1.0, 1.0], pan: [0.0, 0.0] }
    }

    fn set(&mut self, s: &MergeSettings) {
        self.fade.set(s.on);
        self.level = [db_to_gain(s.level_a_db), db_to_gain(s.level_b_db) * if s.flip_b { -1.0 } else { 1.0 }];
        self.pan = [s.pan_a, s.pan_b];
    }

    fn merge(&mut self, a: &Frame, b: &Frame, n: usize, out: &mut Frame) {
        let f = self.fade.next();
        for c in 0..n {
            let gain = |path: usize| {
                let pan = if n == 2 { balance(self.pan[path], c) } else { 1.0 };
                let target = self.level[path] * pan;
                1.0 + (target - 1.0) * f
            };
            out[c] = a[c] * gain(0) + b[c] * gain(1);
        }
    }
}

// ---------------------------------------------------------------------- board

/// What the editor shows about the pedals' insides.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Readout {
    /// The gain auto gain is applying, in dB.
    pub auto_gain_db: f32,
    pub comp_reduction_db: f32,
    /// The multiband compressor's gain reduction for its low band and high band, in dB (ADR 0056).
    pub multiband_reduction_db: [f32; 2],
    pub filter_cutoff_hz: f32,
    /// The tuner's note in Hz, or 0 with none.
    pub tuner_hz: f32,
    /// The stretch fit's note in Hz (ADR 0049), or 0 until a note has held for 0.4 s.
    pub tuner_fit_hz: f32,
    /// The A4 the tuner measures against, in Hz.
    pub tuner_reference_hz: f32,
    pub synth_hz: f32,
    pub gate_open: bool,
    pub gate_level_db: f32,
    pub freeze_holding: bool,
    /// Where each modulation effect's LFO is, 0 to 1.
    pub phaser_phase: f32,
    pub flanger_phase: f32,
    pub tremolo_phase: f32,
    /// The output's level before the A/B trim, in dB: a 400 ms average of the audible output (ADR 0066).
    pub level_db: f32,
}

/// A power ratio in dB, as a mean-square level.
fn db_to_power(db: f32) -> f32 {
    10f32.powf(db / 10.0)
}

/// What the board runs: the order and paths, and whether the Split is on (ADR 0019). A change
/// to any of them fades through silence.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Setup {
    layout: Layout,
    split: bool,
    crossover: bool,
}

pub struct Board {
    sample_rate: f32,
    input: f32,
    output: f32,
    /// The host's tempo in BPM, when it sends one (the delay's sync takes it).
    tempo: Option<f32>,
    comp: Compressor,
    oct: Octaver,
    drive: Overdrive,
    filter: EnvelopeFilter,
    chorus: Chorus,
    delay: Delay,
    eq: Eq,
    tuner: Tuner,
    synth: Synth,
    fuzz: Fuzz,
    gate: Gate,
    phaser: Phaser,
    flanger: Flanger,
    tremolo: Tremolo,
    reverb: Reverb,
    wah: Wah,
    freeze: Freeze,
    bitcrusher: Bitcrusher,
    pitch: PitchShifter,
    overdrive: BassOverdrive,
    multiband: Multiband,
    di: DiPreamp,
    splitter: Splitter,
    merger: Merger,
    nam: NamPedal,
    cab: CabPedal,
    /// The NAM and Cab pedals' engines, shared with the loader (ADR 0021).
    engines: Arc<Engines>,
    auto: AutoGain,
    /// The Output column's listening tools, after the board and before auto gain (ADR 0064, ADR 0065).
    tools: OutputTools,
    /// Delays the other path by the NAM pedal's latency when it's on one path (ADR 0019, 0021).
    compensate: [DelayLine; MAX_CHANNELS],
    /// What's running, and what to change to (ADR 0013).
    active: Setup,
    next: Setup,
    /// The output's gain while the board changes: it fades out, the change is made, and it
    /// fades back in, so moving a pedal doesn't click. 1 otherwise.
    swap_gain: f32,
    swap_step: f32,
    /// The level the A/B match trims the output to, in dB (ADR 0066), set by the editor. 0 is no trim.
    match_db: f32,
    /// The trim as applied: it follows `match_db` over about `MATCH_MS`, so a switch doesn't step.
    match_gain: f32,
    match_coef: f32,
    /// The output's level before the trim: a 400 ms average, taken only while the output is
    /// audible (its fast envelope is above `LEVEL_GATE_DB`), and not during a swap's fade.
    level_power: f32,
    level_envelope: f32,
    level_coef: f32,
    envelope_coef: f32,
}

/// How long the output takes to fade out, and back in, when the board changes.
pub const SWAP_FADE_MS: f32 = 5.0;
/// How long the A/B match's trim takes to reach a new level (ADR 0066).
pub const MATCH_MS: f32 = 250.0;
/// The window the output level is averaged over, in ms, and the level below which it isn't.
const LEVEL_MS: f32 = 400.0;
const LEVEL_GATE_DB: f32 = -40.0;
/// The trim the editor may ask for, in dB either way.
pub const MATCH_LIMIT_DB: f32 = 24.0;
/// The pedals whose tails ring out after they're switched off (ADR 0062).
const TRAILING: [Pedal; 2] = [Pedal::Delay, Pedal::Reverb];

impl Board {
    pub fn new(sample_rate: f32) -> Self {
        Self::with_engines(sample_rate, Arc::new(Engines::default()))
    }

    /// A board that plays the engines `engines` receives, from the plugin's loader.
    pub fn with_engines(sample_rate: f32, engines: Arc<Engines>) -> Self {
        let setup = Setup { layout: Layout::default(), split: false, crossover: true };
        let mut board = Self {
            sample_rate,
            input: 1.0,
            output: 1.0,
            tempo: None,
            comp: Compressor::new(sample_rate),
            oct: Octaver::new(sample_rate),
            drive: Overdrive::new(sample_rate),
            filter: EnvelopeFilter::new(sample_rate),
            chorus: Chorus::new(sample_rate),
            delay: Delay::new(sample_rate),
            eq: Eq::new(sample_rate),
            tuner: Tuner::new(sample_rate),
            synth: Synth::new(sample_rate),
            fuzz: Fuzz::new(sample_rate),
            gate: Gate::new(sample_rate),
            phaser: Phaser::new(sample_rate),
            flanger: Flanger::new(sample_rate),
            tremolo: Tremolo::new(sample_rate),
            reverb: Reverb::new(sample_rate),
            wah: Wah::new(sample_rate),
            freeze: Freeze::new(sample_rate),
            bitcrusher: Bitcrusher::new(sample_rate),
            pitch: PitchShifter::new(sample_rate),
            overdrive: BassOverdrive::new(sample_rate),
            multiband: Multiband::new(sample_rate),
            di: DiPreamp::new(sample_rate),
            splitter: Splitter::new(),
            merger: Merger::new(sample_rate),
            nam: NamPedal::new(sample_rate),
            cab: CabPedal::new(sample_rate),
            engines,
            compensate: std::array::from_fn(|_| DelayLine::new(MAX_LATENCY.max(2 * (sample_rate / 25.0).ceil() as usize) + 4)),
            auto: AutoGain::new(sample_rate),
            tools: OutputTools::new(sample_rate),
            active: setup,
            next: setup,
            swap_gain: 1.0,
            swap_step: 1.0 / (SWAP_FADE_MS * 0.001 * sample_rate),
            match_db: 0.0,
            match_gain: 1.0,
            match_coef: 1.0 - (-1.0 / (MATCH_MS * 0.001 * sample_rate)).exp(),
            level_power: 0.0,
            level_envelope: 0.0,
            level_coef: 1.0 - (-1.0 / (LEVEL_MS * 0.001 * sample_rate)).exp(),
            envelope_coef: 1.0 - (-1.0 / (0.05 * sample_rate)).exp(),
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
        self.tuner.reset();
        self.synth.reset();
        self.fuzz.reset();
        self.gate.reset();
        self.phaser.reset();
        self.flanger.reset();
        self.tremolo.reset();
        self.reverb.reset();
        self.wah.reset();
        self.freeze.reset();
        self.bitcrusher.reset();
        self.pitch.reset();
        self.overdrive.reset();
        self.multiband.reset();
        self.di.reset();
        self.splitter.reset();
        self.nam.reset();
        self.cab.reset();
        self.auto.reset();
        self.tools.reset();
        for l in &mut self.compensate {
            l.reset();
        }
    }

    pub fn engines(&self) -> &Arc<Engines> {
        &self.engines
    }

    /// The delay the board adds, for the host to compensate: the NAM pedal's when its model is
    /// resampled, and the overdrive's and fuzz's oversampling while they're on (ADR 0021,
    /// ADR 0053). A split adds the longer of its two paths, since `join` delays the shorter.
    pub fn latency(&self) -> usize {
        self.layout_latency(&self.active.layout, self.active.split)
    }

    /// One pedal's delay: the NAM pedal's while it's on the board, the oversampler's while the
    /// overdrive or fuzz is on (fully off they are a bit-exact bypass, with no delay).
    fn pedal_latency(&self, pedal: Pedal) -> usize {
        match pedal {
            Pedal::Nam => self.nam.latency(),
            // The drive's and fuzz's oversamplers delay their wet path by 3 samples (0.06 ms),
            // lined up with their own dry path; that's not reported, so switching them never
            // changes the latency the host is told (ADR 0078).
            // The pitch shifter's two periods count whether it's on or off: off, it delays by
            // the same amount, so the latency only changes with the board (ADR 0057, ADR 0078).
            Pedal::Pitch => self.pitch.latency(),
            _ => 0,
        }
    }

    /// The latency of a layout, as `run_paths` runs it: pedals in a row add up, and between a
    /// Split and its Merge the two paths run side by side, so the longer one counts.
    fn layout_latency(&self, layout: &Layout, split: bool) -> usize {
        let mut main = 0;
        let mut paths = [0usize; 2];
        // 0 before the Split, 1 on the paths, 2 after the Merge.
        let mut stage = 0;
        for (slot, &pedal) in layout.order.iter().enumerate() {
            match (pedal, stage) {
                (Pedal::Split, 0) if split => stage = 1,
                (Pedal::Merge, 1) => {
                    main += paths[0].max(paths[1]);
                    paths = [0; 2];
                    stage = 2;
                }
                (_, 1) => paths[usize::from(layout.path_b[slot])] += self.pedal_latency(pedal),
                _ => main += self.pedal_latency(pedal),
            }
        }
        if stage == 1 {
            main += paths[0].max(paths[1]);
        }
        main
    }

    pub fn has_model(&self) -> bool {
        self.nam.has_model()
    }

    pub fn has_ir(&self) -> bool {
        self.cab.has_ir()
    }

    /// The host's tempo for the next block, in BPM (`None` when it sends none): the tremolo's
    /// synced rate (ADR 0044) and the delay's sync (ADR 0042). Call before `set_block`. Cheap,
    /// and allocation free.
    pub fn set_tempo(&mut self, bpm: Option<f64>) {
        self.tremolo.set_tempo(bpm);
        self.tempo = bpm.filter(|b| b.is_finite() && *b > 0.0).map(|b| b as f32);
    }

    /// Applies the controls for the next block. Cheap, and allocation free.
    pub fn set_block(&mut self, s: &Settings) {
        // Which pedals are fully off before this block's settings, so one that comes back on
        // starts from silence instead of replaying the buffer it stopped with.
        // Indexed by the pedal's number; a number no effect has counts as off and is skipped.
        let was_off: [bool; crate::chain::KINDS] = std::array::from_fn(|i| Pedal::from_index(i as u8).map_or(true, |p| self.pedal_off(p)));
        self.set_settings(s);
        for (i, &off) in was_off.iter().enumerate() {
            if let Some(pedal) = Pedal::from_index(i as u8) {
                if off && !self.pedal_off(pedal) {
                    self.reset_pedal(pedal);
                }
            }
        }
    }

    /// Clears one pedal's memory (filters, delay lines, reverb network), so it starts from
    /// silence. While a pedal is off it doesn't run, so its delay line or reverb still holds
    /// the sound from when it was switched off; without this, switching it back on replays that
    /// sound about 30 dB above the tail it should be (ADR 0062). The freeze is left alone: it
    /// listens while it's off, so what it holds is what was just played.
    fn reset_pedal(&mut self, pedal: Pedal) {
        match pedal {
            Pedal::Comp => self.comp.reset(),
            Pedal::Oct => self.oct.reset(),
            Pedal::Drive => self.drive.reset(),
            Pedal::Filter => self.filter.reset(),
            Pedal::Chorus => self.chorus.reset(),
            Pedal::Delay => self.delay.reset(),
            Pedal::Eq => self.eq.reset(),
            Pedal::Synth => self.synth.reset(),
            Pedal::Fuzz => self.fuzz.reset(),
            Pedal::Gate => self.gate.reset(),
            Pedal::Phaser => self.phaser.reset(),
            Pedal::Flanger => self.flanger.reset(),
            Pedal::Tremolo => self.tremolo.reset(),
            Pedal::Reverb => self.reverb.reset(),
            Pedal::Wah => self.wah.reset(),
            Pedal::Crush => self.bitcrusher.reset(),
            // The pitch shifter keeps running its delay while it's off (ADR 0078), so its memory
            // isn't stale, and clearing it would drop a latency's worth of signal.
            Pedal::Pitch => {}
            Pedal::Overdrive => self.overdrive.reset(),
            Pedal::Multiband => self.multiband.reset(),
            Pedal::Di => self.di.reset(),
            Pedal::Nam => self.nam.reset(),
            Pedal::Cab => self.cab.reset(),
            Pedal::Freeze | Pedal::Tuner | Pedal::Split | Pedal::Merge => {}
        }
    }

    fn set_settings(&mut self, s: &Settings) {
        let sr = self.sample_rate;
        self.input = db_to_gain(s.input_db);
        self.output = db_to_gain(s.output_db);
        self.comp.set(&s.comp);
        self.oct.set(&s.oct);
        self.drive.set(sr, &s.drive);
        self.filter.set(&s.filter);
        self.chorus.set(&s.chorus);
        self.delay.set(&s.delay, self.tempo);
        self.eq.set(sr, &s.eq);
        self.tuner.set(&s.tuner);
        self.synth.set(&s.synth);
        self.fuzz.set(&s.fuzz);
        self.gate.set(&s.gate);
        self.phaser.set(&s.phaser);
        self.flanger.set(&s.flanger);
        self.tremolo.set(&s.tremolo);
        self.reverb.set(&s.reverb);
        self.wah.set(&s.wah);
        self.freeze.set(&s.freeze);
        self.bitcrusher.set(&s.bitcrusher);
        self.pitch.set(&s.pitch);
        self.overdrive.set(&s.overdrive);
        self.multiband.set(&s.multiband);
        self.di.set(&s.di);
        self.nam.set(&s.nam);
        self.cab.set(&s.cab);
        self.auto.set(s.auto_gain);
        self.tools.set(&s.output_tools);
        self.splitter.set(sr, &s.split);
        self.merger.set(&s.merge);
        self.next.split = s.split.on;
        self.next.crossover = s.split.crossover;
        self.retarget();
    }

    /// Changes the order and paths the pedals run in. With any pedal on, the output fades out,
    /// the change is made, and it fades back in; with every pedal off it changes nothing, so
    /// it's made at once.
    pub fn set_order(&mut self, layout: &Layout) {
        self.next.layout = *layout;
        self.retarget();
    }

    /// The order the pedals run in.
    pub fn order(&self) -> Order {
        self.active.layout.order
    }

    /// Starts the change to `next` now if nothing audible is on.
    fn retarget(&mut self) {
        if self.all_off() {
            self.active = self.next;
        }
    }

    /// Whether `pedal` is fully off. Split and Merge are checked by the Split's flag instead.
    fn pedal_off(&self, pedal: Pedal) -> bool {
        match pedal {
            Pedal::Comp => self.comp.fade.off(),
            Pedal::Oct => self.oct.fade.off(),
            Pedal::Drive => self.drive.fade.off(),
            Pedal::Filter => self.filter.fade.off(),
            Pedal::Chorus => self.chorus.fade.off(),
            Pedal::Delay => self.delay.idle(),
            Pedal::Eq => self.eq.fade.off(),
            // The tuner is built in, before the slots (ADR 0026); in a slot it's an empty slot.
            Pedal::Tuner => true,
            Pedal::Synth => self.synth.fade.off(),
            Pedal::Fuzz => self.fuzz.fade.off(),
            Pedal::Gate => self.gate.fade.off(),
            Pedal::Phaser => self.phaser.fade.off(),
            Pedal::Flanger => self.flanger.fade.off(),
            Pedal::Tremolo => self.tremolo.fade.off(),
            Pedal::Reverb => self.reverb.idle(),
            Pedal::Wah => self.wah.fade.off(),
            Pedal::Freeze => self.freeze.fade.off(),
            Pedal::Crush => self.bitcrusher.fade.off(),
            // While on, it's a delay of one period whatever the note, so it's never skipped
            // with the latency reported (ADR 0057): see `latency`.
            Pedal::Pitch => self.pitch.off(),
            Pedal::Overdrive => self.overdrive.fade.off(),
            Pedal::Multiband => self.multiband.fade.off(),
            Pedal::Di => self.di.fade.off(),
            Pedal::Nam => self.nam.fade.off() && self.nam.latency() == 0,
            Pedal::Cab => self.cab.fade.off(),
            Pedal::Split | Pedal::Merge => true,
        }
    }

    /// True when nothing on the board or about to be on it would change the sound. A tail
    /// still ringing out, in the chain or moved off it, counts as sound (ADR 0062).
    fn all_off(&self) -> bool {
        self.tuner.fade.off()
            && !self.active.split
            && !self.next.split
            && !TRAILING.iter().any(|&p| self.trailing(p))
            && self.active.layout.order.iter().chain(&self.next.layout.order).all(|&p| self.pedal_off(p))
    }

    /// Whether `pedal` is still ringing out its tail (ADR 0062).
    fn trailing(&self, pedal: Pedal) -> bool {
        match pedal {
            Pedal::Delay => self.delay.trail.active,
            Pedal::Reverb => self.reverb.trail.active,
            _ => false,
        }
    }

    /// Runs one pedal on `frame`. Split and Merge do nothing here; `run_paths` handles them.
    fn run(&mut self, pedal: Pedal, frame: &mut Frame, n: usize) {
        match pedal {
            Pedal::Comp => self.comp.process(frame, n),
            Pedal::Oct => self.oct.process(frame, n),
            Pedal::Drive => self.drive.process(frame, n),
            Pedal::Filter => self.filter.process(frame, n),
            Pedal::Chorus => self.chorus.process(frame, n),
            Pedal::Delay => self.delay.process(frame, n),
            Pedal::Eq => self.eq.process(frame, n),
            Pedal::Tuner => {}
            Pedal::Synth => self.synth.process(frame, n),
            Pedal::Fuzz => self.fuzz.process(frame, n),
            Pedal::Gate => self.gate.process(frame, n),
            Pedal::Phaser => self.phaser.process(frame, n),
            Pedal::Flanger => self.flanger.process(frame, n),
            Pedal::Tremolo => self.tremolo.process(frame, n),
            Pedal::Reverb => self.reverb.process(frame, n),
            Pedal::Wah => self.wah.process(frame, n),
            Pedal::Freeze => self.freeze.process(frame, n),
            Pedal::Crush => self.bitcrusher.process(frame, n),
            Pedal::Pitch => self.pitch.process(frame, n),
            Pedal::Overdrive => self.overdrive.process(frame, n),
            Pedal::Multiband => self.multiband.process(frame, n),
            Pedal::Di => self.di.process(frame, n),
            // These run a chunk at a time, in `run_chunk`.
            Pedal::Nam | Pedal::Cab | Pedal::Split | Pedal::Merge => {}
        }
    }

    /// Runs one pedal on a chunk of frames: the NAM and Cab pedals all at once, the others a
    /// frame at a time.
    fn run_chunk(&mut self, pedal: Pedal, frames: &mut [Frame], n: usize) {
        match pedal {
            Pedal::Nam => self.nam.process_chunk(frames, n, &self.engines),
            Pedal::Cab => self.cab.process_chunk(frames, n, &self.engines),
            Pedal::Split | Pedal::Merge => {}
            _ => {
                for frame in frames.iter_mut() {
                    self.run(pedal, frame, n);
                }
            }
        }
    }

    /// Runs the board with the Split on, a chunk at a time. Before the first Split the pedals
    /// run on the frames; between it and the Merge (or the end) each runs on its own path; after
    /// the Merge they run on the joined frames again. A Merge only does something after a Split.
    /// The latency of each path is summed as they run, and `join` delays the shorter one to match
    /// (ADR 0019, ADR 0021, ADR 0053).
    fn run_paths(&mut self, layout: &Layout, frames: &mut [Frame], n: usize) {
        #[derive(PartialEq)]
        enum Stage {
            Main,
            Paths,
            Joined,
        }
        let len = frames.len();
        let mut stage = Stage::Main;
        let mut a = [[0.0f32; MAX_CHANNELS]; CHUNK];
        let mut b = [[0.0f32; MAX_CHANNELS]; CHUNK];
        // The latency of path A and of path B, in host samples.
        let mut lat = [0usize; 2];
        for (slot, &pedal) in layout.order.iter().enumerate() {
            match (pedal, &stage) {
                (Pedal::Split, Stage::Main) => {
                    for (t, frame) in frames.iter().enumerate() {
                        self.splitter.split(frame, n, &mut a[t], &mut b[t]);
                    }
                    stage = Stage::Paths;
                }
                (Pedal::Merge, Stage::Paths) => {
                    self.join(&mut a[..len], &mut b[..len], lat, frames, n);
                    stage = Stage::Joined;
                }
                (_, Stage::Paths) if layout.path_b[slot] => {
                    lat[1] += self.pedal_latency(pedal);
                    self.run_chunk(pedal, &mut b[..len], n);
                }
                (_, Stage::Paths) => {
                    lat[0] += self.pedal_latency(pedal);
                    self.run_chunk(pedal, &mut a[..len], n);
                }
                _ => self.run_chunk(pedal, frames, n),
            }
        }
        if stage == Stage::Paths {
            self.join(&mut a[..len], &mut b[..len], lat, frames, n);
        }
    }

    /// Lines the two paths up, then merges them into `frames`. The shorter path (by `lat`) is
    /// delayed by the difference, so the two arrive together.
    fn join(&mut self, a: &mut [Frame], b: &mut [Frame], lat: [usize; 2], frames: &mut [Frame], n: usize) {
        let diff = lat[0].abs_diff(lat[1]);
        // The shorter path waits for the longer one.
        let shorter = match lat[0].cmp(&lat[1]) {
            std::cmp::Ordering::Less => Some(&mut *a),
            std::cmp::Ordering::Greater => Some(&mut *b),
            std::cmp::Ordering::Equal => None,
        };
        if let Some(shorter) = shorter {
            for frame in shorter.iter_mut() {
                for (x, line) in frame[..n].iter_mut().zip(&mut self.compensate) {
                    line.push(*x);
                    if diff > 0 {
                        // `read(1)` is the sample just pushed.
                        *x = line.read((diff + 1) as f32);
                    }
                }
            }
        }
        for ((frame, a), b) in frames.iter_mut().zip(a.iter()).zip(b.iter()) {
            self.merger.merge(a, b, n, frame);
        }
    }

    /// Runs up to `CHUNK` frames of `n` channels (1 or 2) through the board, in place.
    pub fn process_chunk(&mut self, frames: &mut [Frame], n: usize) {
        let n = n.min(MAX_CHANNELS);
        let len = frames.len().min(CHUNK);
        let frames = &mut frames[..len];
        // New engines from the loader, whether or not their pedals are on the board, so the
        // old ones go back to be freed.
        self.nam.swap(&self.engines);
        self.cab.swap(&self.engines);
        // A pending change is made on the frame the fade-out reaches silence, not at the end of
        // the chunk, so the gap is the same however the host cuts its blocks (ADR 0069).
        let mut start = 0;
        while start < len {
            let end = if self.next != self.active && self.swap_step > 0.0 {
                let (mut gain, mut k) = (self.swap_gain, 0);
                while gain > 0.0 {
                    gain = (gain - self.swap_step).max(0.0);
                    k += 1;
                }
                (start + k).min(len)
            } else {
                len
            };
            if end > start {
                self.run_frames(&mut frames[start..end], n);
            }
            if self.next != self.active && self.swap_gain == 0.0 {
                self.make_change();
            }
            start = end;
        }
    }

    /// Makes the pending change. A pedal that joins the chain wasn't running, so it starts
    /// from silence rather than from the state it was left in. A pedal that leaves the chain
    /// is switched off, so a tail that was on rings out (ADR 0062).
    fn make_change(&mut self) {
        let old = self.active.layout.order;
        self.active = self.next;
        for pedal in old {
            if !self.active.layout.order.contains(&pedal) {
                match pedal {
                    Pedal::Delay => self.delay.leave(),
                    Pedal::Reverb => self.reverb.leave(),
                    _ => {}
                }
            }
        }
        for pedal in self.active.layout.order {
            if !old.contains(&pedal) {
                match pedal {
                    Pedal::Delay => self.delay.join(),
                    Pedal::Reverb => self.reverb.join(),
                    _ => {}
                }
                self.reset_pedal(pedal);
            }
        }
    }

    /// Runs the board on `frames`, all with the current order.
    fn run_frames(&mut self, frames: &mut [Frame], n: usize) {
        for frame in frames.iter_mut() {
            for x in &mut frame[..n] {
                *x = if x.is_finite() { *x * self.input } else { 0.0 };
            }
            self.auto.listen_in(&frame[..n]);
            // The built-in tuner hears the clean bass first, and mutes the board while it's on
            // and set to MUTE (ADR 0026).
            self.tuner.process(frame, n);
        }
        let setup = self.active;
        if setup.split {
            self.run_paths(&setup.layout, frames, n);
        } else {
            for pedal in setup.layout.order {
                self.run_chunk(pedal, frames, n);
            }
        }
        // A pedal moved off the chain rings out its tail after the chain (ADR 0062).
        for pedal in TRAILING {
            if self.trailing(pedal) && !setup.layout.order.contains(&pedal) {
                self.run_chunk(pedal, frames, n);
            }
        }
        for frame in frames.iter_mut() {
            // Fade out to a pending change, make it, and fade back in.
            if self.next != self.active {
                self.swap_gain = (self.swap_gain - self.swap_step).max(0.0);
            } else if self.swap_gain < 1.0 {
                self.swap_gain = (self.swap_gain + self.swap_step).min(1.0);
            }
            self.tools.process(&mut frame[..n]);
            let auto = self.auto.listen_out(&frame[..n]);
            let gain = self.output * self.swap_gain * auto;
            let mut power = 0.0;
            for x in &mut frame[..n] {
                *x = flush(*x * gain);
                power += *x * *x;
            }
            // The level before the A/B trim, so the trim never feeds back into the measure (ADR 0066).
            let power = power / n.max(1) as f32;
            self.level_envelope += (power - self.level_envelope) * self.envelope_coef;
            if self.swap_gain >= 1.0 && self.level_envelope > db_to_power(LEVEL_GATE_DB) {
                self.level_power += (power - self.level_power) * self.level_coef;
            }
            self.match_gain += (db_to_gain(self.match_db) - self.match_gain) * self.match_coef;
            for x in &mut frame[..n] {
                *x *= self.match_gain;
            }
        }
    }

    /// Sets the level the output is trimmed to, in dB, for the A/B match (ADR 0066). It's
    /// reached over `MATCH_MS`, so a change of state doesn't step the level.
    pub fn set_match_db(&mut self, db: f32) {
        if db.is_finite() {
            self.match_db = db.clamp(-MATCH_LIMIT_DB, MATCH_LIMIT_DB);
        }
    }

    /// Runs one frame of `channels` (1 or 2) samples through the board, in place.
    pub fn process(&mut self, samples: &mut [f32]) {
        let n = samples.len().min(MAX_CHANNELS);
        let mut frames = [[0.0f32; MAX_CHANNELS]; 1];
        frames[0][..n].copy_from_slice(&samples[..n]);
        self.process_chunk(&mut frames, n);
        samples[..n].copy_from_slice(&frames[0][..n]);
    }

    pub fn readout(&self) -> Readout {
        Readout {
            auto_gain_db: self.auto.gain_db(),
            comp_reduction_db: self.comp.reduction_db,
            multiband_reduction_db: self.multiband.reduction_db,
            filter_cutoff_hz: self.filter.cutoff,
            tuner_hz: self.tuner.freq(),
            tuner_fit_hz: self.tuner.fit_hz(),
            tuner_reference_hz: self.tuner.reference_hz(),
            synth_hz: self.synth.freq(),
            gate_open: self.gate.is_open(),
            gate_level_db: self.gate.level_db(),
            freeze_holding: self.freeze.holding(),
            phaser_phase: self.phaser.phase(),
            flanger_phase: self.flanger.phase(),
            tremolo_phase: self.tremolo.phase(),
            level_db: 10.0 * self.level_power.max(1e-12).log10(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::chain::DEFAULT_ORDER;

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
        s.overdrive.on = true;
        s
    }

    /// A plucked-bass-like note: a decaying 55 Hz tone with a second harmonic.
    fn note(i: usize, freq: f32) -> f32 {
        let t = i as f32 / SR;
        (0.5 * (TAU * freq * t).sin() + 0.2 * (TAU * 2.0 * freq * t).sin()) * (-t * 2.0).exp()
    }

    /// Runs `input` (stereo frames) through `board` in host blocks of `block` frames, each
    /// cut into chunks as the plugin does.
    fn run_blocks(board: &mut Board, input: &[Frame], block: usize) -> Vec<Frame> {
        let mut out = input.to_vec();
        for host in out.chunks_mut(block) {
            for piece in host.chunks_mut(CHUNK) {
                board.process_chunk(piece, 2);
            }
        }
        out
    }

    #[test]
    fn the_host_block_size_does_not_change_the_sound() {
        // A board that changes order at the start (the fade out and in), with a pedal of every
        // kind of memory on. Every block size must give exactly the same output (ADR 0069).
        let input: Vec<Frame> = (0..SR as usize).map(|i| [note(i, 55.0), note(i, 55.5)]).collect();
        let mut s = Settings::default();
        s.comp.on = true;
        s.drive.on = true;
        s.delay.on = true;
        s.eq.on = true;
        s.reverb.on = true;
        let layout: Layout =
            [Pedal::Eq, Pedal::Comp, Pedal::Drive, Pedal::Delay, Pedal::Reverb, Pedal::Chorus, Pedal::Oct].into();
        let fresh = || {
            let mut b = Board::new(SR);
            b.set_block(&s);
            b.set_order(&layout);
            b
        };
        let reference = run_blocks(&mut fresh(), &input, input.len());
        for block in [1, 7, 63, 100, 512] {
            let out = run_blocks(&mut fresh(), &input, block);
            assert_eq!(out, reference, "host block {block} changed the output");
        }
    }

    /// The chain with only `pedal` in slot 0; the other slots are empty (the Tuner, ADR 0026).
    fn only(pedal: Pedal) -> Layout {
        let mut order = [Pedal::Tuner; 7];
        order[0] = pedal;
        order.into()
    }

    fn set_pedal(s: &mut Settings, pedal: Pedal, on: bool) {
        match pedal {
            Pedal::Delay => s.delay.on = on,
            Pedal::Reverb => s.reverb.on = on,
            _ => unreachable!(),
        }
    }

    #[test]
    fn a_pedal_switched_back_on_does_not_replay_its_old_sound() {
        // A burst through the delay and the reverb, switched off at its end, then back on with
        // nothing playing: nothing from before may come back (ADR 0062). The tail rings out for up
        // to six seconds before the pedal parks, so the silence is longer than that: the memory
        // is cleared only once the pedal has parked.
        for pedal in [Pedal::Delay, Pedal::Reverb] {
            let mut s = Settings::default();
            set_pedal(&mut s, pedal, true);
            let mut board = Board::new(SR);
            board.set_order(&only(pedal));
            board.set_block(&s);
            let burst: Vec<Frame> = (0..(SR * 0.5) as usize).map(|i| [note(i, 110.0); 2]).collect();
            run_blocks(&mut board, &burst, 256);
            set_pedal(&mut s, pedal, false);
            board.set_block(&s);
            let silence = vec![[0.0f32; MAX_CHANNELS]; (SR * 7.0) as usize];
            run_blocks(&mut board, &silence, 256);
            set_pedal(&mut s, pedal, true);
            board.set_block(&s);
            let after = run_blocks(&mut board, &silence[..(SR * 0.5) as usize], 256);
            let peak = after.iter().flat_map(|f| f.iter()).fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(peak < 1e-6, "{pedal:?} replayed its old buffer: peak {peak}");
        }
    }

    #[test]
    fn a_delay_and_a_reverb_ring_out_then_park_into_a_bit_exact_bypass() {
        // Switched off the moment its input stops, the tail is still there for half a second
        // and more, and after the six-second cap the pedal is parked and the board is bypassed.
        for pedal in [Pedal::Delay, Pedal::Reverb] {
            let mut s = Settings::default();
            set_pedal(&mut s, pedal, true);
            s.delay.feedback = 0.6;
            s.delay.mix = 0.5;
            s.delay.time_ms = 300.0;
            s.reverb.mix = 0.5;
            s.reverb.decay = 0.8;
            let mut board = Board::new(SR);
            board.set_order(&only(pedal));
            board.set_block(&s);
            let burst: Vec<Frame> = (0..(SR * 0.5) as usize).map(|i| [note(i, 110.0); 2]).collect();
            run_blocks(&mut board, &burst, 256);
            set_pedal(&mut s, pedal, false);
            board.set_block(&s);
            let tail = run_blocks(&mut board, &vec![[0.0f32; MAX_CHANNELS]; (SR * 2.0) as usize], 256);
            let level = rms(&tail[..(SR * 2.0) as usize].iter().map(|f| f[0]).collect::<Vec<_>>());
            assert!(level > 1e-3, "{pedal:?} cut its tail: rms {level}");
            run_blocks(&mut board, &vec![[0.0f32; MAX_CHANNELS]; (SR * 5.0) as usize], 256);
            let x: Vec<Frame> = (0..4_800).map(|i| [note(i, 55.0), -note(i, 55.0)]).collect();
            let y = run_blocks(&mut board, &x, 256);
            assert_eq!(y, x, "{pedal:?} is parked but the board isn't a bit-exact bypass");
        }
    }

    #[test]
    fn a_tail_rings_out_after_its_pedal_is_moved_off_the_chain() {
        // ADR 0062: a pedal moved off the chain is switched off, so its tail rings out.
        let mut s = Settings::default();
        s.delay.on = true;
        s.delay.feedback = 0.6;
        s.delay.mix = 0.5;
        s.delay.time_ms = 300.0;
        let mut board = Board::new(SR);
        board.set_order(&only(Pedal::Delay));
        board.set_block(&s);
        let burst: Vec<Frame> = (0..(SR * 0.5) as usize).map(|i| [note(i, 110.0); 2]).collect();
        run_blocks(&mut board, &burst, 256);
        board.set_order(&only(Pedal::Tuner));
        let silence = vec![[0.0f32; MAX_CHANNELS]; (SR * 1.0) as usize];
        let tail = run_blocks(&mut board, &silence, 256);
        let level = rms(&tail[(SR * 0.2) as usize..].iter().map(|f| f[0]).collect::<Vec<_>>());
        assert!(level > 1e-3, "the delay moved off the chain cut its tail: rms {level}");
    }

    #[test]
    fn a_tail_that_comes_back_to_the_chain_starts_from_silence() {
        // Moved back in while it rings, the pedal joins the chain fresh: its memory is cleared (the
        // join resets it), so no old repeats come back (ADR 0062).
        let mut s = Settings::default();
        s.delay.on = true;
        s.delay.feedback = 0.6;
        s.delay.mix = 0.5;
        s.delay.time_ms = 300.0;
        let mut board = Board::new(SR);
        board.set_order(&only(Pedal::Delay));
        board.set_block(&s);
        let burst: Vec<Frame> = (0..(SR * 0.5) as usize).map(|i| [note(i, 110.0); 2]).collect();
        run_blocks(&mut board, &burst, 256);
        board.set_order(&only(Pedal::Tuner));
        run_blocks(&mut board, &vec![[0.0f32; MAX_CHANNELS]; (SR * 0.3) as usize], 256);
        board.set_order(&only(Pedal::Delay));
        board.set_block(&s);
        let silence = vec![[0.0f32; MAX_CHANNELS]; (SR * 0.5) as usize];
        let after = run_blocks(&mut board, &silence, 256);
        // The output fades out over the change's 5 ms, so the tail is heard until then, and not after.
        let peak = after[(SR * 0.02) as usize..].iter().flat_map(|f| f.iter()).fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(peak < 1e-6, "the delay came back with its old repeats: peak {peak}");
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
        s.comp.input_db = 12.0;
        let level = |amp: f32| rms(&comp_burst(&s, amp)[12_000..]);
        let (loud, quiet) = (level(0.8), level(0.08));
        // 20 dB apart going in, and the compressor closes most of the gap.
        assert!(loud / quiet < 5.0, "{}", loud / quiet);
        assert!(loud > quiet);
    }

    #[test]
    fn soft_knee_curve_is_continuous_and_reaches_the_ratio() {
        for ratio in COMP_RATIOS {
            let mut last = 0.0;
            for i in 0..=600 {
                let level = -60.0 + i as f32 * 0.1;
                let g = comp_gain_db(level, ratio);
                assert!(g <= 0.0 && (g - last).abs() < 0.11, "{ratio}:1 at {level}");
                last = g;
            }
            // Well over the knee, every 1 dB in is 1/ratio dB out.
            let slope = (comp_gain_db(-4.0, ratio) + 1.0) - comp_gain_db(-5.0, ratio);
            assert!((slope - 1.0 / ratio).abs() < 1e-4, "{ratio}: {slope}");
        }
        assert_eq!(comp_gain_db(-40.0, 4.0), 0.0);
    }

    /// The compressor's output for a burst of 80 Hz at `amp`, from the start of the note.
    fn comp_burst(s: &Settings, amp: f32) -> Vec<f32> {
        let mut board = Board::new(SR);
        board.set_block(s);
        (0..24_000)
            .map(|i| {
                let mut x = [amp * (TAU * 80.0 * i as f32 / SR).sin()];
                board.process(&mut x);
                x[0]
            })
            .collect()
    }

    /// A bass note at `f0`: eight harmonics falling as 1/h, peak-normalised to about 1.
    fn bass_note(f0: f32, seconds: f32, amp: f32) -> Vec<f32> {
        let norm: f32 = (1..=8).map(|h| 1.0 / h as f32).sum();
        (0..(seconds * SR) as usize)
            .map(|i| {
                let t = i as f32 / SR;
                amp * (1..=8).map(|h| (TAU * h as f32 * f0 * t).sin() / h as f32).sum::<f32>() / norm
            })
            .collect()
    }

    /// The compressor's reduction at every sample (the meter's readout) for a mono signal.
    fn comp_trace(s: &Settings, x: &[f32]) -> Vec<f32> {
        let mut board = Board::new(SR);
        board.set_block(s);
        x.iter()
            .map(|&v| {
                board.process(&mut [v]);
                board.readout().comp_reduction_db
            })
            .collect()
    }

    #[test]
    fn new_compressor_defaults_are_fully_compressed() {
        let s = Settings::default();
        assert_eq!(s.comp.blend, 1.0);
    }

    /// The detector stays steady on a held low note (ADR 0026): the ripple is about 0.14 dB in
    /// this build.
    #[test]
    fn detector_removes_the_ripple_on_a_held_low_note() {
        let mut s = Settings::default();
        s.comp.on = true;
        let x = bass_note(41.2, 4.0, 0.1);
        let trace = comp_trace(&s, &x);
        let held = &trace[(2.0 * SR) as usize..(3.5 * SR) as usize];
        let lo = held.iter().fold(f32::MAX, |m, &g| m.min(g));
        let hi = held.iter().fold(f32::MIN, |m, &g| m.max(g));
        assert!(hi - lo < 0.2, "ripple {} dB", hi - lo);
    }

    /// Time from the end of a burst until the reduction is back within 1 dB.
    fn recovery_samples(s: &Settings, burst: f32) -> f32 {
        let mut x = bass_note(41.2, burst, 0.25);
        x.extend(std::iter::repeat(0.0).take((2.5 * SR) as usize));
        let trace = comp_trace(s, &x);
        let end = (burst * SR) as usize;
        trace[end..].iter().position(|&g| g > -1.0).unwrap_or(trace.len() - end) as f32
    }

    /// The two-stage release is program dependent: a 1 s burst takes longer to let go than a
    /// 50 ms one, by about 2x in this build (249 ms and 499 ms; the prototype's I measured 4x,
    /// ADR 0026).
    #[test]
    fn two_stage_release_is_program_dependent() {
        let mut s = Settings::default();
        s.comp.on = true;
        let (short, long) = (recovery_samples(&s, 0.05), recovery_samples(&s, 1.0));
        assert!(long >= 1.5 * short, "{short} {long}");
    }

    /// Blend at 0 is the input and output gains with no compression; at 1 it compresses.
    #[test]
    fn blend_zero_is_the_input_and_one_is_full_compression() {
        let mut s = Settings::default();
        s.comp.on = true;
        s.comp.blend = 0.0;
        let x = bass_note(82.4, 2.0, 0.2);
        let mut board = Board::new(SR);
        board.set_block(&s);
        let y: Vec<f32> = x
            .iter()
            .map(|&v| {
                let mut f = [v];
                board.process(&mut f);
                f[0]
            })
            .collect();
        assert!(board.readout().comp_reduction_db.abs() < 1e-3);
        let gain = db_to_gain(s.comp.input_db) * db_to_gain(s.comp.output_db);
        for i in (SR as usize)..x.len() {
            assert!((y[i] - x[i] * gain).abs() < 1e-4, "{i}: {} vs {}", y[i], x[i] * gain);
        }
        s.comp.blend = 1.0;
        let full = comp_trace(&s, &x);
        assert!(full[(SR as usize)..].iter().all(|&g| g < -1.0));
    }

    #[test]
    fn higher_ratio_and_more_input_squeeze_harder() {
        let mut s = Settings::default();
        s.comp.on = true;
        let reduction = |s: &Settings| {
            let mut board = Board::new(SR);
            board.set_block(s);
            for i in 0..24_000 {
                board.process(&mut [0.5 * (TAU * 80.0 * i as f32 / SR).sin()]);
            }
            board.readout().comp_reduction_db
        };
        let base = reduction(&s);
        assert!(base < -3.0, "{base}");
        s.comp.ratio = 20.0;
        let harder = reduction(&s);
        assert!(harder < base - 2.0, "{base} {harder}");
        s.comp.ratio = 4.0;
        s.comp.input_db = 18.0;
        assert!(reduction(&s) < base - 6.0);
    }

    #[test]
    fn slow_attack_lets_the_start_of_the_note_through() {
        let mut s = Settings::default();
        s.comp.on = true;
        s.comp.input_db = 18.0;
        s.comp.attack_ms = 1.0;
        let fast = comp_burst(&s, 0.8);
        s.comp.attack_ms = 40.0;
        let slow = comp_burst(&s, 0.8);
        let start = 480;
        assert!(rms(&slow[..start]) > rms(&fast[..start]) * 1.3, "{} {}", rms(&slow[..start]), rms(&fast[..start]));
    }

    #[test]
    fn release_sets_how_fast_the_squeeze_lets_go() {
        let after = |release_ms: f32| {
            let mut s = Settings::default();
            s.comp.on = true;
            s.comp.input_db = 18.0;
            s.comp.release_ms = release_ms;
            let mut board = Board::new(SR);
            board.set_block(&s);
            for i in 0..24_000 {
                board.process(&mut [0.8 * (TAU * 80.0 * i as f32 / SR).sin()]);
            }
            // 1 s of silence, then how much reduction is left. The fast stage has let go by then,
            // so what is left is the slow stage at the Release time.
            for _ in 0..48_000 {
                board.process(&mut [0.0]);
            }
            board.readout().comp_reduction_db
        };
        assert!(after(1_000.0) < after(60.0) - 3.0, "{} {}", after(1_000.0), after(60.0));
    }

    /// The pitch of the octaver's output for a sustained 110 Hz sine, from its upward zero
    /// crossings after a low-pass that keeps only the lowest note in it.
    fn octave_hz(set: impl Fn(&mut OctSettings), lowpass_hz: f32) -> (f32, f32) {
        let mut s = Settings::default();
        s.oct = OctSettings { on: true, sub: 0.0, dry: 0.0, up: 0.0, sub2: 0.0 };
        set(&mut s.oct);
        let mut board = Board::new(SR);
        board.set_block(&s);
        let mut lp = [Biquad::new(Coeffs::lowpass(SR, lowpass_hz, 0.707)), Biquad::new(Coeffs::lowpass(SR, lowpass_hz, 0.707))];
        let out: Vec<f32> = (0..96_000)
            .map(|i| {
                let mut x = [0.5 * (TAU * 110.0 * i as f32 / SR).sin()];
                board.process(&mut x);
                let y = lp[0].process(x[0]);
                lp[1].process(y)
            })
            .collect();
        let tail = &out[48_000..];
        let crossings = tail.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        (crossings as f32 / (tail.len() as f32 / SR), rms(tail))
    }

    #[test]
    fn octaver_makes_one_and_two_octaves_down_and_one_up() {
        let (hz, level) = octave_hz(|o| o.sub = 1.0, 20_000.0);
        assert!((hz - 55.0).abs() < 4.0 && level > 0.05, "-1: {hz} Hz, {level}");
        let (hz, level) = octave_hz(|o| o.sub2 = 1.0, 20_000.0);
        assert!((hz - 27.5).abs() < 3.0 && level > 0.05, "-2: {hz} Hz, {level}");
        // The rectified note has its strongest part at twice the pitch.
        let (hz, level) = octave_hz(|o| o.up = 1.0, 300.0);
        assert!((hz - 220.0).abs() < 8.0 && level > 0.02, "+1: {hz} Hz, {level}");
    }

    /// Rising-crossing frequencies of a signal, in Hz, for the cycles after `from` seconds.
    fn cycle_hz(x: &[f32], from: f32) -> Vec<f32> {
        let start = (from * SR) as usize;
        let rises: Vec<usize> = (start.max(1)..x.len()).filter(|&i| x[i - 1] <= 0.0 && x[i] > 0.0).collect();
        rises.windows(2).filter(|w| x[w[0]..w[1]].iter().any(|v| v.abs() > 1e-3)).map(|w| SR / (w[1] - w[0]) as f32).collect()
    }

    /// Plucked bass notes: decaying harmonics, summed.
    fn plucks(hzs: &[f32], tau: f32, len: usize) -> Vec<f32> {
        (0..len)
            .map(|i| {
                let t = i as f32 / SR;
                let env = (-t / tau).exp();
                hzs.iter().map(|&hz| 0.2 * env * ((TAU * hz * t).sin() + 0.5 * (TAU * 2.0 * hz * t).sin() + 0.3 * (TAU * 3.0 * hz * t).sin())).sum()
            })
            .collect()
    }

    /// Runs one octave down (sub only) over a signal.
    fn sub_only(input: &[f32]) -> Vec<f32> {
        let mut s = Settings::default();
        s.oct = OctSettings { on: true, sub: 1.0, dry: 0.0, up: 0.0, sub2: 0.0 };
        let mut board = Board::new(SR);
        board.set_block(&s);
        input
            .iter()
            .map(|&x| {
                let mut f = [x];
                board.process(&mut f);
                f[0]
            })
            .collect()
    }

    /// Tracked, a chord's octave follows its lowest note: the sub stays at E1 / 2 (20.6 Hz).
    #[test]
    fn tracked_octaver_follows_the_lowest_note_of_a_chord() {
        let input = plucks(&[41.2, 61.7], 1.0, 96_000);
        let sub = sub_only(&input);
        let hz = cycle_hz(&sub, 0.3);
        assert!(hz.len() > 20, "{}", hz.len());
        let right = hz.iter().filter(|&&f| (1200.0 * (f / 20.6).log2()).abs() < 50.0).count();
        assert!(right as f32 > 0.9 * hz.len() as f32, "{right} of {}", hz.len());
    }

    /// The sub closes once a decaying note has gone (about 1.5 s after a 0.3 s pluck).
    #[test]
    fn octaver_gates_the_sub_after_the_note_stops() {
        let input = plucks(&[41.2], 0.3, 96_000);
        let late = |x: &[f32]| rms(&x[72_000..76_800]);
        let gated = late(&sub_only(&input));
        assert!(gated < 1e-5, "gated {gated}");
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

    /// The level out of the board for a steady sine at `freq`, after it settles.
    fn steady_level(s: &Settings, freq: f32, amp: f32) -> f32 {
        let mut board = Board::new(SR);
        board.set_block(s);
        let out: Vec<f32> = (0..48_000)
            .map(|i| {
                let mut x = [amp * (TAU * freq * i as f32 / SR).sin()];
                board.process(&mut x);
                x[0]
            })
            .collect();
        rms(&out[24_000..])
    }

    #[test]
    fn chorus_low_filter_keeps_the_lows_out_or_lets_them_in() {
        // Only the chorus's wet path is filtered; compare what the chorus adds at 50 Hz.
        let mut s = Settings::default();
        s.chorus.on = true;
        s.chorus.mix = 1.0;
        s.chorus.depth = 0.0;
        s.chorus.low_filter = 0.0;
        // At 1/12 ms the left channel's 12 ms-late copy is back in phase, so it adds to the note.
        let freq = 1_000.0 / CHORUS_CENTRE_MS[0];
        let cut = steady_level(&s, freq, 0.1);
        s.chorus.low_filter = 1.0;
        let flat = steady_level(&s, freq, 0.1);
        let dry = 0.1 / 2f32.sqrt();
        assert!(flat > dry * 1.3, "{flat} {dry}");
        assert!(cut < dry * 1.1, "{cut} {dry}");
        assert!((chorus_low_cut_hz(1.0) - 20.0).abs() < 1e-3 && (chorus_low_cut_hz(0.0) - 500.0).abs() < 1e-3);
    }

    #[test]
    fn filter_dry_and_fx_levels_and_decay() {
        let mut s = Settings::default();
        s.filter.on = true;
        s.filter.fx = 0.0;
        s.filter.dry = 1.0;
        // FX off and Dry up is the bass unchanged.
        assert!((steady_level(&s, 100.0, 0.1) / (0.1 / 2f32.sqrt()) - 1.0).abs() < 0.01);
        // A longer Decay keeps the filter open longer after a note stops.
        let open_after = |decay_ms: f32| {
            let mut s = Settings::default();
            s.filter.on = true;
            s.filter.decay_ms = decay_ms;
            let mut board = Board::new(SR);
            board.set_block(&s);
            for i in 0..9_600 {
                board.process(&mut [0.8 * (TAU * 110.0 * i as f32 / SR).sin()]);
            }
            for _ in 0..4_800 {
                board.process(&mut [0.0]);
            }
            board.readout().filter_cutoff_hz
        };
        assert!(open_after(800.0) > open_after(40.0) * 2.0, "{} {}", open_after(800.0), open_after(40.0));
    }

    #[test]
    fn filter_with_the_fx_off_and_dry_up_is_the_bass_unchanged() {
        let mut s = Settings::default();
        s.filter.on = true;
        s.filter.fx = 0.0;
        s.filter.dry = 1.0;
        assert!((steady_level(&s, 100.0, 0.1) / (0.1 / 2f32.sqrt()) - 1.0).abs() < 0.01);
    }

    #[test]
    fn amp_drive_tone_stack_moves_its_bands() {
        let d = Settings::default().drive;
        let at = |s: DriveSettings, band: usize, f: f32| drive_tone_stack(SR, &s)[band].magnitude_db(SR, f);
        // Bass at 80 Hz: most of a 12 dB boost well below it; the 40 Hz shift gives less at 100 Hz.
        assert!(at(DriveSettings { bass_db: 12.0, ..d }, 0, 25.0) > 10.0);
        assert!(at(DriveSettings { bass_db: 12.0, bass_low: true, ..d }, 0, 100.0) < at(DriveSettings { bass_db: 12.0, ..d }, 0, 100.0) - 2.0);
        // Mid at 500 Hz or 1 kHz.
        assert!((at(DriveSettings { mid_db: 9.0, ..d }, 1, 500.0) - 9.0).abs() < 0.2);
        assert!((at(DriveSettings { mid_db: 9.0, mid_high: true, ..d }, 1, 1_000.0) - 9.0).abs() < 0.2);
        // Treble and presence lift the highs.
        assert!(at(DriveSettings { treble_db: 9.0, ..d }, 2, 10_000.0) > 8.0);
        assert!((at(DriveSettings { presence_db: 9.0, ..d }, 3, DRIVE_PRESENCE_HZ) - 9.0).abs() < 0.2);
        // And through the pedal, a bass boost makes a low note louder.
        let mut s = Settings::default();
        s.drive.on = true;
        s.drive.drive = 0.0;
        s.drive.blend = 0.0;
        let flat = steady_level(&s, 30.0, 0.05);
        s.drive.bass_db = 12.0;
        assert!(steady_level(&s, 30.0, 0.05) > flat * 2.5);
    }

    /// The amplitude of `hz` in `x`, by one DFT bin (exact for whole-Hz tones over a whole second).
    fn tone_amp(x: &[f32], hz: f64) -> f64 {
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &v) in x.iter().enumerate() {
            let p = std::f64::consts::TAU * hz * i as f64 / SR as f64;
            re += v as f64 * p.cos();
            im -= v as f64 * p.sin();
        }
        2.0 * (re * re + im * im).sqrt() / x.len() as f64
    }

    fn to_db(a: f64) -> f64 {
        20.0 * a.max(1e-12).log10()
    }

    /// The drive's output for `input`, one second, with the Tight setting given.
    fn drive_out(tight: f32, drive: f32, input: impl Fn(f32) -> f32) -> Vec<f32> {
        let mut s = Settings::default();
        s.drive.on = true;
        s.drive.drive = drive;
        s.drive.blend = 0.0;
        s.drive.tight = tight;
        let mut board = Board::new(SR);
        board.set_block(&s);
        (0..SR as usize)
            .map(|i| {
                let mut x = [input(i as f32 / SR)];
                board.process(&mut x);
                x[0]
            })
            .collect()
    }

    #[test]
    fn tight_shelves_cancel_when_linear_leaving_only_its_makeup() {
        // Small signal: the cut before the clipper and the boost after it cancel, so the only
        // difference from Tight at 0 is the fixed makeup (ADR 0035).
        for hz in [55.0f32, 110.0, 200.0, 440.0, 1_000.0, 5_000.0] {
            let mut s = Settings::default();
            s.drive.on = true;
            s.drive.drive = 0.0;
            s.drive.blend = 0.0;
            let on = steady_level(&s, hz, 0.001);
            s.drive.tight = 0.0;
            let off = steady_level(&s, hz, 0.001);
            let diff = 20.0 * (on / off).log10() - DRIVE_TIGHT_MAKEUP_DB;
            assert!(diff.abs() < 0.5, "{hz} Hz: {diff:+.2} dB beyond the makeup");
        }
    }

    #[test]
    fn tight_cuts_the_low_intermodulation_under_drive() {
        // Two notes a fifth apart: the products that land on the low strings (27, 28, 109, 137 Hz).
        let low_im_db = |tight: f32| {
            let out = drive_out(tight, 0.7, |t| {
                0.15 * (std::f64::consts::TAU * 55.0 * t as f64).sin() as f32
                    + 0.15 * (std::f64::consts::TAU * 82.0 * t as f64).sin() as f32
            });
            let fund = 0.5 * (tone_amp(&out, 55.0) + tone_amp(&out, 82.0));
            let (a, b) = (tone_amp(&out, 27.0), tone_amp(&out, 28.0));
            to_db((a * a + b * b).sqrt() / fund)
        };
        let (without, with) = (low_im_db(0.0), low_im_db(1.0));
        assert!(without - with > 1.5, "Tight should cut the low products: {without:.1} -> {with:.1} dBc");
    }

    #[test]
    fn tight_leaves_the_aliasing_alone() {
        // A 7.3 kHz sine clipped hard folds back to 18.8 kHz (ADR 0025); a low shelf does not move it.
        let fold_db = |tight: f32| {
            let out = drive_out(tight, 1.0, |t| 0.5 * (std::f64::consts::TAU * 7_300.0 * t as f64).sin() as f32);
            to_db(tone_amp(&out, 18_800.0) / tone_amp(&out, 7_300.0))
        };
        let (without, with) = (fold_db(0.0), fold_db(1.0));
        // With the 2x clipper (ADR 0053) the fold-back sits near -87 dBc, where the shelves'
        // makeup moves it by a couple of dB. It is still far below anything audible.
        assert!((with - without).abs() < 3.0 && with < -80.0, "fold-back {without:.1} -> {with:.1} dBc");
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
        // The tape wobble moves the time by up to 0.18 % (about 9 samples here, ADR 0025).
        assert!((echo as i32 - 4_800).abs() <= 10, "{echo}");
    }

    #[test]
    fn chorus_wet_signal_rolls_off_the_top_like_a_bucket_brigade() {
        let mut ch = Chorus::new(SR);
        ch.set(&ChorusSettings { on: true, rate_hz: 0.8, depth: 0.5, mix: 1.0, low_filter: 1.0 });
        // The chorus's wet signal is the output minus the dry input.
        let wet_level = |ch: &mut Chorus, hz: f32| {
            ch.reset();
            let wet: Vec<f32> = (0..48_000)
                .map(|i| {
                    let x = 0.3 * (TAU * hz * i as f32 / SR).sin();
                    let mut f = [x, 0.0];
                    ch.process(&mut f, 1);
                    f[0] - x
                })
                .collect();
            rms(&wet[24_000..])
        };
        let low = wet_level(&mut ch, 500.0);
        let top = wet_level(&mut ch, 10_000.0);
        let db = 20.0 * (top / low).log10();
        eprintln!("chorus wet: 10 kHz is {db:.1} dB against 500 Hz");
        // The bucket brigade's tone takes the top off the wet copy; the lows stay.
        assert!(db < -6.0, "{db}");
        assert!(wet_level(&mut ch, 120.0) > 0.5 * low, "the low end must stay in the chorus");
    }

    #[test]
    fn the_brigade_delays_each_channel_by_its_centre() {
        // With no depth the wet copy is a plain delay: an impulse comes back after 12 ms on the
        // left and 16 ms on the right (ADR 0041), each within half a millisecond.
        let mut ch = Chorus::new(SR);
        ch.set(&ChorusSettings { on: true, rate_hz: 0.8, depth: 0.0, mix: 1.0, low_filter: 1.0 });
        for _ in 0..9_600 {
            ch.process(&mut [0.0, 0.0], MAX_CHANNELS);
        }
        let mut peak = [(0usize, 0.0f32); MAX_CHANNELS];
        for i in 0..1_200 {
            let x = if i == 0 { 1.0 } else { 0.0 };
            let mut f = [x, x];
            ch.process(&mut f, MAX_CHANNELS);
            for c in 0..MAX_CHANNELS {
                let w = (f[c] - x).abs();
                if w > peak[c].1 {
                    peak[c] = (i, w);
                }
            }
        }
        let want = [CHORUS_CENTRE_MS[0], CHORUS_CENTRE_MS[1]].map(|ms| ms * 0.001 * SR);
        eprintln!("chorus impulse peaks: left {} right {} (want {:.0}, {:.0})", peak[0].0, peak[1].0, want[0], want[1]);
        for c in 0..MAX_CHANNELS {
            assert!((peak[c].0 as f32 - want[c]).abs() < 24.0, "channel {c}: {} vs {}", peak[c].0, want[c]);
        }
    }

    #[test]
    fn the_brigade_delay_follows_the_clock() {
        // The brigade is 512 buckets on its clock, so the delay is the clock's period times 512:
        // a 14 ms delay runs the clock at about 36.6 kHz.
        let mut b = BucketBrigade::new(SR);
        let mut peak = (0usize, 0.0f32);
        for i in 0..1_000 {
            let x = if i == 0 { 1.0 } else { 0.0 };
            let y = b.process(x, 14.0).abs();
            if y > peak.1 {
                peak = (i, y);
            }
        }
        let want = 0.014 * SR;
        assert!((peak.0 as f32 - want).abs() < 24.0, "{} vs {want}", peak.0);
    }

    /// A board with `order` in its slots and `s` set.
    fn board_of(order: [Pedal; 7], s: &Settings) -> Board {
        let mut board = Board::new(SR);
        board.set_block(s);
        board.set_order(&Layout::from(order));
        board
    }

    /// The CPU cost of the board, with its seven slots on, in three setups. Run with
    /// `cargo test --release --lib cpu_with_every_effect_on -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn cpu_with_every_effect_on() {
        let mut s = Settings::default();
        s.comp.on = true;
        s.oct.on = true;
        s.drive.on = true;
        s.filter.on = true;
        s.chorus.on = true;
        s.delay.on = true;
        s.eq.on = true;
        s.fuzz.on = true;
        s.gate.on = true;
        s.phaser.on = true;
        s.flanger.on = true;
        s.tremolo.on = true;
        s.reverb.on = true;
        s.wah.on = true;
        let setups: [(&str, [Pedal; 7]); 3] = [
            ("the default seven", [Pedal::Comp, Pedal::Oct, Pedal::Drive, Pedal::Filter, Pedal::Chorus, Pedal::Delay, Pedal::Eq]),
            ("with the fuzz", [Pedal::Comp, Pedal::Fuzz, Pedal::Filter, Pedal::Chorus, Pedal::Delay, Pedal::Eq, Pedal::Oct]),
            ("the modulation and space", [Pedal::Gate, Pedal::Phaser, Pedal::Flanger, Pedal::Tremolo, Pedal::Reverb, Pedal::Wah, Pedal::Fuzz]),
        ];
        for (name, order) in setups {
            let mut board = board_of(order, &s);
            let seconds = 20usize;
            let mut x = vec![[0.0f32; 2]; SR as usize];
            let start = std::time::Instant::now();
            for block in 0..seconds {
                for (i, f) in x.iter_mut().enumerate() {
                    f[0] = note(block * SR as usize + i, 55.0);
                    f[1] = f[0];
                }
                for chunk in x.chunks_mut(CHUNK) {
                    board.process_chunk(chunk, chunk.len());
                }
            }
            let ms = 1000.0 * start.elapsed().as_secs_f64() / seconds as f64;
            eprintln!("{name}: {ms:.2} ms of CPU per second of stereo audio ({:.2}% of real time)", ms / 10.0);
        }
    }

    /// The overdrive and fuzz oversample their clippers (ADR 0053): each adds its latency while on
    /// and none when fully off, so a bypassed board stays bit exact. The others add none.
    #[test]
    fn the_oversampled_clippers_never_change_the_latency() {
        // Their 3 samples are lined up inside each pedal and not reported (ADR 0078), so a
        // footswitch never makes the host's latency move.
        let mut s = Settings::default();
        s.drive.on = true;
        s.drive.drive = 1.0;
        s.fuzz.on = true;
        s.fuzz.fuzz = 1.0;
        let mut board = board_of([Pedal::Drive, Pedal::Fuzz, Pedal::Comp, Pedal::Oct, Pedal::Filter, Pedal::Chorus, Pedal::Delay], &s);
        let _ = run(&mut board, 0.2, 55.0);
        assert_eq!(board.latency(), 0);
        s.drive.on = false;
        s.fuzz.on = false;
        board.set_block(&s);
        let _ = run(&mut board, 0.2, 55.0);
        assert_eq!(board.latency(), 0);
    }

    #[test]
    fn the_pitch_shifter_s_latency_holds_through_its_footswitch() {
        // On the board, its latency counts whether it's on or off, so a footswitch never moves
        // it; off, it passes the bass through that late (ADR 0078).
        let mut s = Settings::default();
        let mut board = board_of([Pedal::Pitch, Pedal::Comp, Pedal::Oct, Pedal::Filter, Pedal::Chorus, Pedal::Delay, Pedal::Eq], &s);
        let off = board.latency();
        assert!(off > 0);
        s.pitch.on = true;
        board.set_block(&s);
        let _ = run(&mut board, 0.2, 55.0);
        assert_eq!(board.latency(), off);
        s.pitch.on = false;
        board.set_block(&s);
        let _ = run(&mut board, 0.2, 55.0);
        assert_eq!(board.latency(), off);
        // Off the board, it adds none.
        assert_eq!(board_of(crate::chain::DEFAULT_ORDER, &s).latency(), 0);
    }

    /// Per-slot CPU cost of every pedal on one core, with the all-off baseline, in release. The
    /// budget it's checked against is ADR 0058's table. Run with
    /// `cargo test --release --lib cpu_board_report -- --ignored --nocapture`.
    #[test]
    #[ignore = "benchmark: run with --release --ignored --nocapture"]
    fn cpu_board_report() {
        use crate::chain::{Layout, Order, SLOTS};
        // A bass-like signal: a 55 Hz note, its 110 Hz harmonic, and a little hiss.
        fn percent_of_a_core(layout: Layout, s: &Settings, sr: f32, buf: usize) -> f64 {
            const SECONDS: f32 = 4.0;
            let mut board = Board::new(sr);
            board.set_block(s);
            board.set_order(&layout);
            let mut frames = vec![[0.0f32; 2]; buf];
            let mut run = |board: &mut Board, start: usize, total: usize| {
                let mut done = 0;
                while done < total {
                    for (k, f) in frames.iter_mut().enumerate() {
                        let i = (start + done + k) as f32;
                        let x = 0.3 * (std::f32::consts::TAU * 55.0 * i / sr).sin()
                            + 0.1 * (std::f32::consts::TAU * 110.0 * i / sr).sin();
                        *f = [x, x];
                    }
                    for chunk in frames.chunks_mut(CHUNK) {
                        board.process_chunk(chunk, 2);
                    }
                    done += buf;
                }
                done
            };
            let total = (SECONDS * sr) as usize;
            run(&mut board, 0, total);
            let t0 = std::time::Instant::now();
            let done = run(&mut board, total, total);
            100.0 * t0.elapsed().as_secs_f64() / (done as f64 / sr as f64)
        }
        for &sr in &[48_000.0f32, 96_000.0] {
            for &buf in &[64usize, 256] {
                let baseline = percent_of_a_core(Layout::default(), &Settings::default(), sr, buf);
                println!("\n== {sr} Hz, {buf}-frame buffers (all off: {baseline:.2} %) ==");
                for &p in Pedal::ALL {
                    if matches!(p, Pedal::Split | Pedal::Merge) {
                        continue;
                    }
                    let mut s = Settings::default();
                    match p {
                        Pedal::Drive => s.drive.on = true,
                        Pedal::Fuzz => s.fuzz.on = true,
                        Pedal::Reverb => {
                            s.reverb.on = true;
                            s.reverb.decay = 1.0;
                            s.reverb.mix = 1.0;
                        }
                        Pedal::Phaser => s.phaser.on = true,
                        Pedal::Synth => s.synth.on = true,
                        Pedal::Freeze => s.freeze.on = true,
                        Pedal::Chorus => s.chorus.on = true,
                        Pedal::Oct => s.oct.on = true,
                        Pedal::Comp => s.comp.on = true,
                        Pedal::Filter => s.filter.on = true,
                        Pedal::Delay => s.delay.on = true,
                        Pedal::Eq => s.eq.on = true,
                        Pedal::Gate => s.gate.on = true,
                        Pedal::Flanger => s.flanger.on = true,
                        Pedal::Tremolo => s.tremolo.on = true,
                        Pedal::Wah => s.wah.on = true,
                        Pedal::Crush => s.bitcrusher.on = true,
                        Pedal::Di => s.di.on = true,
                        Pedal::Multiband => s.multiband.on = true,
                        Pedal::Pitch => s.pitch.on = true,
                        Pedal::Overdrive => s.overdrive.on = true,
                        Pedal::Cab => s.cab.on = true,
                        Pedal::Nam => s.nam.on = true,
                        Pedal::Tuner | Pedal::Split | Pedal::Merge => {}
                    }
                    // The same pedal in every slot; the slot cost is the rise over the baseline.
                    let order: Order = [p; SLOTS];
                    let total = percent_of_a_core(order.into(), &s, sr, buf);
                    let per_slot = ((total - baseline) / SLOTS as f64).max(0.0);
                    println!("{:<10} {per_slot:>8.3} % of a core per slot", format!("{p:?}"));
                }
            }
        }
    }

    /// Latency on one path without alignment (ADR 0046). Path A is the whole signal delayed by
    /// 127 samples, what a linear-phase effect on A would add, merged with an undelayed path B.
    /// The two comb-filter the bass: a null at 189 Hz (48000 / (2 * 127)) and its odd multiples,
    /// such as 567 Hz. Delaying B by the same 127 samples, as `join` does for the NAM pedal,
    /// keeps the sum at +6 dB at every frequency tested.
    #[test]
    fn a_latency_on_one_path_needs_the_other_delayed_to_match() {
        const SR: f64 = 48_000.0;
        const DELAY: usize = 127;
        const RUN: usize = 96_000;
        const WIN: usize = 48_000; // the last second, a whole number of cycles at each frequency
        // Level of the steady sine at `f` in `y`, in dB relative to a unit sine.
        let level_db = |y: &[f64], f: f64| {
            let (mut s, mut c) = (0.0, 0.0);
            for t in RUN - WIN..RUN {
                let w = std::f64::consts::TAU * f * t as f64 / SR;
                s += y[t] * w.sin();
                c += y[t] * w.cos();
            }
            20.0 * (2.0 * (s * s + c * c).sqrt() / WIN as f64).log10()
        };
        let mut unaligned = Vec::new();
        let mut aligned = Vec::new();
        for &f in &[41.0, 120.0, 189.0, 250.0, 378.0, 567.0] {
            let x: Vec<f64> = (0..RUN).map(|t| (std::f64::consts::TAU * f * t as f64 / SR).sin()).collect();
            let delayed = |t: usize| if t >= DELAY { x[t - DELAY] } else { 0.0 };
            let a: Vec<f64> = (0..RUN).map(delayed).collect();
            let sum: Vec<f64> = (0..RUN).map(|t| a[t] + x[t]).collect();
            let matched: Vec<f64> = (0..RUN).map(|t| a[t] + delayed(t)).collect();
            unaligned.push((f, level_db(&sum, f)));
            aligned.push((f, level_db(&matched, f)));
        }
        for ((f, u), (_, al)) in unaligned.iter().zip(&aligned) {
            println!("{f:>5} Hz  unaligned {u:+7.2} dB   aligned {al:+7.2} dB");
        }
        // The combs null at 189 Hz and at its odd multiple 567 Hz; the lows and 120 Hz only dip.
        assert!(unaligned[2].1 < -40.0, "unaligned 189 Hz should null: {} dB", unaligned[2].1);
        assert!(unaligned[5].1 < -40.0, "unaligned 567 Hz should null: {} dB", unaligned[5].1);
        assert!(unaligned[0].1 > 0.0 && unaligned[1].1 > -3.0, "41 and 120 Hz should not null: {:?}", &unaligned[..2]);
        // Aligned, the two paths add to +6 dB everywhere in the bass.
        for &(f, al) in &aligned {
            assert!((al - 6.02).abs() < 0.1, "aligned {f} Hz should be +6 dB: {al} dB");
        }
    }

    /// Writes a 32-bit float mono WAV, for listening. Run with
    /// `RENDER_DIR=<folder> cargo test --release --lib render_wavs -- --ignored`.
    fn write_wav(path: &std::path::Path, x: &[f32], sr: u32) {
        let mut out = Vec::with_capacity(44 + x.len() * 4);
        let data = (x.len() * 4) as u32;
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&3u16.to_le_bytes()); // IEEE float
        out.extend_from_slice(&1u16.to_le_bytes()); // mono
        out.extend_from_slice(&sr.to_le_bytes());
        out.extend_from_slice(&(sr * 4).to_le_bytes());
        out.extend_from_slice(&4u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data.to_le_bytes());
        for v in x {
            out.extend_from_slice(&v.to_le_bytes());
        }
        std::fs::write(path, out).unwrap();
    }

    /// A short bass phrase: plucked notes from low E up, each decaying, for the renders.
    fn phrase(seconds_per_note: f32) -> Vec<f32> {
        let notes = [41.2f32, 55.0, 82.4, 110.0, 164.8, 110.0];
        let n = (seconds_per_note * SR) as usize;
        let mut out = Vec::with_capacity(n * notes.len());
        for f in notes {
            for i in 0..n {
                out.push(0.35 * note(i, f));
            }
        }
        out
    }

    #[test]
    #[ignore]
    fn render_wavs() {
        let Ok(dir) = std::env::var("RENDER_DIR") else { return };
        let dir = std::path::PathBuf::from(dir);
        let input = phrase(0.9);
        let default = [Pedal::Comp, Pedal::Oct, Pedal::Drive, Pedal::Filter, Pedal::Chorus, Pedal::Delay, Pedal::Eq];
        let fuzz_order = [Pedal::Comp, Pedal::Fuzz, Pedal::Filter, Pedal::Chorus, Pedal::Delay, Pedal::Eq, Pedal::Oct];
        let cases: [(&str, [Pedal; 7], fn(&mut Settings)); 4] = [
            ("overdrive", default, |s| {
                s.drive.on = true;
                s.drive.drive = 0.9;
                s.drive.blend = 0.2;
            }),
            ("fuzz", fuzz_order, |s| {
                s.fuzz.on = true;
                s.fuzz.fuzz = 0.9;
                s.fuzz.blend = 0.3;
            }),
            ("chorus", default, |s| {
                s.chorus.on = true;
                s.chorus.mix = 0.6;
                s.chorus.depth = 0.6;
                s.chorus.low_filter = 1.0;
            }),
            ("delay", default, |s| {
                s.delay.on = true;
                s.delay.time_ms = 380.0;
                s.delay.feedback = 0.6;
                s.delay.mix = 0.5;
            }),
        ];
        for (name, order, set) in cases {
            let mut s = Settings::default();
            set(&mut s);
            let mut board = board_of(order, &s);
            // Tail long enough to hear the delay repeats and the chorus.
            let mut x = input.clone();
            x.extend(std::iter::repeat(0.0).take(SR as usize * 3));
            for v in &mut x {
                let mut f = [*v, 0.0];
                board.process(&mut f[..1]);
                *v = f[0];
            }
            write_wav(&dir.join(format!("{name}.wav")), &x, SR as u32);
        }
        write_wav(&dir.join("dry.wav"), &input, SR as u32);
    }

    fn eq_gain_at(s: &Settings, freq: f32) -> f32 {
        let mut board = Board::new(SR);
        board.set_block(s);
        let out: Vec<f32> = (0..48_000)
            .map(|i| {
                let mut x = [0.1 * (TAU * freq * i as f32 / SR).sin()];
                board.process(&mut x);
                x[0]
            })
            .collect();
        20.0 * (rms(&out[24_000..]) / (0.1 / 2f32.sqrt())).log10()
    }

    #[test]
    fn each_eq_band_moves_its_own_frequency() {
        for (i, &hz) in EQ_BANDS_HZ.iter().enumerate() {
            let mut s = Settings::default();
            s.eq.on = true;
            s.eq.bands_db[i] = 9.0;
            assert!((eq_gain_at(&s, hz) - 9.0).abs() < 0.3, "band {hz} Hz");
            // Two octaves away it does little.
            let far = if hz > 2_000.0 { hz / 4.0 } else { hz * 4.0 };
            assert!(eq_gain_at(&s, far) < 1.5, "band {hz} Hz at {far} Hz");
        }
    }

    #[test]
    fn eq_level_and_cuts_apply() {
        let mut s = Settings::default();
        s.eq.on = true;
        s.eq.bands_db[0] = -15.0;
        s.eq.level_db = 6.0;
        assert!((eq_gain_at(&s, EQ_BANDS_HZ[0]) - (-15.0 + 6.0)).abs() < 0.3);
        assert!((eq_gain_at(&s, 2_000.0) - 6.0).abs() < 0.3);
    }

    #[test]
    fn the_summed_response_lands_on_each_slider_at_its_centre() {
        // ADR 0043: for random slider sets, the summed response at each centre reads its slider.
        let mut seed = 0x5EED_0043u64;
        let mut next = move || {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as f32 / (1u64 << 31) as f32
        };
        for _ in 0..40 {
            let sliders: [f32; EQ_BANDS] = std::array::from_fn(|_| (next() * 2.0 - 1.0) * EQ_RANGE_DB);
            let gains = eq_prewarp(SR, &sliders);
            assert!(gains.iter().all(|g| g.abs() <= EQ_PREWARP_LIMIT_DB + 1e-3), "{gains:?}");
            for (i, &hz) in EQ_BANDS_HZ.iter().enumerate() {
                let at: f32 = (0..EQ_BANDS).map(|j| eq_band(SR, j, gains[j]).magnitude_db(SR, hz)).sum();
                assert!((at - sliders[i]).abs() < 0.1, "band {hz} Hz reads {at} for {}", sliders[i]);
            }
        }
    }

    #[test]
    fn a_full_boost_stays_bounded() {
        // Every slider at +15 and at -15: the summed response over the audible range.
        for sign in [1.0f32, -1.0] {
            let gains = eq_prewarp(SR, &[sign * EQ_RANGE_DB; EQ_BANDS]);
            let peak = (0..=400)
                .map(|k| 20.0 * 1000f32.powf(k as f32 / 400.0))
                .map(|f| (0..EQ_BANDS).map(|j| eq_band(SR, j, gains[j]).magnitude_db(SR, f)).sum::<f32>())
                .fold(0.0f32, |m, v| m.max(v * sign));
            assert!(peak < 30.0, "{sign}: {peak} dB");
        }
    }

    #[test]
    fn a_flat_eq_that_is_on_is_a_bit_exact_bypass() {
        let mut s = Settings::default();
        s.eq.on = true;
        let mut board = Board::new(SR);
        board.set_block(&s);
        for i in 0..4_800 {
            let x = 0.3 * (TAU * 97.0 * i as f32 / SR).sin();
            let mut frame = [x];
            board.process(&mut frame);
            assert_eq!(frame[0].to_bits(), x.to_bits(), "sample {i}");
        }
    }

    #[test]
    fn the_order_changes_the_sound() {
        use crate::chain::moved;
        // Drive into the EQ's deep cut at 40 Hz isn't the same as the cut into the drive.
        let mut s = Settings::default();
        s.drive.on = true;
        s.drive.drive = 0.8;
        s.eq.on = true;
        s.eq.bands_db[0] = -15.0;
        let run_with = |order: &Order| {
            let mut board = Board::new(SR);
            board.set_block(&s);
            board.set_order(&(*order).into());
            run(&mut board, 1.0, 55.0)
        };
        let normal = run_with(&DEFAULT_ORDER);
        let eq_first = run_with(&moved(&DEFAULT_ORDER.into(), 6, 0).order);
        let diff: f32 = normal.iter().zip(&eq_first).map(|(a, b)| (a - b).abs()).sum::<f32>() / normal.len() as f32;
        assert!(diff > 0.01, "{diff}");
    }

    #[test]
    fn changing_the_order_fades_instead_of_clicking() {
        use crate::chain::moved;
        let mut s = Settings::default();
        s.drive.on = true;
        s.drive.drive = 0.8;
        s.eq.on = true;
        s.eq.bands_db[0] = -15.0;
        let mut board = Board::new(SR);
        board.set_block(&s);
        let mut prev = 0.0;
        let mut worst = 0.0f32;
        let mut quietest = f32::MAX;
        for i in 0..48_000 {
            if i == 20_000 {
                board.set_order(&moved(&DEFAULT_ORDER.into(), 6, 0));
            }
            let mut x = [0.3 * (TAU * 60.0 * i as f32 / SR).sin()];
            board.process(&mut x);
            worst = worst.max((x[0] - prev).abs());
            prev = x[0];
            if (20_000..20_000 + 480).contains(&i) {
                quietest = quietest.min(x[0].abs());
            }
        }
        assert!(worst < 0.1, "{worst}");
        // It went through silence on the way, and ended up in the new order.
        assert!(quietest < 1e-3, "{quietest}");
        assert_eq!(board.order()[0], Pedal::Eq);
    }

    #[test]
    fn with_every_pedal_off_the_order_swaps_at_once_and_stays_bit_exact() {
        use crate::chain::moved;
        let mut board = Board::new(SR);
        board.set_order(&moved(&DEFAULT_ORDER.into(), 6, 0));
        assert_eq!(board.order()[0], Pedal::Eq);
        for i in 0..2_000 {
            let x = note(i, 55.0);
            let mut y = [x, -x];
            board.process(&mut y);
            assert_eq!(y, [x, -x]);
        }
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
        s.comp.input_db = 24.0;
        s.comp.ratio = 20.0;
        s.comp.attack_ms = 0.1;
        s.drive.drive = 1.0;
        s.filter.res = 1.0;
        s.filter.sens = 1.0;
        s.filter.decay_ms = 20.0;
        s.drive.bass_db = 12.0;
        s.drive.presence_db = 12.0;
        s.chorus.low_filter = 1.0;
        s.delay.feedback = 1.0;
        s.delay.mix = 1.0;
        s.chorus.depth = 1.0;
        s.eq = EqSettings { on: true, bands_db: [EQ_RANGE_DB; EQ_BANDS], level_db: EQ_RANGE_DB };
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
                // Every boost at its top stacks up to about 40 dB of gain: loud, but bounded.
                assert!(v.abs() < 1_000.0, "{v} at {i}");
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

#[cfg(test)]
mod split_tests {
    use super::*;
    use crate::chain::Pedal::*;

    const SR: f32 = 48_000.0;

    /// A board with `order`, with the effects in `path_b` slots on path B.
    fn board_with(order: [Pedal; 7], path_b: &[usize], s: &Settings) -> Board {
        let mut layout: Layout = order.into();
        for &slot in path_b {
            layout.path_b[slot] = true;
        }
        let mut board = Board::new(SR);
        board.set_block(s);
        board.set_order(&layout);
        board
    }

    /// Settings with the Split on, in the given mode, and the Merge's controls as they are.
    fn split_on(crossover: bool, freq_hz: f32) -> Settings {
        let mut s = Settings::default();
        s.split.on = true;
        s.split.crossover = crossover;
        s.split.freq_hz = freq_hz;
        s
    }

    /// `seconds` of a sine, mono, out of `board`.
    fn sine(board: &mut Board, freq: f32, amp: f32, seconds: f32) -> Vec<f32> {
        (0..(seconds * SR) as usize)
            .map(|i| {
                let mut x = [amp * (TAU * freq * i as f32 / SR).sin()];
                board.process(&mut x);
                x[0]
            })
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    /// The last 0.2 s of a run, once the board has settled.
    fn settled(x: &[f32]) -> &[f32] {
        &x[x.len() - 9_600..]
    }

    #[test]
    fn the_crossover_adds_back_up_flat_at_every_frequency() {
        for freq in [40.0, 80.0, 120.0, 250.0, 600.0, 2_000.0] {
            let mut board = board_with([Split, Drive, Merge, Comp, Oct, Eq, Delay], &[], &split_on(true, 120.0));
            let out = sine(&mut board, freq, 0.3, 0.6);
            let ratio = rms(settled(&out)) / (0.3 / 2f32.sqrt());
            assert!((ratio - 1.0).abs() < 0.01, "{freq} Hz: {ratio}");
        }
    }

    #[test]
    fn both_paths_at_0_db_add_back_to_the_input_with_no_latency() {
        let mut board = board_with([Split, Drive, Merge, Comp, Oct, Eq, Delay], &[1], &split_on(false, 120.0));
        let input: Vec<f32> = (0..24_000).map(|i| 0.3 * (TAU * 220.0 * i as f32 / SR).sin()).collect();
        let out: Vec<f32> = input
            .iter()
            .map(|&x| {
                let mut y = [x];
                board.process(&mut y);
                y[0]
            })
            .collect();
        // Sample for sample from the start (after the board's first fade-in), so no delay.
        for i in 9_600..input.len() {
            assert!((out[i] - input[i]).abs() < 1e-5, "{i}: {} vs {}", out[i], input[i]);
        }
    }

    #[test]
    fn a_split_that_is_off_is_a_bit_exact_bypass() {
        let mut s = Settings::default();
        s.merge.on = true;
        s.merge.level_b_db = -20.0;
        s.merge.flip_b = true;
        // Every effect off, the Merge on and its paths set, but the Split is off: one straight path.
        let mut board = board_with([Split, Drive, Merge, Comp, Oct, Eq, Delay], &[1, 2], &s);
        for i in 0..6_000 {
            let x = 0.5 * (TAU * 55.0 * i as f32 / SR).sin();
            let mut y = [x, -x];
            board.process(&mut y);
            assert_eq!(y, [x, -x]);
        }
    }

    #[test]
    fn an_effect_on_path_b_leaves_the_lows_on_path_a_alone() {
        // Drive on a 30 Hz tone: on path A (the lows) it changes the tone, on B (the highs) it
        // hardly touches it, since the crossover at 120 Hz keeps the tone out of B.
        let mut s = split_on(true, 120.0);
        s.drive.on = true;
        s.drive.drive = 0.6;
        let mut baseline = board_with([Split, Merge, Comp, Oct, Eq, Delay, Chorus], &[], &split_on(true, 120.0));
        let base = sine(&mut baseline, 30.0, 0.3, 0.6);
        let mut lane_a = board_with([Split, Drive, Merge, Comp, Oct, Eq, Delay], &[], &s);
        let on_a = sine(&mut lane_a, 30.0, 0.3, 0.6);
        let mut lane_b = board_with([Split, Drive, Merge, Comp, Oct, Eq, Delay], &[1], &s);
        let on_b = sine(&mut lane_b, 30.0, 0.3, 0.6);
        let change = |x: &[f32]| -> f32 { settled(x).iter().zip(settled(&base)).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max) };
        let (a, b) = (change(&on_a), change(&on_b));
        assert!(a > 0.02, "drive on the lows should change them: {a}");
        assert!(b < a / 3.0, "drive on the highs should barely touch the lows: {b} vs {a}");
    }

    #[test]
    fn merge_levels_set_each_path() {
        let mut s = split_on(false, 120.0);
        s.merge.on = true;
        s.merge.level_b_db = -60.0;
        let mut board = board_with([Split, Merge, Comp, Oct, Eq, Delay, Chorus], &[], &s);
        // Both at 0 dB gives the input. With B at -60 dB only half of it is left, path A's.
        let out = sine(&mut board, 220.0, 0.3, 0.6);
        let ratio = rms(settled(&out)) / (0.3 / 2f32.sqrt());
        assert!((ratio - 0.5).abs() < 0.01, "{ratio}");
    }

    #[test]
    fn the_phase_flip_inverts_path_b() {
        // Crossover, B flipped: a tone well above the crossover comes through B only, inverted.
        let mut s = split_on(true, 120.0);
        s.merge.on = true;
        s.merge.flip_b = true;
        let mut board = board_with([Split, Merge, Comp, Oct, Eq, Delay, Chorus], &[], &s);
        let out = sine(&mut board, 1_000.0, 0.3, 0.6);
        let x: Vec<f32> = (0..out.len()).map(|i| 0.3 * (TAU * 1_000.0 * i as f32 / SR).sin()).collect();
        let dot: f32 = settled(&out).iter().zip(settled(&x)).map(|(a, b)| a * b).sum();
        assert!(dot < 0.0, "flipped B should oppose the input: {dot}");
    }

    #[test]
    fn a_merge_pan_places_each_path_in_stereo() {
        // Both paths carry the same tone. Path A panned fully left, B in the middle: the left
        // channel carries both, the right only B.
        let mut s = split_on(false, 120.0);
        s.merge.on = true;
        s.merge.pan_a = -1.0;
        let mut board = board_with([Split, Merge, Comp, Oct, Eq, Delay, Chorus], &[], &s);
        let (mut left, mut right) = (Vec::new(), Vec::new());
        for i in 0..24_000 {
            let x = 0.3 * (TAU * 220.0 * i as f32 / SR).sin();
            let mut y = [x, x];
            board.process(&mut y);
            left.push(y[0]);
            right.push(y[1]);
        }
        let ratio = rms(&settled(&right).to_vec()) / rms(settled(&left));
        assert!((ratio - 0.5).abs() < 0.02, "{ratio}");
    }

    #[test]
    fn moving_an_effect_to_the_other_path_fades_instead_of_clicking() {
        use crate::chain::toggled;
        let mut s = split_on(true, 120.0);
        s.drive.on = true;
        s.drive.drive = 0.8;
        let layout: Layout = [Split, Drive, Merge, Comp, Oct, Eq, Delay].into();
        let mut board = Board::new(SR);
        board.set_block(&s);
        board.set_order(&layout);
        let mut prev = 0.0;
        let mut worst = 0.0f32;
        let mut quietest = f32::MAX;
        for i in 0..48_000 {
            if i == 20_000 {
                board.set_order(&toggled(&layout, 1));
            }
            let mut x = [0.3 * (TAU * 60.0 * i as f32 / SR).sin()];
            board.process(&mut x);
            worst = worst.max((x[0] - prev).abs());
            prev = x[0];
            if (20_000..20_000 + 480).contains(&i) {
                quietest = quietest.min(x[0].abs());
            }
        }
        assert!(worst < 0.1, "{worst}");
        assert!(quietest < 1e-3, "{quietest}");
    }

    #[test]
    fn the_split_and_merge_are_each_a_pedal_on_the_board() {
        // Each is a slot like any other effect: the picker can put it anywhere.
        let layout: Layout = [Split, Drive, Merge, Comp, Oct, Eq, Delay].into();
        assert_eq!(crate::chain::paths_of(&layout.order), Some((0, Some(2))));
        assert_eq!(Pedal::from_index(17), Some(Split));
        assert_eq!(Pedal::from_index(18), Some(Merge));
    }
}

#[cfg(test)]
mod builtin_tuner_tests {
    use super::*;
    use crate::chain::{Layout, DEFAULT_ORDER};
    use std::f32::consts::TAU;

    const SR: f32 = 48_000.0;

    fn low_e(i: usize) -> f32 {
        0.3 * (TAU * 41.2 * i as f32 / SR).sin() + 0.1 * (TAU * 82.4 * i as f32 / SR).sin()
    }

    /// Runs a second of a low E through `board`, a chunk at a time, and returns the output.
    fn play(board: &mut Board, start: usize) -> Vec<f32> {
        let mut out = vec![];
        for c in 0..(SR as usize / CHUNK) {
            let mut frames = [[0.0f32; MAX_CHANNELS]; CHUNK];
            for (t, f) in frames.iter_mut().enumerate() {
                f[0] = low_e(start + c * CHUNK + t);
            }
            board.process_chunk(&mut frames, 1);
            out.extend(frames.iter().map(|f| f[0]));
        }
        out
    }

    #[test]
    fn the_tuner_is_built_in_and_needs_no_slot() {
        let mut s = Settings::default();
        s.tuner.on = true;
        s.tuner.mute = true;
        let mut board = Board::new(SR);
        board.set_block(&s);
        assert!(!DEFAULT_ORDER.contains(&Pedal::Tuner));
        let out = play(&mut board, 0);
        assert!((board.readout().tuner_hz - 41.2).abs() < 0.3, "{}", board.readout().tuner_hz);
        // MUTE silences the board once its 10 ms fade is through.
        assert!(out[SR as usize / 2..].iter().all(|v| *v == 0.0));
        // THRU lets the bass through untouched.
        s.tuner.mute = false;
        board.set_block(&s);
        let out = play(&mut board, SR as usize);
        assert!(out.iter().enumerate().all(|(i, v)| *v == low_e(SR as usize + i)));
    }

    /// A stiff string: harmonic k at k * hz * sqrt(1 + b k^2), harmonics at 1/k, the
    /// fundamental at 0.4, and white noise at `noise` times the signal's RMS (fixed seed).
    fn stiff_string(hz: f32, b: f32, noise: f32, start: usize, count: usize) -> Vec<f32> {
        let clean: Vec<f32> = (start..start + count)
            .map(|i| {
                let t = i as f32 / SR;
                let mut v = 0.0;
                for k in 1..=8 {
                    let kf = k as f32;
                    let level = if k == 1 { 0.4 } else { 1.0 };
                    v += level / kf * (TAU * kf * hz * (1.0 + b * kf * kf).sqrt() * t).sin();
                }
                0.2 * v
            })
            .collect();
        let rms = (clean.iter().map(|s| s * s).sum::<f32>() / clean.len() as f32).sqrt();
        let mut state = 987_654_321u32;
        clean
            .iter()
            .map(|&s| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let u = (state >> 8) as f32 / (1 << 24) as f32 - 0.5;
                s + noise * rms * u * 12f32.sqrt()
            })
            .collect()
    }

    /// Runs `x` through a tuner on a board a chunk at a time and returns the board's readout
    /// at the end.
    fn run_tuner(x: &[f32], reference_hz: f32) -> Readout {
        let mut s = Settings::default();
        s.tuner.on = true;
        s.tuner.mute = false;
        s.tuner.reference_hz = reference_hz;
        let mut board = Board::new(SR);
        board.set_block(&s);
        for chunk in x.chunks(CHUNK) {
            let mut frames = [[0.0f32; MAX_CHANNELS]; CHUNK];
            for (f, &v) in frames.iter_mut().zip(chunk) {
                f[0] = v;
            }
            board.process_chunk(&mut frames, 1);
        }
        board.readout()
    }

    fn cents(a: f32, b: f32) -> f32 {
        1200.0 * (a / b).log2()
    }

    #[test]
    fn the_stretch_fit_reads_a_stiff_string_within_a_tenth_of_a_cent() {
        // The fast needle reads a stiff string sharp (ADR 0049); the fit's number doesn't.
        for hz in [30.87f32, 41.20, 82.41] {
            let x = stiff_string(hz, 2e-4, 0.03, 0, SR as usize * 3);
            let r = run_tuner(&x, 440.0);
            assert!(cents(r.tuner_fit_hz, hz).abs() < 0.1, "{hz} Hz: fit {:+.3} cents", cents(r.tuner_fit_hz, hz));
            assert!(cents(r.tuner_hz, hz) > 3.0, "{hz} Hz: the needle should still read the stiffness sharp");
        }
    }

    #[test]
    fn the_stretch_fit_holds_back_until_a_note_has_held_for_0_4_s() {
        let x = stiff_string(41.20, 2e-4, 0.03, 0, (SR * 0.3) as usize);
        let r = run_tuner(&x, 440.0);
        assert!(r.tuner_hz > 0.0, "the needle has the note");
        assert_eq!(r.tuner_fit_hz, 0.0, "no fit before a full window");
    }

    #[test]
    fn the_reference_pitch_moves_the_cents_not_the_detector() {
        let x = stiff_string(41.20, 0.0, 0.0, 0, SR as usize * 3);
        let a = run_tuner(&x, 440.0);
        let b = run_tuner(&x, 442.0);
        // The same note reads the same frequency; the reference only changes its distance.
        assert!((a.tuner_hz - b.tuner_hz).abs() < 1e-3, "{} vs {}", a.tuner_hz, b.tuner_hz);
        assert_eq!(b.tuner_reference_hz, 442.0);
    }

    #[test]
    fn a_quiet_note_with_noise_reads_within_half_a_cent_after_the_lock() {
        // A tenth of the level of the test above, the same noise.
        let x: Vec<f32> = stiff_string(41.20, 2e-4, 0.03, 0, SR as usize * 3).iter().map(|s| s * 0.1).collect();
        let r = run_tuner(&x, 440.0);
        assert!(r.tuner_fit_hz > 0.0, "a fit");
        assert!(cents(r.tuner_fit_hz, 41.20).abs() < 0.5, "{:+.3} cents", cents(r.tuner_fit_hz, 41.20));
    }

    #[test]
    fn the_fit_is_cleared_when_the_tuner_turns_off() {
        let x = stiff_string(41.20, 2e-4, 0.03, 0, SR as usize * 2);
        let mut s = Settings::default();
        s.tuner.on = true;
        s.tuner.mute = false;
        let mut board = Board::new(SR);
        board.set_block(&s);
        for chunk in x.chunks(CHUNK) {
            let mut frames = [[0.0f32; MAX_CHANNELS]; CHUNK];
            for (f, &v) in frames.iter_mut().zip(chunk) {
                f[0] = v;
            }
            board.process_chunk(&mut frames, 1);
        }
        assert!(board.readout().tuner_fit_hz > 0.0);
        s.tuner.on = false;
        board.set_block(&s);
        assert_eq!(board.readout().tuner_fit_hz, 0.0);
    }

    #[test]
    fn a_board_saved_with_the_tuner_in_a_slot_leaves_that_slot_empty() {
        // A board from before ADR 0026, with the Tuner pedal in slot 1 and the tuner off.
        let mut board = Board::new(SR);
        board.set_order(&Layout::from([Pedal::Tuner, Pedal::Oct, Pedal::Drive, Pedal::Filter, Pedal::Chorus, Pedal::Delay, Pedal::Eq]));
        let out = play(&mut board, 0);
        assert!(out.iter().enumerate().all(|(i, v)| *v == low_e(i)), "the empty slot passes the bass through bit for bit");
        // Turned on, the tuner still works, from the input, not the slot.
        let mut s = Settings::default();
        s.tuner.on = true;
        board.set_block(&s);
        play(&mut board, SR as usize);
        assert!((board.readout().tuner_hz - 41.2).abs() < 0.3);
    }
}



/// The delay's behaviour (ADR 0042): the old sound's levels, the low cut, the brigade, ducking,
/// tempo sync and the modulation. Measured on the board with only the delay on.
#[cfg(test)]
mod delay_tests {
    use super::*;
    use std::f32::consts::TAU;

    const SR: f32 = 48_000.0;

    /// A board with only the delay on, after a second of silence so the time has glided.
    fn delay_board(s: &mut Settings, tempo: Option<f64>) -> Board {
        s.delay.on = true;
        let mut board = Board::new(SR);
        board.set_tempo(tempo);
        board.set_block(s);
        // Three seconds, so the time has glided to its target and the wobble has moved on.
        for _ in 0..(3.0 * SR) as usize {
            board.process(&mut [0.0]);
        }
        board
    }

    /// The wet signal: the board's output minus its dry input, which it always adds (the delay
    /// adds its echoes to the dry).
    fn run(board: &mut Board, x: &[f32]) -> Vec<f32> {
        x.iter()
            .map(|&v| {
                let mut f = [v];
                board.process(&mut f);
                f[0] - v
            })
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
    }

    fn burst(f: f32, amp: f32, burst_s: f32, total_s: f32) -> Vec<f32> {
        let b = (burst_s * SR) as usize;
        (0..(total_s * SR) as usize).map(|i| if i < b { amp * (TAU * f * i as f32 / SR).sin() } else { 0.0 }).collect()
    }

    /// The level of the repeat `k` (1-based) in dB against the burst's rms.
    fn repeat_db(wet: &[f32], time_ms: f32, k: usize, burst_s: f32, amp: f32) -> f32 {
        let t = (time_ms * 0.001 * SR) as usize * k;
        let e = (t + (burst_s * SR) as usize).min(wet.len());
        20.0 * (rms(&wet[t..e]) / (amp / 2f32.sqrt())).max(1e-9).log10()
    }

    /// Rising zero crossings' deviation from `f_nom`, in cents: (peak, rms).
    fn cents(wet: &[f32], from: usize, f_nom: f32) -> (f32, f32) {
        let mut prev: Option<f64> = None;
        let (mut peak, mut sq, mut n) = (0f32, 0f64, 0usize);
        for i in from.max(1)..wet.len() {
            if wet[i - 1] < 0.0 && wet[i] >= 0.0 {
                let t = (i - 1) as f64 + (-wet[i - 1] / (wet[i] - wet[i - 1])) as f64;
                if let Some(tp) = prev {
                    let c = 1200.0 * ((SR as f64 / (t - tp)) / f_nom as f64).log2();
                    peak = peak.max(c.abs() as f32);
                    sq += c * c;
                    n += 1;
                }
                prev = Some(t);
            }
        }
        (peak, (sq / n.max(1) as f64).sqrt() as f32)
    }

    fn impulse_wet(s: &mut Settings, tempo: Option<f64>, seconds: f32) -> Vec<f32> {
        let mut board = delay_board(s, tempo);
        let mut x = vec![0.0f32; (seconds * SR) as usize];
        x[0] = 1.0;
        run(&mut board, &x)
    }

    #[test]
    fn the_default_repeats_keep_the_old_sound_per_lap() {
        let mut s = Settings::default();
        s.delay.feedback = 0.6;
        s.delay.mix = 1.0;
        let amp = 0.5;
        let mut board = delay_board(&mut s, None);
        let wet = run(&mut board, &burst(1000.0, amp, 0.1, 4.0));
        let levels: Vec<f32> = (1..=8).map(|k| repeat_db(&wet, 380.0, k, 0.1, amp)).collect();
        // Feedback 0.6 alone is -4.4 dB per lap; the loop's tone at 1 kHz adds a little (the
        // board measured -4.7 dB on average before the ducking, the low cut and the rest).
        let step = (levels[7] - levels[0]) / 7.0;
        assert!((-5.2..-4.2).contains(&step), "{step} {levels:?}");
    }

    #[test]
    fn the_low_cut_thins_the_repeats_and_flat_keeps_them() {
        let amp = 0.5;
        let level_at = |cut: f32, hz: f32| {
            let mut s = Settings::default();
            s.delay.feedback = 0.6;
            s.delay.mix = 1.0;
            s.delay.low_cut_hz = cut;
            let mut board = delay_board(&mut s, None);
            let wet = run(&mut board, &burst(hz, amp, 0.2, 1.6));
            repeat_db(&wet, 380.0, 3, 0.2, amp)
        };
        // A 41 Hz low E keeps most of its level with the 40 Hz cut, and a 100 Hz cut takes it down.
        assert!(level_at(20.0, 41.0) - level_at(100.0, 41.0) > 15.0);
        assert!((level_at(20.0, 110.0) - level_at(40.0, 110.0)).abs() < 1.0);
    }

    #[test]
    fn ducking_turns_the_repeats_down_while_the_bass_plays() {
        let note = burst(110.0, 0.3, 1.5, 3.0);
        let during = |duck: bool| {
            let mut s = Settings::default();
            s.delay.feedback = 0.6;
            s.delay.mix = 1.0;
            s.delay.duck = duck;
            let mut board = delay_board(&mut s, None);
            let wet = run(&mut board, &note);
            rms(&wet[(1.0 * SR) as usize..(1.2 * SR) as usize])
        };
        let drop = 20.0 * (during(true) / during(false)).log10();
        // Depth 0.6 is -8 dB at full level.
        assert!((-9.0..-7.0).contains(&drop), "{drop}");
    }

    #[test]
    fn tempo_sync_lands_a_dotted_eighth_on_the_grid() {
        let mut s = Settings::default();
        s.delay.sync = true;
        s.delay.sync_beats = 0.75;
        s.delay.feedback = 0.0;
        s.delay.mix = 1.0;
        s.delay.wobble = 0.0;
        let wet = impulse_wet(&mut s, Some(120.0), 1.0);
        let peak = wet.iter().enumerate().skip(1).max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).unwrap().0;
        // 120 BPM dotted eighth is 375 ms = 18000 samples.
        assert!((peak as i32 - 18_000).abs() <= 2, "{peak}");
    }

    #[test]
    fn tempo_sync_without_a_host_tempo_uses_the_time_knob() {
        let mut s = Settings::default();
        s.delay.sync = true;
        s.delay.time_ms = 100.0;
        s.delay.feedback = 0.0;
        s.delay.mix = 1.0;
        s.delay.wobble = 0.0;
        let wet = impulse_wet(&mut s, None, 0.5);
        let peak = wet.iter().enumerate().skip(1).max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).unwrap().0;
        assert!((peak as i32 - 4_800).abs() <= 2, "{peak}");
    }

    #[test]
    fn the_delay_reaches_two_seconds() {
        let mut s = Settings::default();
        s.delay.time_ms = MAX_DELAY_MS;
        s.delay.feedback = 0.0;
        s.delay.mix = 1.0;
        s.delay.wobble = 0.0;
        let mut board = delay_board(&mut s, None);
        let mut x = vec![0.0f32; (2.5 * SR) as usize];
        x[0] = 1.0;
        let wet = run(&mut board, &x);
        let peak = wet.iter().enumerate().skip(1).max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).unwrap().0;
        assert!((peak as i32 - 96_000).abs() <= 2, "{peak}");
    }

    #[test]
    fn the_wobble_scale_turns_the_pitch_drift_off() {
        let tone: Vec<f32> = (0..(6.0 * SR) as usize).map(|i| 0.5 * (TAU * 110.0 * i as f32 / SR).sin()).collect();
        let pitch = |wobble: f32| {
            let mut s = Settings::default();
            s.delay.feedback = 0.0;
            s.delay.mix = 1.0;
            s.delay.wobble = wobble;
            let mut board = delay_board(&mut s, None);
            cents(&run(&mut board, &tone), (0.6 * SR) as usize, 110.0).0
        };
        assert!(pitch(0.0) < 0.2, "{}", pitch(0.0));
        assert!(pitch(1.0) > 5.0, "{}", pitch(1.0));
    }

    #[test]
    fn modulation_peaks_match_the_formula_in_cents() {
        let tone: Vec<f32> = (0..(8.0 * SR) as usize).map(|i| 0.5 * (TAU * 110.0 * i as f32 / SR).sin()).collect();
        let mut s = Settings::default();
        s.delay.feedback = 0.0;
        s.delay.mix = 1.0;
        s.delay.wobble = 0.0;
        s.delay.mod_ms = 0.5;
        s.delay.mod_hz = 2.0;
        let mut board = delay_board(&mut s, None);
        let peak = cents(&run(&mut board, &tone), (0.6 * SR) as usize, 110.0).0;
        // 1200 / ln 2 × depth (in s) × 2 pi × rate.
        let analytic = 1200.0 / std::f32::consts::LN_2 * 0.5 * 0.001 * TAU * 2.0;
        assert!((peak - analytic).abs() / analytic < 0.05, "{peak} vs {analytic}");
    }

    #[test]
    fn the_bbd_darkens_the_repeats_and_the_digital_line_does_not() {
        let share_above_2k = |bbd: bool| {
            let mut s = Settings::default();
            s.delay.feedback = 0.6;
            s.delay.mix = 1.0;
            s.delay.bbd = bbd;
            let wet = impulse_wet(&mut s, None, 3.0);
            let w = &wet[(0.6 * SR) as usize..];
            let mut hp = Biquad::new(Coeffs::highpass(SR, 2000.0, 0.707));
            let high: f32 = w.iter().map(|&v| hp.process(v)).map(|v| v * v).sum();
            let all: f32 = w.iter().map(|v| v * v).sum();
            high / all.max(1e-12)
        };
        assert!(share_above_2k(true) < 0.6 * share_above_2k(false));
    }

    #[test]
    fn the_bbd_keeps_its_level() {
        // A bass pluck's worth of repeats: the level of the whole tail is what matters here.
        let level = |bbd: bool| {
            let mut s = Settings::default();
            s.delay.feedback = 0.6;
            s.delay.mix = 1.0;
            s.delay.bbd = bbd;
            let mut board = delay_board(&mut s, None);
            let wet = run(&mut board, &burst(110.0, 0.5, 0.3, 4.0));
            rms(&wet[(0.6 * SR) as usize..])
        };
        let db = 20.0 * (level(true) / level(false)).log10();
        assert!(db.abs() < 1.5, "{db}");
    }
}

/// Gain staging (ADR 0052): each nonlinear pedal keeps its level slope, and the bypass is unity.
#[cfg(test)]
mod gain_staging_tests {
    use super::*;
    use crate::chain::{Layout, Pedal};
    use std::f32::consts::TAU;

    const SR: f32 = 48_000.0;
    const FUNDAMENTAL: f32 = 55.0;
    const DEFAULT: [Pedal; 7] = [Pedal::Comp, Pedal::Oct, Pedal::Drive, Pedal::Filter, Pedal::Chorus, Pedal::Delay, Pedal::Eq];

    /// (gain dB, output RMS dBFS) for a sine at `peak_db` through `order`, measured over the
    /// second second, after one second to settle.
    fn run(order: [Pedal; 7], edit: impl Fn(&mut Settings), peak_db: f32) -> (f32, f32) {
        let mut s = Settings::default();
        edit(&mut s);
        let mut board = Board::new(SR);
        board.set_order(&Layout::from(order));
        board.set_block(&s);
        let amp = 10f32.powf(peak_db / 20.0);
        let mut out = Vec::new();
        for i in 0..(2.0 * SR) as usize {
            let x = amp * (TAU * FUNDAMENTAL * i as f32 / SR).sin();
            let mut y = [x];
            board.process(&mut y);
            if i >= SR as usize {
                out.push(y[0] as f64);
            }
        }
        let out_rms = (out.iter().map(|v| v * v).sum::<f64>() / out.len() as f64).sqrt();
        let in_rms = amp as f64 / 2f64.sqrt();
        let db = |g: f64| (20.0 * g.max(1e-12).log10()) as f32;
        (db(out_rms) - db(in_rms), db(out_rms))
    }

    #[test]
    fn bypass_is_unity_at_every_level() {
        for peak in [-36.0, -24.0, -18.0, -12.0, -6.0] {
            let (gain, _) = run(DEFAULT, |_| {}, peak);
            assert!(gain.abs() < 0.01, "bypass gain {gain} dB at {peak} dBFS");
        }
    }

    #[test]
    fn the_compressor_adds_gain_when_quiet_and_takes_it_back_when_hot() {
        let on = |s: &mut Settings| s.comp.on = true;
        let (quiet, _) = run(DEFAULT, on, -36.0);
        let (hot, _) = run(DEFAULT, on, -6.0);
        assert!(quiet - hot > 15.0, "the compressor's slope is {} dB", quiet - hot);
    }

    #[test]
    fn a_fuzz_sets_its_own_output_level() {
        let order = [Pedal::Fuzz, Pedal::Oct, Pedal::Drive, Pedal::Filter, Pedal::Chorus, Pedal::Delay, Pedal::Eq];
        let on = |s: &mut Settings| s.fuzz.on = true;
        let (_, quiet_out) = run(order, on, -36.0);
        let (_, hot_out) = run(order, on, -6.0);
        // The input is 30 dB louder at the hot end, but the fuzz's output moves by under 12 dB.
        assert!((hot_out - quiet_out).abs() < 12.0, "fuzz output moved {} dB", hot_out - quiet_out);
    }
}
