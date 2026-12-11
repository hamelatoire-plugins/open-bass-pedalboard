use nice_plug::prelude::*;
use nice_plug_egui::EguiEditorState;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};

mod editor;
// The update notice (ADR 0051): opt-in, off by default, one request a day at most.
pub mod update_check;
pub mod amp;
pub mod analogue;
pub mod analyzer;
pub mod auto_gain;
pub mod output_tools;
pub mod convolver;
pub mod engine;
pub mod ir;
pub mod loading;
pub mod nam;
pub mod resample;
pub mod chain;
pub mod effects;
pub mod multiband;
pub mod pitch;
// The pitch shifter (ADR 0057): tracker-guided TD-PSOLA, beside the tuner's `pitch.rs`.
pub mod pitch_shift;
// The tuner's stretch fit (ADR 0049): beside `pitch.rs` and `analyzer.rs`, which stay unchanged.
pub mod stretch_fit;
pub mod layout;
pub mod pages;
pub mod dsp;
pub mod pedals;
pub mod preset_menu;
pub mod user_presets;
// The factory presets, shipped beside the user's (ADR 0063).
pub mod factory_presets;
// The bitcrusher's DSP (ADR 0025), copied unchanged from Open Bitcrusher.
pub mod crusher;
pub mod filter;
pub mod quantize;
pub mod cabinet;
// The bass overdrive (ADR 0072): a stompbox with dry lows, beside the amp drive and the fuzz.
pub mod bass_overdrive;
// 2x oversampling for the overdrive and fuzz clippers (ADR 0053).
pub mod oversampling;
// Sessions and presets across versions (ADR 0070): test-only checks, nothing here ships.
#[cfg(test)]
mod session_tests;

// Host compatibility checks (ADR 0069): test-only, not part of the plugin.
#[cfg(test)]
mod host_tests;
// Other-platforms measurements (ADR 0071): test-only, nothing here ships.
#[cfg(test)]
mod platforms_research;
// Flip-top amp prototype (ADR 0077): test-only, nothing here ships.
#[cfg(test)]
mod fliptop_research;
// Test-only tone preamp prototype (ADR 0076): nothing here ships.
#[cfg(test)]
mod tone_preamp_research;
// Expression pedal mapping (ADR 0060): the source, the calibration and the target table.
pub mod expression;
// Keyboard control and contrast arithmetic for the editor (ADR 0068).
pub mod accessibility;
// Test-only prototypes for ADR 0061 (scenes and snapshots); not built into the plugin.
pub mod scenes;
pub mod ab;
// The starting board (ADR 0054): test-only pin of the default order.
#[cfg(test)]
mod starting_board_tests;
// MIDI control (ADR 0059): footswitch CCs, MIDI Learn and program change.
pub mod midi;

use bass_overdrive::BassOverdriveSettings;
use output_tools::OutputToolSettings;
use pedals::{
    Board, CabSettings, MultibandSettings, ChorusSettings, CompSettings, DelaySettings, DriveSettings, EqSettings, FilterSettings, FlangerSettings, NamSettings,
    BitcrusherSettings, DiSettings, FreezeSettings, FuzzSettings, GateMains, GateSettings, GATE_SILENCE_DB, MergeSettings, OctSettings, PhaserSettings, ReverbSettings, Settings,
    PitchSettings, SplitSettings, SynthSettings, TremoloLows, TremoloSettings, TremoloShape, TremoloStereo, TremoloSync, TunerSettings, WahSettings,
    COMP_RATIOS, EQ_BANDS, EQ_RANGE_DB, MAX_CHANNELS, MAX_DELAY_MS, NAM_MAX_HZ, NAM_MIN_HZ, SPLIT_MAX_HZ, SPLIT_MIN_HZ, TREMOLO_RATE_HZ,
};

/// The meters' floor, in dB.
pub const FLOOR_DB: f32 = -120.0;

pub fn gain_to_db(gain: f32) -> f32 {
    if gain > 0.0 {
        (20.0 * gain.log10()).max(FLOOR_DB)
    } else {
        FLOOR_DB
    }
}

/// What the audio thread hands to the editor.
pub struct Shared {
    /// The peak of each input and output channel since the editor last read it, in dB.
    pub input_peak: [AtomicF32; MAX_CHANNELS],
    pub output_peak: [AtomicF32; MAX_CHANNELS],
    /// The compressor's gain reduction at the end of the last block, in dB (0 or below).
    pub comp_reduction_db: AtomicF32,
    /// The multiband compressor's low and high band reduction, in dB (ADR 0056).
    pub multiband_reduction_db: [AtomicF32; 2],
    /// The envelope filter's cutoff at the end of the last block, in Hz.
    pub filter_cutoff_hz: AtomicF32,
    pub channels: AtomicUsize,
    /// What the new effects show (ADR 0018), at the end of the last block.
    pub tuner_hz: AtomicF32,
    pub tuner_fit_hz: AtomicF32,
    pub tuner_reference_hz: AtomicF32,
    pub synth_hz: AtomicF32,
    pub gate_open: AtomicBool,
    pub gate_level_db: AtomicF32,
    pub freeze_holding: AtomicBool,
    pub auto_gain_db: AtomicF32,
    /// The output level before the A/B trim, in dB, at the end of the last block (ADR 0066).
    pub level_db: AtomicF32,
    /// The A/B match's trim the editor asks for, in dB (ADR 0066).
    pub match_db: AtomicF32,
    /// The A/B states, held here so they survive closing the window. Only the editor locks it.
    pub compare: Mutex<ab::Compare>,
    /// The footswitches MIDI has toggled, one bit per pedal number (ADR 0059), for the editor.
    pub midi_toggles: AtomicU32,
    /// How many CCs have arrived, and the last one's number: the editor's Learn watches both.
    pub midi_cc_count: AtomicU32,
    pub midi_last_cc: AtomicU32,
    /// A program change waiting for the editor: the preset index plus one, or 0 for none.
    pub program_request: AtomicU32,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            input_peak: std::array::from_fn(|_| AtomicF32::new(FLOOR_DB)),
            output_peak: std::array::from_fn(|_| AtomicF32::new(FLOOR_DB)),
            comp_reduction_db: AtomicF32::new(0.0),
            multiband_reduction_db: std::array::from_fn(|_| AtomicF32::new(0.0)),
            filter_cutoff_hz: AtomicF32::new(0.0),
            channels: AtomicUsize::new(2),
            tuner_hz: AtomicF32::new(0.0),
            tuner_fit_hz: AtomicF32::new(0.0),
            tuner_reference_hz: AtomicF32::new(440.0),
            synth_hz: AtomicF32::new(0.0),
            gate_open: AtomicBool::new(false),
            gate_level_db: AtomicF32::new(FLOOR_DB),
            freeze_holding: AtomicBool::new(false),
            auto_gain_db: AtomicF32::new(0.0),
            level_db: AtomicF32::new(FLOOR_DB),
            match_db: AtomicF32::new(0.0),
            compare: Mutex::new(ab::Compare::default()),
            midi_toggles: AtomicU32::new(0),
            midi_cc_count: AtomicU32::new(0),
            midi_last_cc: AtomicU32::new(0),
            program_request: AtomicU32::new(0),
        }
    }
}

fn store_max(atomic: &AtomicF32, value: f32) {
    if value > atomic.load(Ordering::Relaxed) {
        atomic.store(value, Ordering::Relaxed);
    }
}

/// A frequency typed or shown as "190 Hz", "5.7 kHz" or a bare number, in Hz. Hosts turn a
/// knob's text back into a value with this (CLAP's `text_to_value`, VST3's string conversion).
fn parse_hz(s: &str) -> Option<f32> {
    let s = s.trim().to_ascii_lowercase();
    let (number, scale) = match s.strip_suffix("khz") {
        Some(n) => (n, 1_000.0),
        None => (s.strip_suffix("hz").unwrap_or(&s), 1.0),
    };
    number.trim().parse::<f32>().ok().filter(|v| v.is_finite()).map(|v| v * scale)
}

/// The 0 to 1 knob value that `hz_of` maps to `hz`, for a log mapping `hz = lo * ratio^v`.
fn log_knob(hz: f32, lo: f32, ratio: f32) -> f32 {
    ((hz.max(1e-3) / lo).ln() / ratio.ln()).clamp(0.0, 1.0)
}

fn percent(name: &str, default: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Linear { min: 0.0, max: 1.0 })
        .with_smoother(SmoothingStyle::Linear(30.0))
        .with_unit(" %")
        .with_value_to_string(Arc::new(|v| format!("{:.0}", v * 100.0)))
        .with_string_to_value(Arc::new(|s| s.trim().trim_end_matches('%').trim().parse::<f32>().ok().map(|v| v / 100.0)))
}

/// A time in ms on a log-like knob, shown with a decimal below 10 ms.
fn time_param(name: &str, default: f32, min: f32, max: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Skewed { min, max, factor: FloatRange::skew_factor(-2.0) })
        .with_unit(" ms")
        .with_value_to_string(Arc::new(|v| if v < 10.0 { format!("{v:.1}") } else { format!("{v:.0}") }))
}

/// A graphic EQ slider: Â±15 dB in half-dB steps.
fn eq_param(name: &str, default: f32) -> FloatParam {
    db_param(name, default, -EQ_RANGE_DB, EQ_RANGE_DB).with_step_size(0.5)
}

fn db_param(name: &str, default: f32, min: f32, max: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Linear { min, max })
        .with_smoother(SmoothingStyle::Linear(30.0))
        .with_step_size(0.1)
        .with_unit(" dB")
}


/// The mains hum the noise gate's detector can ignore (ADR 0039). The ids are saved: keep them.
#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainsParam {
    #[id = "off"]
    #[name = "Off"]
    Off,
    #[id = "50"]
    #[name = "50 Hz"]
    Fifty,
    #[id = "60"]
    #[name = "60 Hz"]
    Sixty,
}

impl MainsParam {
    fn gate_mains(self) -> GateMains {
        match self {
            MainsParam::Off => GateMains::Off,
            MainsParam::Fifty => GateMains::Fifty,
            MainsParam::Sixty => GateMains::Sixty,
        }
    }
}

/// The envelope filter's old mode (ADR 0031). Its ids are saved in old sessions and ignored (removed in the
/// next major version).
#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterModeParam {
    #[id = "band_pass"]
    #[name = "Band-pass"]
    BandPass,
    #[id = "low_pass"]
    #[name = "Low-pass"]
    LowPass,
}

#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum RatioParam {
    #[id = "4"]
    #[name = "4:1"]
    Four,
    #[id = "8"]
    #[name = "8:1"]
    Eight,
    #[id = "12"]
    #[name = "12:1"]
    Twelve,
    #[id = "20"]
    #[name = "20:1"]
    Twenty,
}

impl RatioParam {
    pub fn ratio(self) -> f32 {
        COMP_RATIOS[self as usize]
    }
}

#[derive(Params)]
pub struct CompParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "input"]
    pub input: FloatParam,
    #[id = "attack"]
    pub attack: FloatParam,
    #[id = "release"]
    pub release: FloatParam,
    #[id = "ratio"]
    pub ratio: EnumParam<RatioParam>,
    /// The output level. The id is from v0.1.0, where it was called Level.
    #[id = "level"]
    pub output: FloatParam,
    /// v0.1.0's Sustain, kept so sessions saved with it still load. Hidden and unused: Input
    /// took its place (ADR 0011).
    #[id = "sustain"]
    pub legacy_sustain: FloatParam,
    /// The detector choice from before ADR 0026. Hidden and unused: the RMS detector is the only
    /// one now. Kept so old sessions load.
    #[id = "detect"]
    pub legacy_detect: EnumParam<CompDetectParam>,
    /// The release choice from before ADR 0026. Hidden and unused: the two-stage release is the
    /// only one now. Kept so old sessions load.
    #[id = "release_mode"]
    pub legacy_release_mode: EnumParam<CompReleaseParam>,
    /// Blend: how much of the compressed signal is mixed with the input (ADR 0026).
    #[id = "blend"]
    pub blend: FloatParam,
}

/// The compressor's old detector and release choices (ADR 0026). Their ids are saved in old sessions,
/// so they stay readable; the values are ignored, and the RMS detector and two-stage release are
/// the only ones (removed in the next major version).
#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompDetectParam {
    #[id = "peak"]
    #[name = "Peak"]
    Peak,
    #[id = "rms"]
    #[name = "RMS"]
    Rms,
}

#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompReleaseParam {
    #[id = "single"]
    #[name = "1 stage"]
    Single,
    #[id = "two"]
    #[name = "2 stage"]
    Two,
}

/// The octaver's old tracking choice (ADR 0030). The ids are saved in old sessions and ignored: the
/// tracked octaver is the only one (removed in the next major version).
#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum OctTrackParam {
    #[id = "classic"]
    #[name = "Classic"]
    Classic,
    #[id = "tracked"]
    #[name = "Tracked"]
    Tracked,
}

#[derive(Params)]
pub struct OctParams {
    #[id = "on"]
    pub on: BoolParam,
    /// Direct level.
    #[id = "dry"]
    pub dry: FloatParam,
    #[id = "up"]
    pub up: FloatParam,
    /// One octave down.
    #[id = "sub"]
    pub sub: FloatParam,
    #[id = "sub2"]
    pub sub2: FloatParam,
    /// The tracking choice from before ADR 0030. Hidden and unused: the octaver is always tracked.
    #[id = "track"]
    pub legacy_track: EnumParam<OctTrackParam>,
}

#[derive(Params)]
pub struct DriveParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "drive"]
    pub drive: FloatParam,
    #[id = "blend"]
    pub blend: FloatParam,
    /// Cuts the bass before the clipper and restores it after (ADR 0035). A new id, beside the
    /// old ones.
    #[id = "tight"]
    pub tight: FloatParam,
    #[id = "level"]
    pub level: FloatParam,
    #[id = "bass"]
    pub bass: FloatParam,
    #[id = "mid"]
    pub mid: FloatParam,
    #[id = "treble"]
    pub treble: FloatParam,
    #[id = "presence"]
    pub presence: FloatParam,
    #[id = "mid_high"]
    pub mid_high: BoolParam,
    #[id = "bass_low"]
    pub bass_low: BoolParam,
    /// v0.1.0's Tone, kept so old sessions load. Hidden and unused (ADR 0016).
    #[id = "tone"]
    pub legacy_tone: FloatParam,
}

#[derive(Params)]
pub struct FilterParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "sens"]
    pub sens: FloatParam,
    /// Shown as Q.
    #[id = "res"]
    pub res: FloatParam,
    #[id = "down"]
    pub down: BoolParam,
    #[id = "dry"]
    pub dry: FloatParam,
    #[id = "fx"]
    pub fx: FloatParam,
    #[id = "decay"]
    pub decay: FloatParam,
    /// The envelope filter's old mode (ADR 0031). Hidden and unused: the band-pass with the clean
    /// low is the only one now. Kept so old sessions load.
    #[id = "mode"]
    pub legacy_mode: EnumParam<FilterModeParam>,
    /// v0.1.0's Range and Mix, kept so old sessions load. Hidden and unused (ADR 0015).
    #[id = "range"]
    pub legacy_range: FloatParam,
    #[id = "mix"]
    pub legacy_mix: FloatParam,
}

#[derive(Params)]
pub struct ChorusParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "rate"]
    pub rate: FloatParam,
    #[id = "depth"]
    pub depth: FloatParam,
    /// Shown as E.Level.
    #[id = "mix"]
    pub mix: FloatParam,
    #[id = "low_filter"]
    pub low_filter: FloatParam,
}

/// The delay's mode: a digital line, or a bucket-brigade's band limit and hold (ADR 0042).
/// The variant ids are saved in sessions; add new ones at the end.
#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum DelayModeParam {
    #[id = "digital"]
    #[name = "Digital"]
    Digital,
    #[id = "bbd"]
    #[name = "BBD"]
    Bbd,
}

/// The tempo sync's note lengths, in beats (ADR 0042). The variant ids are saved in sessions.
#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum DelayDivisionParam {
    #[id = "1_16"]
    #[name = "1/16"]
    Sixteenth,
    #[id = "1_8"]
    #[name = "1/8"]
    Eighth,
    #[id = "1_8d"]
    #[name = "1/8 dotted"]
    EighthDotted,
    #[id = "1_4"]
    #[name = "1/4"]
    Quarter,
    #[id = "1_4d"]
    #[name = "1/4 dotted"]
    QuarterDotted,
    #[id = "1_2"]
    #[name = "1/2"]
    Half,
}

impl DelayDivisionParam {
    /// Every division, in menu order.
    pub const ALL: [Self; 6] = [Self::Sixteenth, Self::Eighth, Self::EighthDotted, Self::Quarter, Self::QuarterDotted, Self::Half];

    /// The note's length in beats.
    pub fn beats(self) -> f32 {
        [0.25, 0.5, 0.75, 1.0, 1.5, 2.0][self as usize]
    }

    /// The division nearest to a length in beats.
    fn nearest(beats: f32) -> Self {
        Self::ALL.into_iter().min_by(|a, b| (a.beats() - beats).abs().total_cmp(&(b.beats() - beats).abs())).unwrap_or(Self::Eighth)
    }
}

#[derive(Params)]
pub struct DelayParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "time"]
    pub time: FloatParam,
    #[id = "feedback"]
    pub feedback: FloatParam,
    #[id = "mix"]
    pub mix: FloatParam,
    /// The low cut on the repeats, in Hz (20 is flat). A new id (ADR 0042).
    #[id = "low_cut"]
    pub low_cut: FloatParam,
    /// Digital or BBD. A new id (ADR 0042).
    #[id = "mode"]
    pub mode: EnumParam<DelayModeParam>,
    /// The tape wow and flutter's scale, in percent. A new id (ADR 0042).
    #[id = "wobble"]
    pub wobble: FloatParam,
    #[id = "duck"]
    pub duck: BoolParam,
    #[id = "duck_depth"]
    pub duck_depth: FloatParam,
    #[id = "duck_release"]
    pub duck_release: FloatParam,
    /// The repeats ring out after the footswitch goes off. A new id (ADR 0062).
    #[id = "trails"]
    pub trails: BoolParam,
    #[id = "sync"]
    pub sync: BoolParam,
    #[id = "division"]
    pub division: EnumParam<DelayDivisionParam>,
    #[id = "mod_depth"]
    pub mod_depth: FloatParam,
    #[id = "mod_rate"]
    pub mod_rate: FloatParam,
}

#[derive(Params)]
pub struct EqParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "b40"]
    pub b40: FloatParam,
    #[id = "b100"]
    pub b100: FloatParam,
    #[id = "b250"]
    pub b250: FloatParam,
    #[id = "b630"]
    pub b630: FloatParam,
    #[id = "b1k6"]
    pub b1k6: FloatParam,
    #[id = "b4k"]
    pub b4k: FloatParam,
    /// The 10 kHz band. Its id can't be `b10k`, which is the v0.2.x 10 kHz band below.
    #[id = "b10k2"]
    pub b10k2: FloatParam,
    #[id = "level"]
    pub level: FloatParam,
    /// The v0.2.x bands (ADR 0010), kept so sessions saved with them still load. Hidden from
    /// hosts and unused: the bands above replaced them (ADR 0043).
    #[id = "b50"]
    pub legacy_b50: FloatParam,
    #[id = "b120"]
    pub legacy_b120: FloatParam,
    #[id = "b400"]
    pub legacy_b400: FloatParam,
    #[id = "b500"]
    pub legacy_b500: FloatParam,
    #[id = "b800"]
    pub legacy_b800: FloatParam,
    #[id = "b4k5"]
    pub legacy_b4k5: FloatParam,
    #[id = "b10k"]
    pub legacy_b10k: FloatParam,
    /// The three-band EQ's controls from v0.1.0, kept so sessions saved with it still load.
    /// Hidden from hosts and unused: the graphic EQ replaced them (ADR 0010).
    #[id = "low"]
    pub legacy_low: FloatParam,
    #[id = "mid"]
    pub legacy_mid: FloatParam,
    #[id = "high"]
    pub legacy_high: FloatParam,
}

impl EqParams {
    /// The band sliders, in the order of `EQ_BANDS_HZ`.
    pub fn bands(&self) -> [&FloatParam; EQ_BANDS] {
        [&self.b40, &self.b100, &self.b250, &self.b630, &self.b1k6, &self.b4k, &self.b10k2]
    }
}

#[derive(Params)]
pub struct TunerParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "mute"]
    pub mute: BoolParam,
    /// The A4 the tuner measures against (ADR 0049). A new id, added after `mute`.
    #[id = "reference"]
    pub reference: FloatParam,
}

/// The phaser's old stage character (ADR 0033). Its ids are saved in old sessions and ignored: the
/// JFET stage is the only one now (removed in the next major version).
#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhaserCharacter {
    #[id = "jfet"]
    #[name = "JFET"]
    Jfet,
    #[id = "ideal"]
    #[name = "Ideal"]
    Ideal,
}

/// The phaser's controls: the flanger's shape plus the character (ADR 0033).
#[derive(Params)]
pub struct PhaserParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "rate"]
    pub rate: FloatParam,
    #[id = "depth"]
    pub depth: FloatParam,
    #[id = "feedback"]
    pub feedback: FloatParam,
    #[id = "mix"]
    pub mix: FloatParam,
    /// The old stage character, hidden and unused (ADR 0033).
    #[id = "character"]
    pub legacy_character: EnumParam<PhaserCharacter>,
}

/// The synth's voices (ADR 0018). The variant ids are saved in sessions; add new ones at the
/// end, in the same order as `effects::VOICES`.
#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum SynthVoice {
    #[id = "saw"]
    #[name = "Saw"]
    Saw,
    #[id = "square"]
    #[name = "Square"]
    Square,
    #[id = "sub_pulse"]
    #[name = "Sub pulse"]
    SubPulse,
    #[id = "twin_saw"]
    #[name = "Twin saw"]
    TwinSaw,
    #[id = "octave_stack"]
    #[name = "Octave stack"]
    OctaveStack,
    #[id = "squelch"]
    #[name = "Squelch"]
    Squelch,
    #[id = "wobble"]
    #[name = "Wobble"]
    Wobble,
    #[id = "chip"]
    #[name = "Chip"]
    Chip,
    #[id = "sweep_down"]
    #[name = "Sweep down"]
    SweepDown,
    #[id = "glide"]
    #[name = "Glide"]
    Glide,
    #[id = "ghost"]
    #[name = "Ghost"]
    Ghost,
}

#[derive(Params)]
pub struct SynthParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "dry"]
    pub dry: FloatParam,
    #[id = "synth"]
    pub synth: FloatParam,
    #[id = "sens"]
    pub sens: FloatParam,
    #[id = "ctrl"]
    pub ctrl: FloatParam,
    #[id = "voice"]
    pub voice: EnumParam<SynthVoice>,
}

#[derive(Params)]
pub struct FuzzParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "fuzz"]
    pub fuzz: FloatParam,
    #[id = "tone"]
    pub tone: FloatParam,
    #[id = "blend"]
    pub blend: FloatParam,
    #[id = "level"]
    pub level: FloatParam,
    #[id = "bias"]
    pub bias: FloatParam,
}

#[derive(Params)]
pub struct GateParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "threshold"]
    pub threshold: FloatParam,
    #[id = "release"]
    pub release: FloatParam,
    #[id = "range"]
    pub range: FloatParam,
    #[id = "hold"]
    pub hold: FloatParam,
    #[id = "mains"]
    pub mains: EnumParam<MainsParam>,
}

/// The parameters every sweeping modulation effect has.
#[derive(Params)]
pub struct FlangerParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "rate"]
    pub rate: FloatParam,
    #[id = "depth"]
    pub depth: FloatParam,
    #[id = "feedback"]
    pub feedback: FloatParam,
    #[id = "mix"]
    pub mix: FloatParam,
    /// Added with ADR 0038; off keeps old sessions as they were.
    #[id = "sweep"]
    pub sweep: BoolParam,
    #[id = "through_zero"]
    pub through_zero: BoolParam,
    #[id = "regen_invert"]
    pub regen_invert: BoolParam,
}

#[derive(Params)]
pub struct ModParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "rate"]
    pub rate: FloatParam,
    #[id = "depth"]
    pub depth: FloatParam,
    #[id = "feedback"]
    pub feedback: FloatParam,
    #[id = "mix"]
    pub mix: FloatParam,
}

/// The tremolo's shape, lows, stereo and sync choices (ADR 0044). Their ids are saved in
/// sessions, so add new ones at the end.
#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum TremoloShapeParam {
    #[id = "sine"]
    #[name = "Sine"]
    Sine,
    #[id = "square"]
    #[name = "Square"]
    Square,
    #[id = "optical"]
    #[name = "Optical"]
    Optical,
}

#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum TremoloLowsParam {
    #[id = "pulse"]
    #[name = "Pulse"]
    Pulse,
    #[id = "steady"]
    #[name = "Steady"]
    Steady,
    #[id = "opposite"]
    #[name = "Opposite"]
    Opposite,
}

#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum TremoloStereoParam {
    #[id = "same"]
    #[name = "Same"]
    Same,
    #[id = "opposite"]
    #[name = "Opposite"]
    Opposite,
}

#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum TremoloSyncParam {
    #[id = "free"]
    #[name = "Free"]
    Free,
    #[id = "bar"]
    #[name = "1/1"]
    Bar,
    #[id = "half"]
    #[name = "1/2"]
    Half,
    #[id = "quarter"]
    #[name = "1/4"]
    Quarter,
    #[id = "dotted_quarter"]
    #[name = "1/4 dotted"]
    DottedQuarter,
    #[id = "eighth"]
    #[name = "1/8"]
    Eighth,
    #[id = "triplet_eighth"]
    #[name = "1/8 triplet"]
    TripletEighth,
    #[id = "sixteenth"]
    #[name = "1/16"]
    Sixteenth,
}

fn tremolo_shape_param(s: TremoloShape) -> TremoloShapeParam {
    match s {
        TremoloShape::Sine => TremoloShapeParam::Sine,
        TremoloShape::Square => TremoloShapeParam::Square,
        TremoloShape::Optical => TremoloShapeParam::Optical,
    }
}

fn tremolo_lows_param(l: TremoloLows) -> TremoloLowsParam {
    match l {
        TremoloLows::Pulse => TremoloLowsParam::Pulse,
        TremoloLows::Steady => TremoloLowsParam::Steady,
        TremoloLows::Opposite => TremoloLowsParam::Opposite,
    }
}

fn tremolo_stereo_param(s: TremoloStereo) -> TremoloStereoParam {
    match s {
        TremoloStereo::Same => TremoloStereoParam::Same,
        TremoloStereo::Opposite => TremoloStereoParam::Opposite,
    }
}

fn tremolo_sync_param(s: TremoloSync) -> TremoloSyncParam {
    match s {
        TremoloSync::Free => TremoloSyncParam::Free,
        TremoloSync::Bar => TremoloSyncParam::Bar,
        TremoloSync::Half => TremoloSyncParam::Half,
        TremoloSync::Quarter => TremoloSyncParam::Quarter,
        TremoloSync::DottedQuarter => TremoloSyncParam::DottedQuarter,
        TremoloSync::Eighth => TremoloSyncParam::Eighth,
        TremoloSync::TripletEighth => TremoloSyncParam::TripletEighth,
        TremoloSync::Sixteenth => TremoloSyncParam::Sixteenth,
    }
}

#[derive(Params)]
pub struct TremoloParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "rate"]
    pub rate: FloatParam,
    #[id = "depth"]
    pub depth: FloatParam,
    /// The old square switch (before ADR 0044), replaced by `shape`. Hidden and unused, so old
    /// sessions still load.
    #[id = "square"]
    pub square: BoolParam,
    #[id = "shape"]
    pub shape: EnumParam<TremoloShapeParam>,
    #[id = "lows"]
    pub lows: EnumParam<TremoloLowsParam>,
    #[id = "stereo"]
    pub stereo: EnumParam<TremoloStereoParam>,
    #[id = "sync"]
    pub sync: EnumParam<TremoloSyncParam>,
}

#[derive(Params)]
pub struct ReverbParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "decay"]
    pub decay: FloatParam,
    #[id = "tone"]
    pub tone: FloatParam,
    #[id = "low_cut"]
    pub low_cut: FloatParam,
    #[id = "mix"]
    pub mix: FloatParam,
    /// The old network (ADR 0032), hidden and unused: Dense is the only one now.
    #[id = "engine"]
    pub legacy_engine: EnumParam<effects::ReverbEngine>,
    #[id = "duck"]
    pub duck: FloatParam,
    /// The tail rings out after the footswitch goes off. A new id (ADR 0062).
    #[id = "trails"]
    pub trails: BoolParam,
}

/// The wah's ranges (ADR 0037). The variant ids are saved in sessions; add new ones at the end,
/// in the same order as `effects::WAH_RANGES`.
#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum WahRange {
    #[id = "bass"]
    #[name = "Bass"]
    Bass,
    #[id = "guitar"]
    #[name = "Guitar"]
    Guitar,
}

#[derive(Params)]
pub struct WahParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "position"]
    pub position: FloatParam,
    #[id = "q"]
    pub q: FloatParam,
    #[id = "mix"]
    pub mix: FloatParam,
    #[id = "range"]
    pub range: EnumParam<WahRange>,
    #[id = "lows"]
    pub lows: FloatParam,
    #[id = "q_follow"]
    pub q_follow: FloatParam,
}

#[derive(Params)]
pub struct SplitParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "crossover"]
    pub crossover: BoolParam,
    #[id = "freq"]
    pub freq: FloatParam,
}

#[derive(Params)]
pub struct MergeParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "level_a"]
    pub level_a: FloatParam,
    #[id = "level_b"]
    pub level_b: FloatParam,
    #[id = "pan_a"]
    pub pan_a: FloatParam,
    #[id = "pan_b"]
    pub pan_b: FloatParam,
    #[id = "flip_b"]
    pub flip_b: BoolParam,
}

#[derive(Params)]
pub struct FreezeParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "level"]
    pub level: FloatParam,
    #[id = "dry"]
    pub dry: FloatParam,
    #[id = "swell"]
    pub swell: FloatParam,
    #[id = "octave"]
    pub octave: FloatParam,
    #[id = "octave_up"]
    pub octave_up: BoolParam,
}

/// The multiband compressor's controls (ADR 0056): new ids, so the saved sessions and presets
/// that come before it load unchanged.
#[derive(Params)]
pub struct MultibandParams {
    #[id = "on"]
    pub on: BoolParam,
    /// How far over the fixed threshold the bass goes, 0 to 24 dB; 0 is a bit-exact bypass.
    #[id = "amount"]
    pub amount: FloatParam,
    /// Lows against Highs: -1 to 1, 0 is equal.
    #[id = "balance"]
    pub balance: FloatParam,
    #[id = "blend"]
    pub blend: FloatParam,
    #[id = "output"]
    pub output: FloatParam,
}

/// The DI preamp's low cut before the clipper, in Hz (ADR 0055). The variant ids are saved in sessions;
/// add new ones at the end.
#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiLowCutParam {
    #[id = "off"]
    #[name = "Off"]
    Off,
    #[id = "90"]
    #[name = "90 Hz"]
    Hz90,
    #[id = "120"]
    #[name = "120 Hz"]
    Hz120,
    #[id = "160"]
    #[name = "160 Hz"]
    Hz160,
}

impl DiLowCutParam {
    pub fn hz(self) -> f32 {
        match self {
            Self::Off => 0.0,
            Self::Hz90 => 90.0,
            Self::Hz120 => 120.0,
            Self::Hz160 => 160.0,
        }
    }

    /// The nearest choice to a cut in Hz; anything at or below zero is off.
    pub fn nearest(hz: f32) -> Self {
        [Self::Off, Self::Hz90, Self::Hz120, Self::Hz160]
            .into_iter()
            .min_by(|a, b| (a.hz() - hz).abs().total_cmp(&(b.hz() - hz).abs()))
            .unwrap_or(Self::Off)
    }
}

#[derive(Params)]
pub struct DiParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "blend"]
    pub blend: FloatParam,
    #[id = "drive"]
    pub drive: FloatParam,
    #[id = "valve"]
    pub valve: BoolParam,
    #[id = "low_cut"]
    pub low_cut: EnumParam<DiLowCutParam>,
    #[id = "grunt"]
    pub grunt: FloatParam,
    #[id = "mid"]
    pub mid: FloatParam,
    #[id = "mid_high"]
    pub mid_high: BoolParam,
    #[id = "attack"]
    pub attack: FloatParam,
    #[id = "presence"]
    pub presence: FloatParam,
    #[id = "level"]
    pub level: FloatParam,
}

#[derive(Params)]
pub struct BassOverdriveParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "drive"]
    pub drive: FloatParam,
    #[id = "tone"]
    pub tone: FloatParam,
    #[id = "lows"]
    pub lows: FloatParam,
    #[id = "level"]
    pub level: FloatParam,
    /// The Thin voice (ADR 0072). A new id, beside the others, so saved sessions load.
    #[id = "thin"]
    pub thin: BoolParam,
}

#[derive(Params)]
pub struct BitcrusherParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "bits"]
    pub bits: FloatParam,
    #[id = "rate"]
    pub rate: FloatParam,
    #[id = "mix"]
    pub mix: FloatParam,
    #[id = "lows"]
    pub lows: FloatParam,
    #[id = "level"]
    pub level: FloatParam,
    /// The 8th-order anti-alias (ADR 0048). A new id, beside the others, so saved sessions load.
    #[id = "alias"]
    pub alias: BoolParam,
}

/// The expression pedal (ADR 0060): one calibrated source, aimed at one control in
/// `expression::TARGETS`. The source is a host-automatable value; a learned MIDI CC replaces it
/// (ADR 0059).
#[derive(Params)]
pub struct ExpressionParams {
    /// The pedal's reading, 0 to 1 (ADR 0060).
    #[id = "value"]
    pub value: FloatParam,
    /// What the source drives: 0 is off, and 1 and up pick `expression::TARGETS` in order.
    #[id = "target"]
    pub target: IntParam,
    /// The heel and toe calibration, as the pedal's readings land on 0..1 (ADR 0060).
    #[id = "heel"]
    pub heel: FloatParam,
    #[id = "toe"]
    pub toe: FloatParam,
    /// Below 1 the sweep is faster near the heel, above 1 slower (ADR 0060).
    #[id = "curve"]
    pub curve: FloatParam,
    /// For a pedal wired the other way round.
    #[id = "invert"]
    pub invert: BoolParam,
}

#[derive(Params)]
pub struct PitchParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "semitones"]
    pub semitones: FloatParam,
    #[id = "mix"]
    pub mix: FloatParam,
    #[id = "level"]
    pub level: FloatParam,
}

#[derive(Params)]
pub struct BassPedalboardParams {
    /// The order of the pedals, saved with the session but not a parameter (ADR 0013).
    #[persist = "order"]
    pub order: chain::ChainOrder,
    /// How wide each pedal is on the board, saved with the session (ADR 0014).
    #[persist = "widths"]
    pub widths: layout::PedalWidths,
    /// The page of the board the editor shows, saved with the session (ADR 0024).
    #[persist = "board-page"]
    pub page: pages::BoardPage,
    /// The name of the user preset the editor last loaded or saved, or empty for none. Saved
    /// with the session, not a parameter (ADR 0020).
    #[persist = "user-preset"]
    pub user_preset: Arc<RwLock<String>>,
    /// The NAM pedal's .nam file and the Cab pedal's IR, saved with the session (ADR 0021).
    /// Only the loader and the editor lock them.
    #[persist = "nam-path"]
    pub nam_path: Arc<Mutex<String>>,
    #[persist = "ir-path"]
    pub ir_path: Arc<Mutex<String>>,
    /// The eight scenes, as JSON, saved with the session (ADR 0061). Read and written by the
    /// editor only; the audio thread never reads it.
    #[persist = "scenes"]
    pub scenes: Arc<RwLock<String>>,
    /// The scene the host or the header last recalled, 1 to 8, or 0 for none (ADR 0061). A
    /// change recalls that scene while the editor is open; the audio thread doesn't read it.
    #[id = "scene"]
    pub scene: IntParam,
    /// The MIDI mapping: which CC toggles which footswitch or drives the expression, saved with
    /// the session beside the other keys (ADR 0059). Loading a session fills the table.
    #[persist = "midi-map"]
    pub midi: midi::MidiMap,
    #[id = "input"]
    pub input: FloatParam,
    #[id = "output"]
    pub output: FloatParam,
    /// Keep the output as loud as the input (ADR 0022).
    #[id = "auto_gain"]
    pub auto_gain: BoolParam,
    /// The Output column's listening tools (ADR 0064, ADR 0065), all off by default.
    #[id = "rumble"]
    pub rumble: BoolParam,
    #[id = "mono_low"]
    pub mono_low: BoolParam,
    #[id = "small_speaker"]
    pub small_speaker: BoolParam,
    #[id = "headphones"]
    pub headphones: BoolParam,
    #[nested(id_prefix = "comp", group = "Compressor")]
    pub comp: CompParams,
    #[nested(id_prefix = "oct", group = "Octaver")]
    pub oct: OctParams,
    #[nested(id_prefix = "drive", group = "Overdrive")]
    pub drive: DriveParams,
    #[nested(id_prefix = "filter", group = "Envelope filter")]
    pub filter: FilterParams,
    #[nested(id_prefix = "chorus", group = "Chorus")]
    pub chorus: ChorusParams,
    #[nested(id_prefix = "delay", group = "Delay")]
    pub delay: DelayParams,
    #[nested(id_prefix = "eq", group = "EQ")]
    pub eq: EqParams,
    #[nested(id_prefix = "tuner", group = "Tuner")]
    pub tuner: TunerParams,
    #[nested(id_prefix = "synth", group = "Synth")]
    pub synth: SynthParams,
    #[nested(id_prefix = "fuzz", group = "Fuzz")]
    pub fuzz: FuzzParams,
    #[nested(id_prefix = "gate", group = "Noise gate")]
    pub gate: GateParams,
    #[nested(id_prefix = "phaser", group = "Phaser")]
    pub phaser: PhaserParams,
    #[nested(id_prefix = "flanger", group = "Flanger")]
    pub flanger: FlangerParams,
    #[nested(id_prefix = "trem", group = "Tremolo")]
    pub tremolo: TremoloParams,
    #[nested(id_prefix = "reverb", group = "Reverb")]
    pub reverb: ReverbParams,
    #[nested(id_prefix = "wah", group = "Wah")]
    pub wah: WahParams,
    #[nested(id_prefix = "freeze", group = "Freeze")]
    pub freeze: FreezeParams,
    #[nested(id_prefix = "crush", group = "Bitcrusher")]
    pub bitcrusher: BitcrusherParams,
    #[nested(id_prefix = "pitch", group = "Pitch shifter")]
    pub pitch: PitchParams,
    #[nested(id_prefix = "bod", group = "Bass overdrive")]
    pub overdrive: BassOverdriveParams,
    #[nested(id_prefix = "multiband", group = "Multiband")]
    pub multiband: MultibandParams,
    #[nested(id_prefix = "di", group = "DI Preamp")]
    pub di: DiParams,
    #[nested(id_prefix = "split", group = "Split")]
    pub split: SplitParams,
    #[nested(id_prefix = "merge", group = "Merge")]
    pub merge: MergeParams,
    #[nested(id_prefix = "nam", group = "NAM")]
    pub nam: NamParams,
    #[nested(id_prefix = "cab", group = "Cab")]
    pub cab: CabParams,
    #[nested(id_prefix = "expr", group = "Expression")]
    pub expr: ExpressionParams,
}

#[derive(Params)]
pub struct NamParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "input"]
    pub input: FloatParam,
    #[id = "output"]
    pub output: FloatParam,
    /// v0.1.0's Clean blend, replaced by the crossover (ADR 0047). Hidden and unused, so old
    /// sessions still load.
    #[id = "blend"]
    pub blend: FloatParam,
    #[id = "normalize"]
    pub normalize: BoolParam,
    /// The clean-low crossover (ADR 0047): the bass below it skips the capture.
    #[id = "crossover"]
    pub crossover: FloatParam,
}

/// The built-in cabinet's speaker (ADR 0040). The variant ids are saved in sessions; add new ones at the end.
#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum CabTypeParam {
    #[id = "8x10"]
    #[name = "8x10"]
    EightTen,
    #[id = "4x10"]
    #[name = "4x10"]
    FourTen,
    #[id = "1x15"]
    #[name = "1x15"]
    OneFifteen,
    #[id = "2x12"]
    #[name = "2x12"]
    TwoTwelve,
}

/// The built-in cabinet's enclosure (ADR 0040).
#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum CabEnclosureParam {
    #[id = "ported"]
    #[name = "Ported"]
    Ported,
    #[id = "sealed"]
    #[name = "Sealed"]
    Sealed,
}

/// The built-in cabinet's mic (ADR 0040): on or off the cone's axis, near or far from the grille.
#[derive(Enum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum CabMicParam {
    #[id = "on_near"]
    #[name = "On-axis, near"]
    OnNear,
    #[id = "on_far"]
    #[name = "On-axis, far"]
    OnFar,
    #[id = "off_near"]
    #[name = "Off-axis, near"]
    OffNear,
    #[id = "off_far"]
    #[name = "Off-axis, far"]
    OffFar,
}

#[derive(Params)]
pub struct CabParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "mix"]
    pub mix: FloatParam,
    #[id = "level"]
    pub level: FloatParam,
    #[id = "low_cut"]
    pub low_cut: FloatParam,
    #[id = "high_cut"]
    pub high_cut: FloatParam,
    #[id = "type"]
    pub cab_type: EnumParam<CabTypeParam>,
    #[id = "enclosure"]
    pub enclosure: EnumParam<CabEnclosureParam>,
    #[id = "mic"]
    pub mic: EnumParam<CabMicParam>,
}

impl Default for BassPedalboardParams {
    fn default() -> Self {
        // One source for every default, so the engine's and the host's agree.
        let d = Settings::default();
        Self {
            order: chain::ChainOrder::default(),
            widths: layout::PedalWidths::default(),
            page: pages::BoardPage::default(),
            user_preset: Arc::new(RwLock::new(String::new())),
            nam_path: Arc::new(Mutex::new(String::new())),
            ir_path: Arc::new(Mutex::new(String::new())),
            scenes: Arc::new(RwLock::new(String::new())),
            scene: IntParam::new("Scene", 0, IntRange::Linear { min: 0, max: 8 }),
            midi: midi::MidiMap::default(),
            expr: ExpressionParams {
                value: percent("Expression", 0.0),
                target: IntParam::new("Expression target", 0, IntRange::Linear { min: 0, max: expression::TARGETS.len() as i32 })
                    .with_value_to_string(Arc::new(|v| expression::target_name(v).to_owned()))
                    .with_string_to_value(Arc::new(|s| (0..=expression::TARGETS.len() as i32).find(|&v| expression::target_name(v).eq_ignore_ascii_case(s.trim())).or_else(|| s.trim().parse().ok()))),
                heel: percent("Expression heel", 0.0),
                toe: percent("Expression toe", 1.0),
                curve: FloatParam::new("Expression curve", 1.0, FloatRange::Linear { min: 0.25, max: 4.0 })
                    .with_value_to_string(Arc::new(|v| format!("{v:.2}"))),
                invert: BoolParam::new("Expression invert", false),
            },
            input: db_param("Input", d.input_db, -24.0, 24.0),
            output: db_param("Output", d.output_db, -24.0, 12.0),
            auto_gain: BoolParam::new("Auto gain", d.auto_gain),
            rumble: BoolParam::new("Rumble filter", d.output_tools.rumble),
            mono_low: BoolParam::new("Mono below 120 Hz", d.output_tools.mono_low),
            small_speaker: BoolParam::new("Small speaker", d.output_tools.small_speaker),
            headphones: BoolParam::new("Headphones", d.output_tools.headphones),
            comp: CompParams {
                on: BoolParam::new("Compressor", d.comp.on),
                input: db_param("Comp input", d.comp.input_db, -12.0, 24.0),
                attack: time_param("Attack", d.comp.attack_ms, 0.1, 50.0),
                release: time_param("Release", d.comp.release_ms, 30.0, 1_500.0),
                ratio: EnumParam::new("Ratio", RatioParam::Four),
                output: db_param("Comp output", d.comp.output_db, -12.0, 24.0),
                legacy_sustain: percent("Sustain (v0.1.0)", 0.5).hide(),
                legacy_detect: EnumParam::new("Detector (v1)", CompDetectParam::Rms).hide(),
                legacy_release_mode: EnumParam::new("Release mode (v1)", CompReleaseParam::Two).hide(),
                blend: percent("Comp blend", d.comp.blend),
            },
            oct: OctParams {
                on: BoolParam::new("Octaver", d.oct.on),
                dry: percent("Direct level", d.oct.dry),
                up: percent("+1 octave level", d.oct.up),
                sub: percent("-1 octave level", d.oct.sub),
                sub2: percent("-2 octave level", d.oct.sub2),
                legacy_track: EnumParam::new("Tracking (v1)", OctTrackParam::Tracked).hide(),
            },
            drive: DriveParams {
                on: BoolParam::new("Overdrive", d.drive.on),
                drive: percent("Drive", d.drive.drive),
                blend: percent("Clean blend", d.drive.blend),
                tight: percent("Tight", d.drive.tight),
                level: db_param("Drive level", d.drive.level_db, -18.0, 12.0),
                bass: db_param("Drive bass", d.drive.bass_db, -12.0, 12.0),
                mid: db_param("Drive mid", d.drive.mid_db, -12.0, 12.0),
                treble: db_param("Drive treble", d.drive.treble_db, -12.0, 12.0),
                presence: db_param("Presence", d.drive.presence_db, -12.0, 12.0),
                mid_high: BoolParam::new("Mid at 1 kHz", d.drive.mid_high),
                bass_low: BoolParam::new("Bass at 40 Hz", d.drive.bass_low),
                legacy_tone: percent("Tone (v0.1.0)", 0.5).hide(),
            },
            filter: FilterParams {
                on: BoolParam::new("Envelope filter", d.filter.on),
                sens: percent("Sensitivity", d.filter.sens),
                res: percent("Q", d.filter.res),
                down: BoolParam::new("Filter down", d.filter.down),
                dry: percent("Filter dry", d.filter.dry),
                fx: percent("Filter FX", d.filter.fx),
                decay: time_param("Decay", d.filter.decay_ms, 20.0, 1_000.0),
                legacy_mode: EnumParam::new("Filter mode (v1)", FilterModeParam::BandPass).hide(),
                legacy_range: percent("Range (v0.1.0)", 0.5).hide(),
                legacy_mix: percent("Filter mix (v0.1.0)", 0.8).hide(),
            },
            chorus: ChorusParams {
                on: BoolParam::new("Chorus", d.chorus.on),
                rate: FloatParam::new(
                    "Chorus rate",
                    d.chorus.rate_hz,
                    FloatRange::Skewed { min: 0.1, max: 8.0, factor: FloatRange::skew_factor(-1.0) },
                )
                .with_unit(" Hz")
                .with_value_to_string(Arc::new(|v| format!("{v:.2}"))),
                depth: percent("Chorus depth", d.chorus.depth),
                mix: percent("Chorus level", d.chorus.mix),
                low_filter: FloatParam::new("Low filter", d.chorus.low_filter, FloatRange::Linear { min: 0.0, max: 1.0 })
                    .with_smoother(SmoothingStyle::Linear(30.0))
                    .with_value_to_string(Arc::new(|v| {
                        if v >= 0.999 { "flat".to_owned() } else { format!("{:.0} Hz", pedals::chorus_low_cut_hz(v)) }
                    }))
                    .with_string_to_value(Arc::new(|s| {
                        if s.trim().eq_ignore_ascii_case("flat") { Some(1.0) } else { parse_hz(s).map(|hz| log_knob(hz, 500.0, 20.0 / 500.0)) }
                    })),
            },
            delay: DelayParams {
                on: BoolParam::new("Delay", d.delay.on),
                time: FloatParam::new(
                    "Delay time",
                    d.delay.time_ms,
                    FloatRange::Skewed { min: 20.0, max: MAX_DELAY_MS, factor: FloatRange::skew_factor(-1.0) },
                )
                .with_step_size(1.0)
                .with_unit(" ms"),
                feedback: percent("Feedback", d.delay.feedback),
                mix: percent("Delay mix", d.delay.mix),
                low_cut: FloatParam::new("Delay low cut", d.delay.low_cut_hz, FloatRange::Linear { min: 20.0, max: 150.0 })
                    .with_step_size(1.0)
                    .with_value_to_string(Arc::new(|v| if v <= 20.5 { "flat".to_owned() } else { format!("{v:.0} Hz") }))
                    .with_string_to_value(Arc::new(|s| if s.trim().eq_ignore_ascii_case("flat") { Some(20.0) } else { parse_hz(s) })),
                mode: EnumParam::new("Delay mode", if d.delay.bbd { DelayModeParam::Bbd } else { DelayModeParam::Digital }),
                wobble: FloatParam::new("Delay wobble", d.delay.wobble, FloatRange::Linear { min: 0.0, max: 2.0 })
                    .with_unit(" %")
                    .with_value_to_string(Arc::new(|v| format!("{:.0}", v * 100.0)))
                    .with_string_to_value(Arc::new(|s| s.trim().trim_end_matches('%').trim().parse::<f32>().ok().map(|v| v / 100.0))),
                duck: BoolParam::new("Delay duck", d.delay.duck),
                duck_depth: percent("Duck depth", d.delay.duck_depth),
                duck_release: FloatParam::new("Duck release", d.delay.duck_release_s, FloatRange::Linear { min: 0.05, max: 2.0 })
                    .with_unit(" s")
                    .with_value_to_string(Arc::new(|v| format!("{v:.2}"))),
                trails: BoolParam::new("Delay trails", d.delay.trails),
                sync: BoolParam::new("Delay sync", d.delay.sync),
                division: EnumParam::new("Delay division", DelayDivisionParam::nearest(d.delay.sync_beats)),
                mod_depth: FloatParam::new("Delay mod depth", d.delay.mod_ms, FloatRange::Linear { min: 0.0, max: 2.0 })
                    .with_unit(" ms")
                    .with_value_to_string(Arc::new(|v| format!("{v:.2}"))),
                mod_rate: FloatParam::new("Delay mod rate", d.delay.mod_hz, FloatRange::Linear { min: 0.1, max: 5.0 })
                    .with_unit(" Hz")
                    .with_value_to_string(Arc::new(|v| format!("{v:.2}"))),
            },
            eq: EqParams {
                on: BoolParam::new("EQ", d.eq.on),
                b40: eq_param("EQ 40 Hz", d.eq.bands_db[0]),
                b100: eq_param("EQ 100 Hz", d.eq.bands_db[1]),
                b250: eq_param("EQ 250 Hz", d.eq.bands_db[2]),
                b630: eq_param("EQ 630 Hz", d.eq.bands_db[3]),
                b1k6: eq_param("EQ 1.6 kHz", d.eq.bands_db[4]),
                b4k: eq_param("EQ 4 kHz", d.eq.bands_db[5]),
                b10k2: eq_param("EQ 10 kHz", d.eq.bands_db[6]),
                level: eq_param("EQ level", d.eq.level_db),
                legacy_b50: eq_param("EQ 50 Hz (v0.2)", 0.0).hide(),
                legacy_b120: eq_param("EQ 120 Hz (v0.2)", 0.0).hide(),
                legacy_b400: eq_param("EQ 400 Hz (v0.2)", 0.0).hide(),
                legacy_b500: eq_param("EQ 500 Hz (v0.2)", 0.0).hide(),
                legacy_b800: eq_param("EQ 800 Hz (v0.2)", 0.0).hide(),
                legacy_b4k5: eq_param("EQ 4.5 kHz (v0.2)", 0.0).hide(),
                legacy_b10k: eq_param("EQ 10 kHz (v0.2)", 0.0).hide(),
                legacy_low: db_param("Low (v0.1.0)", 0.0, -12.0, 12.0).hide(),
                legacy_mid: db_param("Mid (v0.1.0)", 0.0, -12.0, 12.0).hide(),
                legacy_high: db_param("High (v0.1.0)", 0.0, -12.0, 12.0).hide(),
            },
            tuner: TunerParams {
                on: BoolParam::new("Tuner", d.tuner.on),
                mute: BoolParam::new("Tuner mute", d.tuner.mute),
                reference: FloatParam::new("Tuner A4", d.tuner.reference_hz, FloatRange::Linear { min: 430.0, max: 450.0 })
                    .with_smoother(SmoothingStyle::Linear(30.0))
                    .with_step_size(0.1)
                    .with_unit(" Hz"),
            },
            synth: SynthParams {
                on: BoolParam::new("Synth", d.synth.on),
                dry: percent("Synth dry", d.synth.dry),
                synth: percent("Synth level", d.synth.synth),
                sens: percent("Synth sens", d.synth.sens),
                ctrl: percent("Synth ctrl", d.synth.ctrl),
                voice: EnumParam::new("Synth type", SynthVoice::Saw),
            },
            fuzz: FuzzParams {
                on: BoolParam::new("Fuzz", d.fuzz.on),
                fuzz: percent("Fuzz", d.fuzz.fuzz),
                tone: percent("Fuzz tone", d.fuzz.tone),
                blend: percent("Fuzz clean lows", d.fuzz.blend),
                level: db_param("Fuzz level", d.fuzz.level_db, -18.0, 12.0),
                bias: percent("Fuzz bias", d.fuzz.bias),
            },
            gate: GateParams {
                on: BoolParam::new("Noise gate", d.gate.on),
                threshold: db_param("Gate threshold", d.gate.threshold_db, -90.0, -20.0).with_step_size(1.0),
                release: time_param("Gate release", d.gate.release_ms, 10.0, 500.0),
                range: db_param("Gate range", d.gate.range_db, GATE_SILENCE_DB, 0.0).with_step_size(1.0),
                hold: time_param("Gate hold", d.gate.hold_ms, 0.0, 200.0),
                mains: EnumParam::new("Gate mains", MainsParam::Off),
            },
            phaser: PhaserParams {
                on: BoolParam::new("Phaser", d.phaser.on),
                rate: FloatParam::new("Phaser rate", d.phaser.rate_hz, FloatRange::Skewed { min: 0.05, max: 8.0, factor: FloatRange::skew_factor(-1.0) })
                    .with_unit(" Hz")
                    .with_value_to_string(Arc::new(|v| format!("{v:.2}"))),
                depth: percent("Phaser depth", d.phaser.depth),
                feedback: percent("Phaser resonance", d.phaser.feedback),
                mix: percent("Phaser mix", d.phaser.mix),
                legacy_character: EnumParam::new("Phaser character (v1)", PhaserCharacter::Jfet).hide(),
            },
            flanger: FlangerParams {
                on: BoolParam::new("Flanger", d.flanger.on),
                rate: FloatParam::new("Flanger rate", d.flanger.rate_hz, FloatRange::Skewed { min: 0.05, max: 5.0, factor: FloatRange::skew_factor(-1.0) })
                    .with_unit(" Hz")
                    .with_value_to_string(Arc::new(|v| format!("{v:.2}"))),
                depth: percent("Flanger depth", d.flanger.depth),
                feedback: percent("Flanger regen", d.flanger.feedback),
                mix: percent("Flanger mix", d.flanger.mix),
                sweep: BoolParam::new("Flanger log sweep", d.flanger.log_sweep),
                through_zero: BoolParam::new("Flanger through zero", d.flanger.through_zero),
                regen_invert: BoolParam::new("Flanger inverted regen", d.flanger.regen_invert),
            },
            tremolo: TremoloParams {
                on: BoolParam::new("Tremolo", d.tremolo.on),
                rate: FloatParam::new("Tremolo rate", d.tremolo.rate_hz, FloatRange::Skewed { min: TREMOLO_RATE_HZ.0, max: TREMOLO_RATE_HZ.1, factor: FloatRange::skew_factor(-1.0) })
                    .with_unit(" Hz")
                    .with_value_to_string(Arc::new(|v| format!("{v:.2}"))),
                depth: percent("Tremolo depth", d.tremolo.depth),
                square: BoolParam::new("Tremolo square (replaced)", false).hide(),
                shape: EnumParam::new("Tremolo shape", tremolo_shape_param(d.tremolo.shape)),
                lows: EnumParam::new("Tremolo lows", tremolo_lows_param(d.tremolo.lows)),
                stereo: EnumParam::new("Tremolo stereo", tremolo_stereo_param(d.tremolo.stereo)),
                sync: EnumParam::new("Tremolo sync", tremolo_sync_param(d.tremolo.sync)),
            },
            reverb: ReverbParams {
                on: BoolParam::new("Reverb", d.reverb.on),
                decay: percent("Reverb decay", d.reverb.decay),
                tone: percent("Reverb tone", d.reverb.tone),
                low_cut: FloatParam::new("Reverb low cut", d.reverb.low_cut, FloatRange::Linear { min: 0.0, max: 1.0 })
                    .with_value_to_string(Arc::new(|v| format!("{:.0} Hz", effects::reverb_low_cut_hz(v))))
                    .with_string_to_value(Arc::new(|s| parse_hz(s).map(|hz| log_knob(hz, 20.0, 25.0)))),
                mix: percent("Reverb mix", d.reverb.mix),
                legacy_engine: EnumParam::new("Reverb network (v1)", effects::ReverbEngine::Dense).hide(),
                duck: percent("Reverb duck", d.reverb.duck),
                trails: BoolParam::new("Reverb trails", d.reverb.trails),
            },
            wah: WahParams {
                on: BoolParam::new("Wah", d.wah.on),
                position: percent("Wah position", d.wah.position).with_smoother(SmoothingStyle::None),
                q: percent("Wah Q", d.wah.q),
                mix: percent("Wah mix", d.wah.mix),
                range: EnumParam::new("Wah range", if d.wah.range == 0 { WahRange::Bass } else { WahRange::Guitar }),
                lows: percent("Wah lows", d.wah.lows),
                q_follow: percent("Wah Q follow", d.wah.q_follow),
            },
            freeze: FreezeParams {
                on: BoolParam::new("Freeze", d.freeze.on),
                level: percent("Freeze level", d.freeze.level),
                dry: percent("Freeze dry", d.freeze.dry),
                swell: time_param("Freeze swell", d.freeze.swell_ms, 10.0, 2_000.0),
                octave: percent("Freeze octave", d.freeze.octave),
                octave_up: BoolParam::new("Freeze octave up", d.freeze.octave_up),
            },
            bitcrusher: BitcrusherParams {
                on: BoolParam::new("Bitcrusher", d.bitcrusher.on),
                bits: FloatParam::new("Bitcrusher bits", d.bitcrusher.bits, FloatRange::Linear { min: 1.0, max: 16.0 })
                    .with_smoother(SmoothingStyle::Linear(30.0))
                    .with_unit(" bit")
                    .with_value_to_string(Arc::new(|v| format!("{v:.1}"))),
                rate: FloatParam::new(
                    "Bitcrusher rate",
                    d.bitcrusher.rate_hz,
                    FloatRange::Skewed { min: 1_000.0, max: 22_000.0, factor: FloatRange::skew_factor(-1.0) },
                )
                .with_smoother(SmoothingStyle::Logarithmic(30.0))
                .with_value_to_string(Arc::new(|v| format!("{:.1} kHz", v / 1_000.0)))
                .with_string_to_value(Arc::new(|s| parse_hz(if s.to_ascii_lowercase().contains("hz") { s.to_owned() } else { format!("{s} kHz") }.as_str()))),
                mix: percent("Bitcrusher mix", d.bitcrusher.mix),
                lows: percent("Bitcrusher lows", d.bitcrusher.lows),
                level: db_param("Bitcrusher level", d.bitcrusher.level_db, -24.0, 12.0),
                alias: BoolParam::new("Bitcrusher alias filter", d.bitcrusher.alias),
            },
            pitch: PitchParams {
                on: BoolParam::new("Pitch shifter", d.pitch.on),
                semitones: FloatParam::new(
                    "Pitch shifter semitones",
                    d.pitch.semitones,
                    FloatRange::Linear { min: -12.0, max: 12.0 },
                )
                .with_smoother(SmoothingStyle::Linear(30.0))
                .with_unit(" st")
                .with_value_to_string(Arc::new(|v| format!("{v:+.1}"))),
                mix: percent("Pitch shifter mix", d.pitch.mix),
                level: db_param("Pitch shifter level", d.pitch.level_db, -24.0, 12.0),
            },
            overdrive: BassOverdriveParams {
                on: BoolParam::new("Bass overdrive", d.overdrive.on),
                drive: percent("Bass overdrive drive", d.overdrive.drive),
                tone: percent("Bass overdrive tone", d.overdrive.tone),
                lows: percent("Bass overdrive lows", d.overdrive.lows),
                level: db_param("Bass overdrive level", d.overdrive.level_db, -18.0, 12.0),
                thin: BoolParam::new("Bass overdrive thin", d.overdrive.thin),
            },
            multiband: MultibandParams {
                on: BoolParam::new("Multiband", d.multiband.on),
                amount: db_param("Multiband amount", d.multiband.amount_db, 0.0, 24.0),
                balance: FloatParam::new("Multiband balance", d.multiband.balance, FloatRange::Linear { min: -1.0, max: 1.0 })
                    .with_smoother(SmoothingStyle::Linear(30.0))
                    .with_value_to_string(Arc::new(|v| format!("{v:+.2}"))),
                blend: percent("Multiband blend", d.multiband.blend),
                output: db_param("Multiband output", d.multiband.output_db, -24.0, 12.0),
            },
            di: DiParams {
                on: BoolParam::new("DI preamp", d.di.on),
                blend: percent("DI clean blend", d.di.blend),
                drive: percent("DI drive", d.di.drive),
                valve: BoolParam::new("DI valve voicing", d.di.valve),
                low_cut: EnumParam::new("DI low cut", DiLowCutParam::nearest(d.di.low_cut_hz)),
                grunt: db_param("DI grunt", d.di.grunt_db, -12.0, 12.0),
                mid: db_param("DI mid", d.di.mid_db, -12.0, 12.0),
                mid_high: BoolParam::new("DI mid at 800 Hz", d.di.mid_high),
                attack: db_param("DI attack", d.di.attack_db, -12.0, 12.0),
                presence: db_param("DI presence", d.di.presence_db, -12.0, 12.0),
                level: db_param("DI level", d.di.level_db, -24.0, 12.0),
            },
            split: SplitParams {
                on: BoolParam::new("Split", d.split.on),
                crossover: BoolParam::new("Split crossover", d.split.crossover),
                freq: FloatParam::new(
                    "Split frequency",
                    d.split.freq_hz,
                    FloatRange::Skewed { min: SPLIT_MIN_HZ, max: SPLIT_MAX_HZ, factor: FloatRange::skew_factor(-1.0) },
                )
                .with_smoother(SmoothingStyle::Linear(30.0))
                .with_unit(" Hz")
                .with_value_to_string(Arc::new(|v| format!("{v:.0}"))),
            },
            merge: MergeParams {
                on: BoolParam::new("Merge", d.merge.on),
                level_a: db_param("Merge level A", d.merge.level_a_db, -60.0, 6.0),
                level_b: db_param("Merge level B", d.merge.level_b_db, -60.0, 6.0),
                pan_a: FloatParam::new("Merge pan A", d.merge.pan_a, FloatRange::Linear { min: -1.0, max: 1.0 })
                    .with_smoother(SmoothingStyle::Linear(30.0)),
                pan_b: FloatParam::new("Merge pan B", d.merge.pan_b, FloatRange::Linear { min: -1.0, max: 1.0 })
                    .with_smoother(SmoothingStyle::Linear(30.0)),
                flip_b: BoolParam::new("Merge B phase flip", d.merge.flip_b),
            },
            nam: NamParams {
                on: BoolParam::new("NAM", d.nam.on),
                input: db_param("NAM input", d.nam.input_db, -24.0, 24.0),
                output: db_param("NAM output", d.nam.output_db, -24.0, 24.0),
                blend: percent("NAM clean blend (v0.1.0)", 0.0).hide(),
                normalize: BoolParam::new("NAM normalize", d.nam.normalize),
                crossover: FloatParam::new(
                    "NAM crossover",
                    d.nam.crossover_hz,
                    FloatRange::Skewed { min: NAM_MIN_HZ, max: NAM_MAX_HZ, factor: FloatRange::skew_factor(-1.0) },
                )
                .with_smoother(SmoothingStyle::Linear(30.0))
                .with_unit(" Hz")
                .with_value_to_string(Arc::new(|v| format!("{v:.0}"))),
            },
            cab: CabParams {
                on: BoolParam::new("Cab", d.cab.on),
                mix: percent("Cab mix", d.cab.mix),
                level: db_param("Cab level", d.cab.level_db, -24.0, 12.0),
                low_cut: FloatParam::new("Cab low cut", d.cab.low_cut, FloatRange::Linear { min: 0.0, max: 1.0 })
                    .with_value_to_string(Arc::new(|v| format!("{:.0} Hz", amp::cab_low_cut_hz(v))))
                    .with_string_to_value(Arc::new(|s| parse_hz(s).map(|hz| log_knob(hz, 20.0, 10.0)))),
                high_cut: FloatParam::new("Cab high cut", d.cab.high_cut, FloatRange::Linear { min: 0.0, max: 1.0 })
                    .with_value_to_string(Arc::new(|v| format!("{:.1} kHz", amp::cab_high_cut_hz(v) / 1000.0)))
                    .with_string_to_value(Arc::new(|s| parse_hz(if s.to_ascii_lowercase().contains("hz") { s.to_owned() } else { format!("{s} kHz") }.as_str()).map(|hz| log_knob(hz, 2_000.0, 8.0)))),
                cab_type: EnumParam::new("Cab speaker", CabTypeParam::from_index(d.cab.cab_type)),
                enclosure: EnumParam::new("Cab enclosure", CabEnclosureParam::from_index(d.cab.enclosure)),
                mic: EnumParam::new("Cab mic", CabMicParam::from_index(d.cab.mic)),
            },
        }
    }
}

impl BassPedalboardParams {
    /// Each effect's footswitch.
    pub fn on(&self, pedal: chain::Pedal) -> &BoolParam {
        use chain::Pedal as P;
        match pedal {
            P::Comp => &self.comp.on,
            P::Oct => &self.oct.on,
            P::Drive => &self.drive.on,
            P::Filter => &self.filter.on,
            P::Chorus => &self.chorus.on,
            P::Delay => &self.delay.on,
            P::Eq => &self.eq.on,
            P::Tuner => &self.tuner.on,
            P::Multiband => &self.multiband.on,
            P::Synth => &self.synth.on,
            P::Fuzz => &self.fuzz.on,
            P::Gate => &self.gate.on,
            P::Phaser => &self.phaser.on,
            P::Flanger => &self.flanger.on,
            P::Tremolo => &self.tremolo.on,
            P::Reverb => &self.reverb.on,
            P::Wah => &self.wah.on,
            P::Freeze => &self.freeze.on,
            P::Crush => &self.bitcrusher.on,
            P::Pitch => &self.pitch.on,
            P::Overdrive => &self.overdrive.on,
            P::Di => &self.di.on,
            P::Split => &self.split.on,
            P::Merge => &self.merge.on,
            P::Nam => &self.nam.on,
            P::Cab => &self.cab.on,
        }
    }

    /// The controls as the engine takes them, for the start of a block. The footswitches and
    /// knobs are read once per block; the engine fades the footswitches itself.
    pub fn settings(&self) -> Settings {
        Settings {
            input_db: self.input.value(),
            output_db: self.output.value(),
            auto_gain: self.auto_gain.value(),
            output_tools: OutputToolSettings {
                rumble: self.rumble.value(),
                mono_low: self.mono_low.value(),
                small_speaker: self.small_speaker.value(),
                headphones: self.headphones.value(),
            },
            comp: CompSettings {
                on: self.comp.on.value(),
                input_db: self.comp.input.value(),
                attack_ms: self.comp.attack.value(),
                release_ms: self.comp.release.value(),
                ratio: self.comp.ratio.value().ratio(),
                output_db: self.comp.output.value(),
                blend: self.comp.blend.value(),
            },
            oct: OctSettings {
                on: self.oct.on.value(),
                sub: self.oct.sub.value(),
                dry: self.oct.dry.value(),
                up: self.oct.up.value(),
                sub2: self.oct.sub2.value(),
            },
            drive: DriveSettings {
                on: self.drive.on.value(),
                drive: self.drive.drive.value(),
                blend: self.drive.blend.value(),
                tight: self.drive.tight.value(),
                level_db: self.drive.level.value(),
                bass_db: self.drive.bass.value(),
                mid_db: self.drive.mid.value(),
                treble_db: self.drive.treble.value(),
                presence_db: self.drive.presence.value(),
                mid_high: self.drive.mid_high.value(),
                bass_low: self.drive.bass_low.value(),
            },
            filter: FilterSettings {
                on: self.filter.on.value(),
                sens: self.filter.sens.value(),
                res: self.filter.res.value(),
                down: self.filter.down.value(),
                dry: self.filter.dry.value(),
                fx: self.filter.fx.value(),
                decay_ms: self.filter.decay.value(),
            },
            chorus: ChorusSettings {
                on: self.chorus.on.value(),
                rate_hz: self.chorus.rate.value(),
                depth: self.chorus.depth.value(),
                mix: self.chorus.mix.value(),
                low_filter: self.chorus.low_filter.value(),
            },
            delay: DelaySettings {
                on: self.delay.on.value(),
                time_ms: self.delay.time.value(),
                feedback: self.delay.feedback.value(),
                mix: self.delay.mix.value(),
                low_cut_hz: self.delay.low_cut.value(),
                bbd: self.delay.mode.value() == DelayModeParam::Bbd,
                wobble: self.delay.wobble.value(),
                duck: self.delay.duck.value(),
                duck_depth: self.delay.duck_depth.value(),
                duck_release_s: self.delay.duck_release.value(),
                sync: self.delay.sync.value(),
                sync_beats: self.delay.division.value().beats(),
                mod_ms: self.delay.mod_depth.value(),
                mod_hz: self.delay.mod_rate.value(),
                trails: self.delay.trails.value(),
            },
            eq: EqSettings { on: self.eq.on.value(), bands_db: self.eq.bands().map(|b| b.value()), level_db: self.eq.level.value() },
            tuner: TunerSettings { on: self.tuner.on.value(), mute: self.tuner.mute.value(), reference_hz: self.tuner.reference.value() },
            synth: SynthSettings {
                on: self.synth.on.value(),
                dry: self.synth.dry.value(),
                synth: self.synth.synth.value(),
                sens: self.synth.sens.value(),
                ctrl: self.synth.ctrl.value(),
                voice: self.synth.voice.value() as usize,
            },
            fuzz: FuzzSettings {
                on: self.fuzz.on.value(),
                fuzz: self.fuzz.fuzz.value(),
                tone: self.fuzz.tone.value(),
                blend: self.fuzz.blend.value(),
                level_db: self.fuzz.level.value(),
                bias: self.fuzz.bias.value(),
            },
            gate: GateSettings {
                on: self.gate.on.value(),
                threshold_db: self.gate.threshold.value(),
                release_ms: self.gate.release.value(),
                range_db: self.gate.range.value(),
                hold_ms: self.gate.hold.value(),
                mains: self.gate.mains.value().gate_mains(),
            },
            phaser: PhaserSettings {
                on: self.phaser.on.value(),
                rate_hz: self.phaser.rate.value(),
                depth: self.phaser.depth.value(),
                feedback: self.phaser.feedback.value(),
                mix: self.phaser.mix.value(),
            },
            flanger: FlangerSettings {
                on: self.flanger.on.value(),
                rate_hz: self.flanger.rate.value(),
                depth: self.flanger.depth.value(),
                feedback: self.flanger.feedback.value(),
                mix: self.flanger.mix.value(),
                log_sweep: self.flanger.sweep.value(),
                through_zero: self.flanger.through_zero.value(),
                regen_invert: self.flanger.regen_invert.value(),
            },
            tremolo: TremoloSettings {
                on: self.tremolo.on.value(),
                rate_hz: self.tremolo.rate.value(),
                depth: self.tremolo.depth.value(),
                shape: match self.tremolo.shape.value() {
                    TremoloShapeParam::Sine => TremoloShape::Sine,
                    TremoloShapeParam::Square => TremoloShape::Square,
                    TremoloShapeParam::Optical => TremoloShape::Optical,
                },
                lows: match self.tremolo.lows.value() {
                    TremoloLowsParam::Pulse => TremoloLows::Pulse,
                    TremoloLowsParam::Steady => TremoloLows::Steady,
                    TremoloLowsParam::Opposite => TremoloLows::Opposite,
                },
                stereo: match self.tremolo.stereo.value() {
                    TremoloStereoParam::Same => TremoloStereo::Same,
                    TremoloStereoParam::Opposite => TremoloStereo::Opposite,
                },
                sync: match self.tremolo.sync.value() {
                    TremoloSyncParam::Free => TremoloSync::Free,
                    TremoloSyncParam::Bar => TremoloSync::Bar,
                    TremoloSyncParam::Half => TremoloSync::Half,
                    TremoloSyncParam::Quarter => TremoloSync::Quarter,
                    TremoloSyncParam::DottedQuarter => TremoloSync::DottedQuarter,
                    TremoloSyncParam::Eighth => TremoloSync::Eighth,
                    TremoloSyncParam::TripletEighth => TremoloSync::TripletEighth,
                    TremoloSyncParam::Sixteenth => TremoloSync::Sixteenth,
                },
            },
            reverb: ReverbSettings {
                on: self.reverb.on.value(),
                decay: self.reverb.decay.value(),
                tone: self.reverb.tone.value(),
                low_cut: self.reverb.low_cut.value(),
                mix: self.reverb.mix.value(),
                duck: self.reverb.duck.value(),
                trails: self.reverb.trails.value(),
            },
            wah: WahSettings {
                on: self.wah.on.value(),
                position: self.wah.position.value(),
                q: self.wah.q.value(),
                mix: self.wah.mix.value(),
                range: self.wah.range.value() as usize,
                lows: self.wah.lows.value(),
                q_follow: self.wah.q_follow.value(),
            },
            freeze: FreezeSettings {
                on: self.freeze.on.value(),
                level: self.freeze.level.value(),
                dry: self.freeze.dry.value(),
                swell_ms: self.freeze.swell.value(),
                octave: self.freeze.octave.value(),
                octave_up: self.freeze.octave_up.value(),
            },
            pitch: PitchSettings {
                on: self.pitch.on.value(),
                semitones: self.pitch.semitones.value(),
                mix: self.pitch.mix.value(),
                level_db: self.pitch.level.value(),
            },
            overdrive: BassOverdriveSettings {
                on: self.overdrive.on.value(),
                drive: self.overdrive.drive.value(),
                tone: self.overdrive.tone.value(),
                lows: self.overdrive.lows.value(),
                level_db: self.overdrive.level.value(),
                thin: self.overdrive.thin.value(),
            },
            di: DiSettings {
                on: self.di.on.value(),
                blend: self.di.blend.value(),
                drive: self.di.drive.value(),
                valve: self.di.valve.value(),
                low_cut_hz: self.di.low_cut.value().hz(),
                grunt_db: self.di.grunt.value(),
                mid_db: self.di.mid.value(),
                mid_high: self.di.mid_high.value(),
                attack_db: self.di.attack.value(),
                presence_db: self.di.presence.value(),
                level_db: self.di.level.value(),
            },
            bitcrusher: BitcrusherSettings {
                on: self.bitcrusher.on.value(),
                bits: self.bitcrusher.bits.value(),
                rate_hz: self.bitcrusher.rate.value(),
                mix: self.bitcrusher.mix.value(),
                lows: self.bitcrusher.lows.value(),
                level_db: self.bitcrusher.level.value(),
                alias: self.bitcrusher.alias.value(),
            },
            multiband: MultibandSettings {
                on: self.multiband.on.value(),
                amount_db: self.multiband.amount.value(),
                balance: self.multiband.balance.value(),
                blend: self.multiband.blend.value(),
                output_db: self.multiband.output.value(),
            },
            split: SplitSettings {
                on: self.split.on.value(),
                crossover: self.split.crossover.value(),
                freq_hz: self.split.freq.value(),
            },
            merge: MergeSettings {
                on: self.merge.on.value(),
                level_a_db: self.merge.level_a.value(),
                level_b_db: self.merge.level_b.value(),
                pan_a: self.merge.pan_a.value(),
                pan_b: self.merge.pan_b.value(),
                flip_b: self.merge.flip_b.value(),
            },
            nam: NamSettings {
                on: self.nam.on.value(),
                input_db: self.nam.input.value(),
                output_db: self.nam.output.value(),
                crossover_hz: self.nam.crossover.value(),
                normalize: self.nam.normalize.value(),
            },
            cab: CabSettings {
                on: self.cab.on.value(),
                mix: self.cab.mix.value(),
                level_db: self.cab.level.value(),
                low_cut: self.cab.low_cut.value(),
                high_cut: self.cab.high_cut.value(),
                cab_type: self.cab.cab_type.value() as usize,
                enclosure: self.cab.enclosure.value() as usize,
                mic: self.cab.mic.value() as usize,
            },
        }
    }
}

pub struct OpenBassPedalboard {
    params: Arc<BassPedalboardParams>,
    editor_state: Arc<EguiEditorState>,
    shared: Arc<Shared>,
    /// Builds the NAM and Cab pedals' engines off the audio thread (ADR 0021).
    loader: Arc<loading::Loader>,
    /// Created in `activate()`, once the sample rate is known.
    board: Option<Board>,
    /// The latency last reported to the host.
    latency: u32,
    /// MIDI footswitch state and routing, kept on the audio thread (ADR 0059).
    router: midi::Router,
    /// The last expression CC's value, when a CC is learned to the expression (ADR 0059).
    midi_expression: Option<f32>,
    /// The expression source after its 10 ms smoother (ADR 0060), and the rate it runs at.
    expr_smoothed: f32,
    sample_rate: f32,
}

/// What runs on the background thread: building the NAM pedal's model or the Cab pedal's IR.
pub enum Task {
    LoadModel,
    LoadCab,
}

impl Default for OpenBassPedalboard {
    fn default() -> Self {
        let params = Arc::new(BassPedalboardParams::default());
        let loader = Arc::new(loading::Loader::new(Arc::new(loading::Engines::default()), params.nam_path.clone(), params.ir_path.clone()));
        Self {
            params,
            editor_state: editor::default_state(),
            shared: Arc::new(Shared::default()),
            loader,
            board: None,
            latency: 0,
            router: midi::Router::new(),
            midi_expression: None,
            expr_smoothed: 0.0,
            sample_rate: 48_000.0,
        }
    }
}

const fn layout(channels: u32) -> AudioIOLayout {
    AudioIOLayout {
        main_input_channels: NonZeroU32::new(channels),
        main_output_channels: NonZeroU32::new(channels),
        names: PortNames { layout: None, main_input: Some("Input"), main_output: Some("Output"), aux_inputs: &[], aux_outputs: &[] },
        ..AudioIOLayout::const_default()
    }
}

impl Plugin for OpenBassPedalboard {
    const NAME: &'static str = "Open Bass Pedalboard";
    const VENDOR: &'static str = "hamelatoire";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    // Mono first: a bass track is usually mono.
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[layout(1), layout(2)];

    const SAMPLE_ACCURATE_AUTOMATION: bool = false;

    // MIDI CCs and program change reach `process` (ADR 0059): footswitch CCs, the expression CC
    // and program change. In VST3 this adds per-CC host parameters, which the host lists.
    const MIDI_INPUT: MidiConfig = MidiConfig::MidiCCs;

    type Editor = editor::Editor;
    type SysExMessage = ();
    type BackgroundTask = Task;

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn task_executor(&mut self) -> TaskExecutor<Self> {
        let loader = self.loader.clone();
        Box::new(move |task| match task {
            Task::LoadModel => loader.run_model(),
            Task::LoadCab => loader.run_cab(),
        })
    }

    fn editor(&mut self, async_executor: AsyncExecutor<Self>) -> Option<Self::Editor> {
        editor::create(self.editor_state.clone(), self.params.clone(), self.shared.clone(), self.loader.clone(), async_executor)
    }

    fn activate(
        &mut self,
        audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        context: &mut impl ActivateContext<Self>,
    ) -> bool {
        let channels = audio_io_layout.main_output_channels.map_or(2, |c| c.get() as usize);
        // The model and IR are built here, on the host's thread, at the session's rate, so the
        // board starts with them (ADR 0021).
        self.sample_rate = buffer_config.sample_rate;
        self.loader.sample_rate.store(buffer_config.sample_rate, Ordering::Relaxed);
        self.loader.bus_channels.store(channels.min(MAX_CHANNELS), Ordering::Relaxed);
        self.loader.build_model();
        self.loader.build_cab();
        let mut board = Board::with_engines(buffer_config.sample_rate, self.loader.engines.clone());
        board.set_block(&self.params.settings());
        board.set_order(&self.params.order.layout());
        // Takes the engines just posted, with a silent chunk.
        board.process_chunk(&mut [[0.0; MAX_CHANNELS]; 1], channels.min(MAX_CHANNELS));
        board.reset();
        self.loader.engines.collect();
        // Only the NAM pedal adds latency, and only when its model is resampled (ADR 0021).
        self.latency = board.latency() as u32;
        context.set_latency_samples(self.latency);
        self.board = Some(board);
        self.shared.channels.store(channels.min(MAX_CHANNELS), Ordering::Relaxed);
        true
    }

    fn reset(&mut self) {
        if let Some(board) = self.board.as_mut() {
            board.reset();
        }
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        // MIDI first (ADR 0059): footswitch toggles and the expression CC are kept here; a
        // preset load is left for the editor. Nothing in this loop allocates or locks.
        while let Some(event) = context.next_event() {
            if let NoteEvent::MidiCC { cc, .. } = &event {
                self.shared.midi_last_cc.store(*cc as u32, Ordering::Relaxed);
                self.shared.midi_cc_count.fetch_add(1, Ordering::Relaxed);
            }
            match self.router.route(&self.params.midi, &event) {
                Some(midi::Action::Toggle { .. }) => {
                    self.shared.midi_toggles.store(self.router.toggles, Ordering::Relaxed);
                }
                Some(midi::Action::Expression(value)) => self.midi_expression = Some(value),
                Some(midi::Action::LoadPreset(program)) => {
                    self.shared.program_request.store(program as u32 + 1, Ordering::Relaxed);
                }
                None => {}
            }
        }

        let Some(board) = self.board.as_mut() else {
            return ProcessStatus::Normal;
        };
        let shared = &*self.shared;
        let samples = buffer.samples();

        // The block's settings: the saved controls, then the MIDI footswitch toggles, then the
        // expression source aimed at its target (ADR 0059, ADR 0060).
        let mut settings = self.params.settings();
        midi::apply_toggles(&mut settings, self.router.toggles);
        let expr = &self.params.expr;
        let source = self.midi_expression.unwrap_or_else(|| expr.value.value());
        let shaped = expression::shape(source, expr.heel.value(), expr.toe.value(), expr.curve.value(), expr.invert.value());
        let alpha = expression::block_alpha(self.sample_rate, samples);
        self.expr_smoothed += (shaped - self.expr_smoothed) * alpha;
        expression::apply(&mut settings, expr.target.value(), shaped, self.expr_smoothed);

        board.set_tempo(context.transport().tempo);
        board.set_block(&settings);
        board.set_order(&self.params.order.layout());
        board.set_match_db(shared.match_db.load(Ordering::Relaxed));

        let mut in_peak = [0.0f32; MAX_CHANNELS];
        let mut out_peak = [0.0f32; MAX_CHANNELS];
        let channels = buffer.channels().min(MAX_CHANNELS);
        let io = buffer.as_slice();
        // A chunk at a time, so the NAM pedal's network runs on blocks (ADR 0021).
        let mut frames = [[0.0f32; MAX_CHANNELS]; amp::CHUNK];
        let mut start = 0;
        while channels > 0 && start < samples {
            let len = (samples - start).min(amp::CHUNK);
            for (t, frame) in frames[..len].iter_mut().enumerate() {
                for c in 0..channels {
                    frame[c] = io[c][start + t];
                    in_peak[c] = in_peak[c].max(frame[c].abs());
                }
            }
            board.process_chunk(&mut frames[..len], channels);
            for (t, frame) in frames[..len].iter().enumerate() {
                for c in 0..channels {
                    io[c][start + t] = frame[c];
                    out_peak[c] = out_peak[c].max(frame[c].abs());
                }
            }
            start += len;
        }
        let latency = board.latency() as u32;
        if latency != self.latency {
            self.latency = latency;
            context.set_latency_samples(latency);
        }

        for c in 0..MAX_CHANNELS {
            store_max(&shared.input_peak[c], gain_to_db(in_peak[c]));
            store_max(&shared.output_peak[c], gain_to_db(out_peak[c]));
        }
        let readout = board.readout();
        shared.comp_reduction_db.store(readout.comp_reduction_db, Ordering::Relaxed);
        for (store, &db) in shared.multiband_reduction_db.iter().zip(&readout.multiband_reduction_db) {
            store.store(db, Ordering::Relaxed);
        }
        shared.filter_cutoff_hz.store(readout.filter_cutoff_hz, Ordering::Relaxed);
        shared.tuner_hz.store(readout.tuner_hz, Ordering::Relaxed);
        shared.tuner_fit_hz.store(readout.tuner_fit_hz, Ordering::Relaxed);
        shared.tuner_reference_hz.store(readout.tuner_reference_hz, Ordering::Relaxed);
        shared.synth_hz.store(readout.synth_hz, Ordering::Relaxed);
        shared.gate_open.store(readout.gate_open, Ordering::Relaxed);
        shared.gate_level_db.store(readout.gate_level_db, Ordering::Relaxed);
        shared.freeze_holding.store(readout.freeze_holding, Ordering::Relaxed);
        shared.auto_gain_db.store(readout.auto_gain_db, Ordering::Relaxed);
        shared.level_db.store(readout.level_db, Ordering::Relaxed);
        ProcessStatus::Normal
    }
}

impl ClapPlugin for OpenBassPedalboard {
    const CLAP_ID: &'static str = "com.hamelatoire.bass-pedalboard";
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("A bass pedalboard: compressor, octaver, overdrive, envelope filter, chorus, delay and EQ in one chain");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[ClapFeature::AudioEffect, ClapFeature::Mono, ClapFeature::Stereo];
}

impl Vst3Plugin for OpenBassPedalboard {
    const VST3_CLASS_ID: [u8; 16] = *b"HamelatoireBpdl_";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[Vst3SubCategory::Fx, Vst3SubCategory::Distortion];
}

nice_export_clap!(OpenBassPedalboard);
nice_export_vst3!(OpenBassPedalboard);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn param_defaults_match_the_engine_defaults() {
        assert_eq!(BassPedalboardParams::default().settings(), Settings::default());
    }

    #[test]
    fn every_parameter_id_is_unique_and_there_are_no_pedals_on_by_default() {
        let params = BassPedalboardParams::default();
        let ids: Vec<String> = params.param_map().into_iter().map(|(id, _, _)| id).collect();
        let unique: std::collections::BTreeSet<_> = ids.iter().collect();
        assert_eq!(ids.len(), unique.len(), "{ids:?}");
        assert!(ids.iter().any(|i| i == "drive_drive") && ids.iter().any(|i| i == "comp_on"), "{ids:?}");
        let s = params.settings();
        assert!(chain::Pedal::ALL.iter().all(|&p| !params.on(p).value()));
        assert!(![s.comp.on, s.oct.on, s.drive.on, s.filter.on, s.chorus.on, s.delay.on, s.eq.on].contains(&true));
        // One synth type per voice.
        assert_eq!(SynthVoice::variants().len(), effects::SYNTH_VOICES);
    }

    #[test]
    fn the_v0_1_0_ids_that_were_replaced_still_load_but_are_hidden() {
        let params = BassPedalboardParams::default();
        let map = params.param_map();
        for id in ["eq_low", "eq_mid", "eq_high", "comp_sustain", "drive_tone", "filter_range", "filter_mix", "comp_detect", "comp_release_mode", "oct_track", "filter_mode", "phaser_character", "reverb_engine"] {
            let (_, ptr, _) = map.iter().find(|(i, _, _)| i == id).unwrap_or_else(|| panic!("{id} is gone"));
            assert!(unsafe { ptr.flags() }.contains(ParamFlags::HIDDEN), "{id}");
        }
        for id in ["eq_b40", "eq_b100", "eq_b250", "eq_b630", "eq_b1k6", "eq_b4k", "eq_b10k2", "eq_level"] {
            assert!(map.iter().any(|(i, _, _)| i == id), "{id}");
        }
        // The v0.2.x bands (ADR 0010) still load, hidden and unused (ADR 0043).
        for id in ["eq_b50", "eq_b120", "eq_b400", "eq_b500", "eq_b800", "eq_b4k5", "eq_b10k"] {
            let (_, ptr, _) = map.iter().find(|(i, _, _)| i == id).unwrap_or_else(|| panic!("{id} is gone"));
            assert!(unsafe { ptr.flags() }.contains(ParamFlags::HIDDEN), "{id}");
        }
    }

    #[test]
    fn every_parameter_reads_back_the_text_it_shows() {
        // What clap-validator's param-conversions test does: show each value as text, with its
        // unit, and read that text back. A host does the same when you type into a parameter.
        let params = BassPedalboardParams::default();
        for (id, ptr, _) in params.param_map() {
            for i in 0..=20 {
                let v = i as f32 / 20.0;
                let text = unsafe { ptr.normalized_value_to_string(v, true) };
                let back = unsafe { ptr.string_to_normalized_value(&text) };
                assert!(back.is_some(), "{id}: '{text}' doesn't read back");
                let again = unsafe { ptr.normalized_value_to_string(back.unwrap(), true) };
                assert_eq!(again, text, "{id}: '{text}' reads back as '{again}'");
            }
        }
    }

    #[test]
    fn the_tremolo_square_is_hidden_and_its_replacements_are_saved() {
        let params = BassPedalboardParams::default();
        let map = params.param_map();
        let (_, ptr, _) = map.iter().find(|(i, _, _)| i == "trem_square").expect("trem_square is gone");
        assert!(unsafe { ptr.flags() }.contains(ParamFlags::HIDDEN));
        for id in ["trem_shape", "trem_lows", "trem_stereo", "trem_sync"] {
            assert!(map.iter().any(|(i, _, _)| i == id), "{id}");
        }
        // The new defaults: a steady bass band, mono, free-running and a sine.
        let t = params.settings().tremolo;
        assert_eq!((t.shape, t.lows, t.stereo, t.sync), (TremoloShape::Sine, TremoloLows::Steady, TremoloStereo::Same, TremoloSync::Free));
    }

    #[test]
    fn the_order_is_saved_with_the_session() {
        let params = BassPedalboardParams::default();
        params.order.set(&chain::moved(&chain::DEFAULT_ORDER.into(), 6, 0).order);
        let saved = params.serialize_fields();
        assert!(saved.contains_key("order"), "{saved:?}");
        let loaded = BassPedalboardParams::default();
        assert_eq!(loaded.order.get(), chain::DEFAULT_ORDER);
        loaded.deserialize_fields(&saved);
        assert_eq!(loaded.order.get()[0], chain::Pedal::Eq);
    }

    #[test]
    fn the_widths_are_saved_with_the_session() {
        let params = BassPedalboardParams::default();
        let mut widths = [1.0; chain::KINDS];
        widths[chain::Pedal::Eq as usize] = 2.0;
        params.widths.set(&widths);
        let saved = params.serialize_fields();
        let loaded = BassPedalboardParams::default();
        loaded.deserialize_fields(&saved);
        assert_eq!(loaded.widths.get()[chain::Pedal::Eq as usize], 2.0);
    }

    #[test]
    fn the_board_page_is_saved_with_the_session() {
        let params = BassPedalboardParams::default();
        params.page.set(pages::Page::B);
        let saved = params.serialize_fields();
        assert!(saved.contains_key("board-page"), "{saved:?}");
        let loaded = BassPedalboardParams::default();
        loaded.deserialize_fields(&saved);
        assert_eq!(loaded.page.get(), pages::Page::B);
    }

    #[test]
    fn the_user_preset_name_is_saved_with_the_session() {
        let params = BassPedalboardParams::default();
        *params.user_preset.write().unwrap() = "Slap".to_owned();
        let saved = params.serialize_fields();
        assert!(saved.contains_key("user-preset"), "{saved:?}");
        let loaded = BassPedalboardParams::default();
        loaded.deserialize_fields(&saved);
        assert_eq!(loaded.user_preset.read().unwrap().as_str(), "Slap");
    }

    #[test]
    fn a_board_with_paths_is_saved_with_the_session() {
        use chain::Pedal as P;
        let params = BassPedalboardParams::default();
        let mut layout: chain::Layout = [P::Comp, P::Split, P::Drive, P::Oct, P::Merge, P::Eq, P::Delay].into();
        layout.path_b[2] = true;
        params.order.set_layout(&layout);
        let saved = params.serialize_fields();
        let loaded = BassPedalboardParams::default();
        loaded.deserialize_fields(&saved);
        assert_eq!(loaded.order.layout(), layout);
    }

    #[test]
    fn a_board_saved_before_paths_loads_as_one_straight_path() {
        use chain::Pedal as P;
        // Seven effects in the saved `order` and nothing else, as PR 6 and earlier saved it.
        let params = BassPedalboardParams::default();
        let mut saved = params.serialize_fields();
        saved.insert("order".to_owned(), "[6,0,1,2,3,4,5]".to_owned());
        let loaded = BassPedalboardParams::default();
        loaded.deserialize_fields(&saved);
        let layout = loaded.order.layout();
        assert_eq!(layout.order[0], P::Eq);
        assert_eq!(layout.path_b, [false; chain::SLOTS]);
        assert!(chain::paths_of(&layout.order).is_none());
    }

    #[test]
    fn the_nam_and_ir_files_are_saved_with_the_session() {
        let params = BassPedalboardParams::default();
        *params.nam_path.lock().unwrap() = "C:/captures/B-100.nam".to_owned();
        *params.ir_path.lock().unwrap() = "C:/irs/8x10.wav".to_owned();
        let saved = params.serialize_fields();
        assert!(saved.contains_key("nam-path") && saved.contains_key("ir-path"), "{saved:?}");
        let loaded = BassPedalboardParams::default();
        loaded.deserialize_fields(&saved);
        assert_eq!(loaded.nam_path.lock().unwrap().as_str(), "C:/captures/B-100.nam");
        assert_eq!(loaded.ir_path.lock().unwrap().as_str(), "C:/irs/8x10.wav");
    }

    #[test]
    fn the_pitch_shifter_adds_its_latency_on_a_split_and_never_allocates() {
        use chain::Pedal as P;
        let mut s = Settings::default();
        s.pitch.on = true;
        s.split.on = true;
        s.merge.on = true;
        let mut board = Board::new(48_000.0);
        board.set_block(&s);
        // On path B, so path A has to wait for it to join again.
        let layout: chain::Layout = [P::Split, P::Pitch, P::Drive, P::Merge, P::Eq, P::Delay, P::Comp].into();
        board.set_order(&chain::toggled(&layout, 1));
        let latency = pitch_shift::PitchShifter::new(48_000.0).latency();
        // A change waits for the output to fade out, so the board runs first.
        nice_assert_no_alloc::assert_no_alloc(|| {
            for i in 0..4_800 {
                let mut x = [(i as f32 * 0.05).sin(), (i as f32 * 0.05).sin()];
                board.process(&mut x);
                assert!(x.iter().all(|v| v.is_finite()));
            }
        });
        assert_eq!(board.latency(), latency);

        // On a straight chain the same delay is reported once.
        let straight: chain::Layout = [P::Pitch, P::Drive, P::Eq, P::Delay, P::Comp, P::Oct, P::Filter].into();
        board.set_order(&straight);
        for _ in 0..4_800 {
            let mut x = [0.1, 0.1];
            board.process(&mut x);
        }
        assert_eq!(board.latency(), latency);
    }

    #[test]
    fn processing_never_allocates() {
        let mut board = Board::new(48_000.0);
        let mut s = Settings::default();
        s.comp.on = true;
        s.delay.on = true;
        s.chorus.on = true;
        s.eq.on = true;
        s.filter.on = true;
        s.oct.on = true;
        s.drive.on = true;
        // `moved` allocates, but runs in the editor; the board only takes the result.
        let order = chain::moved(&chain::DEFAULT_ORDER.into(), 6, 0);
        nice_assert_no_alloc::assert_no_alloc(|| {
            board.set_block(&s);
            board.set_order(&order);
            for i in 0..4_800 {
                let mut x = [(i as f32 * 0.01).sin(), 0.0];
                board.process(&mut x);
            }
        });

        // And a board of the new effects, every one on, the tuner measuring several times.
        use chain::Pedal as P;
        let new_ones = [P::Tuner, P::Synth, P::Fuzz, P::Gate, P::Reverb, P::Wah, P::Freeze];
        let more = [P::Phaser, P::Flanger, P::Tremolo, P::Gate, P::Fuzz, P::Synth, P::Reverb];
        let mut s = Settings::default();
        s.tuner.on = true;
        s.tuner.mute = false;
        s.synth.on = true;
        s.fuzz.on = true;
        s.gate.on = true;
        s.phaser.on = true;
        s.flanger.on = true;
        s.tremolo.on = true;
        s.reverb.on = true;
        s.wah.on = true;
        s.freeze.on = true;
        // A board with paths: the Split on, crossover, effects on both paths, the Merge on.
        let mut split_settings = Settings::default();
        split_settings.split.on = true;
        split_settings.merge.on = true;
        split_settings.merge.flip_b = true;
        split_settings.drive.on = true;
        split_settings.eq.on = true;
        split_settings.delay.on = true;
        split_settings.reverb.on = true;
        let mut split_board = Board::new(48_000.0);
        let mut paths: chain::Layout = [P::Comp, P::Split, P::Drive, P::Tuner, P::Merge, P::Eq, P::Delay].into();
        paths.path_b[2] = true;
        split_board.set_order(&paths);
        nice_assert_no_alloc::assert_no_alloc(|| {
            split_board.set_block(&split_settings);
            let mut frame = [0.0f32; 2];
            for i in 0..9_600 {
                frame = [0.3 * (i as f32 * 0.007).sin(), 0.2 * (i as f32 * 0.011).cos()];
                split_board.process(&mut frame);
            }
            split_board.set_order(&chain::toggled(&paths, 2));
            for _ in 0..4_800 {
                split_board.process(&mut frame);
            }
        });

        let mut board = Board::new(48_000.0);
        board.set_order(&new_ones.into());
        nice_assert_no_alloc::assert_no_alloc(|| {
            board.set_block(&s);
            for i in 0..9_600 {
                let mut x = [0.3 * (i as f32 * 0.007).sin(), 0.0];
                board.process(&mut x);
            }
            board.set_order(&more.into());
            for i in 0..4_800 {
                let mut x = [0.3 * (i as f32 * 0.007).sin(), 0.0];
                board.process(&mut x);
            }
        });

        // The bitcrusher on one path of a split board, switched on and then moved to the other path.
        let mut crush = Settings::default();
        crush.bitcrusher.on = true;
        crush.split.on = true;
        crush.merge.on = true;
        let mut crush_board = Board::new(48_000.0);
        let mut layout: chain::Layout = [P::Split, P::Crush, P::Drive, P::Merge, P::Eq, P::Delay, P::Comp].into();
        layout.path_b[1] = true;
        crush_board.set_order(&layout);
        nice_assert_no_alloc::assert_no_alloc(|| {
            crush_board.set_block(&crush);
            let mut frame = [0.0f32; 2];
            for i in 0..9_600 {
                frame = [0.3 * (i as f32 * 0.007).sin(), 0.2 * (i as f32 * 0.011).cos()];
                crush_board.process(&mut frame);
            }
            crush_board.set_order(&chain::toggled(&layout, 1));
            for _ in 0..4_800 {
                crush_board.process(&mut frame);
            }
        });
    }
}
