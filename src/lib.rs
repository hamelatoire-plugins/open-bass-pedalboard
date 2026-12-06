use nice_plug::prelude::*;
use nice_plug_egui::EguiEditorState;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

mod editor;
pub mod chain;
pub mod layout;
pub mod dsp;
pub mod pedals;

use pedals::{
    Board, ChorusSettings, CompSettings, DelaySettings, DriveSettings, EqSettings, FilterSettings, OctSettings, Settings,
    COMP_RATIOS, EQ_BANDS, EQ_RANGE_DB, MAX_CHANNELS, MAX_DELAY_MS,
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
    /// The envelope filter's cutoff at the end of the last block, in Hz.
    pub filter_cutoff_hz: AtomicF32,
    pub channels: AtomicUsize,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            input_peak: std::array::from_fn(|_| AtomicF32::new(FLOOR_DB)),
            output_peak: std::array::from_fn(|_| AtomicF32::new(FLOOR_DB)),
            comp_reduction_db: AtomicF32::new(0.0),
            filter_cutoff_hz: AtomicF32::new(0.0),
            channels: AtomicUsize::new(2),
        }
    }
}

fn store_max(atomic: &AtomicF32, value: f32) {
    if value > atomic.load(Ordering::Relaxed) {
        atomic.store(value, Ordering::Relaxed);
    }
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

/// A graphic EQ slider: ±15 dB in half-dB steps.
fn eq_param(name: &str, default: f32) -> FloatParam {
    db_param(name, default, -EQ_RANGE_DB, EQ_RANGE_DB).with_step_size(0.5)
}

fn db_param(name: &str, default: f32, min: f32, max: f32) -> FloatParam {
    FloatParam::new(name, default, FloatRange::Linear { min, max })
        .with_smoother(SmoothingStyle::Linear(30.0))
        .with_step_size(0.1)
        .with_unit(" dB")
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
}

#[derive(Params)]
pub struct DriveParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "drive"]
    pub drive: FloatParam,
    #[id = "blend"]
    pub blend: FloatParam,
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
}

#[derive(Params)]
pub struct EqParams {
    #[id = "on"]
    pub on: BoolParam,
    #[id = "b50"]
    pub b50: FloatParam,
    #[id = "b120"]
    pub b120: FloatParam,
    #[id = "b400"]
    pub b400: FloatParam,
    #[id = "b500"]
    pub b500: FloatParam,
    #[id = "b800"]
    pub b800: FloatParam,
    #[id = "b4k5"]
    pub b4k5: FloatParam,
    #[id = "b10k"]
    pub b10k: FloatParam,
    #[id = "level"]
    pub level: FloatParam,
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
        [&self.b50, &self.b120, &self.b400, &self.b500, &self.b800, &self.b4k5, &self.b10k]
    }
}

#[derive(Params)]
pub struct BassPedalboardParams {
    /// The order of the pedals, saved with the session but not a parameter (ADR 0013).
    #[persist = "order"]
    pub order: chain::ChainOrder,
    /// How wide each pedal is on the board, saved with the session (ADR 0014).
    #[persist = "widths"]
    pub widths: layout::PedalWidths,
    #[id = "input"]
    pub input: FloatParam,
    #[id = "output"]
    pub output: FloatParam,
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
}

impl Default for BassPedalboardParams {
    fn default() -> Self {
        // One source for every default, so the engine's and the host's agree.
        let d = Settings::default();
        Self {
            order: chain::ChainOrder::default(),
            widths: layout::PedalWidths::default(),
            input: db_param("Input", d.input_db, -24.0, 24.0),
            output: db_param("Output", d.output_db, -24.0, 12.0),
            comp: CompParams {
                on: BoolParam::new("Compressor", d.comp.on),
                input: db_param("Comp input", d.comp.input_db, -12.0, 24.0),
                attack: time_param("Attack", d.comp.attack_ms, 0.1, 50.0),
                release: time_param("Release", d.comp.release_ms, 30.0, 1_500.0),
                ratio: EnumParam::new("Ratio", RatioParam::Four),
                output: db_param("Comp output", d.comp.output_db, -12.0, 24.0),
                legacy_sustain: percent("Sustain (v0.1.0)", 0.5).hide(),
            },
            oct: OctParams {
                on: BoolParam::new("Octaver", d.oct.on),
                dry: percent("Direct level", d.oct.dry),
                up: percent("+1 octave level", d.oct.up),
                sub: percent("-1 octave level", d.oct.sub),
                sub2: percent("-2 octave level", d.oct.sub2),
            },
            drive: DriveParams {
                on: BoolParam::new("Overdrive", d.drive.on),
                drive: percent("Drive", d.drive.drive),
                blend: percent("Clean blend", d.drive.blend),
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
            },
            eq: EqParams {
                on: BoolParam::new("EQ", d.eq.on),
                b50: eq_param("EQ 50 Hz", d.eq.bands_db[0]),
                b120: eq_param("EQ 120 Hz", d.eq.bands_db[1]),
                b400: eq_param("EQ 400 Hz", d.eq.bands_db[2]),
                b500: eq_param("EQ 500 Hz", d.eq.bands_db[3]),
                b800: eq_param("EQ 800 Hz", d.eq.bands_db[4]),
                b4k5: eq_param("EQ 4.5 kHz", d.eq.bands_db[5]),
                b10k: eq_param("EQ 10 kHz", d.eq.bands_db[6]),
                level: eq_param("EQ level", d.eq.level_db),
                legacy_low: db_param("Low (v0.1.0)", 0.0, -12.0, 12.0).hide(),
                legacy_mid: db_param("Mid (v0.1.0)", 0.0, -12.0, 12.0).hide(),
                legacy_high: db_param("High (v0.1.0)", 0.0, -12.0, 12.0).hide(),
            },
        }
    }
}

impl BassPedalboardParams {
    /// The controls as the engine takes them, for the start of a block. The footswitches and
    /// knobs are read once per block; the engine fades the footswitches itself.
    pub fn settings(&self) -> Settings {
        Settings {
            input_db: self.input.value(),
            output_db: self.output.value(),
            comp: CompSettings {
                on: self.comp.on.value(),
                input_db: self.comp.input.value(),
                attack_ms: self.comp.attack.value(),
                release_ms: self.comp.release.value(),
                ratio: self.comp.ratio.value().ratio(),
                output_db: self.comp.output.value(),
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
            },
            eq: EqSettings { on: self.eq.on.value(), bands_db: self.eq.bands().map(|b| b.value()), level_db: self.eq.level.value() },
        }
    }
}

pub struct OpenBassPedalboard {
    params: Arc<BassPedalboardParams>,
    editor_state: Arc<EguiEditorState>,
    shared: Arc<Shared>,
    /// Created in `activate()`, once the sample rate is known.
    board: Option<Board>,
}

impl Default for OpenBassPedalboard {
    fn default() -> Self {
        Self {
            params: Arc::new(BassPedalboardParams::default()),
            editor_state: editor::default_state(),
            shared: Arc::new(Shared::default()),
            board: None,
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

    type Editor = editor::Editor;
    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Self::Editor> {
        editor::create(self.editor_state.clone(), self.params.clone(), self.shared.clone())
    }

    fn activate(
        &mut self,
        audio_io_layout: &AudioIOLayout,
        buffer_config: &BufferConfig,
        context: &mut impl ActivateContext<Self>,
    ) -> bool {
        // The pedals add no latency (ADR 0003).
        context.set_latency_samples(0);
        let mut board = Board::new(buffer_config.sample_rate);
        board.set_block(&self.params.settings());
        board.set_order(&self.params.order.get());
        self.board = Some(board);
        let channels = audio_io_layout.main_output_channels.map_or(2, |c| c.get() as usize);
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
        _context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let Some(board) = self.board.as_mut() else {
            return ProcessStatus::Normal;
        };
        let shared = &*self.shared;
        board.set_block(&self.params.settings());
        board.set_order(&self.params.order.get());

        let mut in_peak = [0.0f32; MAX_CHANNELS];
        let mut out_peak = [0.0f32; MAX_CHANNELS];
        let mut frame = [0.0f32; MAX_CHANNELS];
        for mut samples in buffer.iter_samples() {
            let channels = samples.len().min(MAX_CHANNELS);
            for c in 0..channels {
                frame[c] = samples.get_mut(c).copied().unwrap_or(0.0);
                in_peak[c] = in_peak[c].max(frame[c].abs());
            }
            board.process(&mut frame[..channels]);
            for c in 0..channels {
                if let Some(sample) = samples.get_mut(c) {
                    *sample = frame[c];
                }
                out_peak[c] = out_peak[c].max(frame[c].abs());
            }
        }

        for c in 0..MAX_CHANNELS {
            store_max(&shared.input_peak[c], gain_to_db(in_peak[c]));
            store_max(&shared.output_peak[c], gain_to_db(out_peak[c]));
        }
        let readout = board.readout();
        shared.comp_reduction_db.store(readout.comp_reduction_db, Ordering::Relaxed);
        shared.filter_cutoff_hz.store(readout.filter_cutoff_hz, Ordering::Relaxed);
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
        assert!(![s.comp.on, s.oct.on, s.drive.on, s.filter.on, s.chorus.on, s.delay.on, s.eq.on].contains(&true));
    }

    #[test]
    fn the_v0_1_0_ids_that_were_replaced_still_load_but_are_hidden() {
        let params = BassPedalboardParams::default();
        let map = params.param_map();
        for id in ["eq_low", "eq_mid", "eq_high", "comp_sustain", "drive_tone", "filter_range", "filter_mix"] {
            let (_, ptr, _) = map.iter().find(|(i, _, _)| i == id).unwrap_or_else(|| panic!("{id} is gone"));
            assert!(unsafe { ptr.flags() }.contains(ParamFlags::HIDDEN), "{id}");
        }
        for id in ["eq_b50", "eq_b120", "eq_b400", "eq_b500", "eq_b800", "eq_b4k5", "eq_b10k", "eq_level"] {
            assert!(map.iter().any(|(i, _, _)| i == id), "{id}");
        }
    }

    #[test]
    fn the_order_is_saved_with_the_session() {
        let params = BassPedalboardParams::default();
        params.order.set(&chain::moved(&chain::DEFAULT_ORDER, 6, 0));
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
        let mut widths = [1.0; chain::PEDALS];
        widths[chain::Pedal::Eq as usize] = 2.0;
        params.widths.set(&widths);
        let saved = params.serialize_fields();
        let loaded = BassPedalboardParams::default();
        loaded.deserialize_fields(&saved);
        assert_eq!(loaded.widths.get()[chain::Pedal::Eq as usize], 2.0);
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
        let order = chain::moved(&chain::DEFAULT_ORDER, 6, 0);
        nice_assert_no_alloc::assert_no_alloc(|| {
            board.set_block(&s);
            board.set_order(&order);
            for i in 0..4_800 {
                let mut x = [(i as f32 * 0.01).sin(), 0.0];
                board.process(&mut x);
            }
        });
    }
}
