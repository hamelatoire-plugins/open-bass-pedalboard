use crate::{BassPedalboardParams, Shared, FLOOR_DB};
use egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Shape as Path, Stroke, Vec2};
use nice_plug::{context::gui::GuiContext, editor::dpi::LogicalSize, prelude::*};
use nice_plug_egui::{
    create_egui_editor, resizable_window::ResizableWindow, EguiEditor, EguiEditorState, EguiNiceSettings, NiceEguiApp,
    RepaintNotifier,
};
use std::f32::consts::PI;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;

const BACKGROUND: Color32 = Color32::from_rgb(18, 20, 24);
const GRAPH: Color32 = Color32::from_rgb(12, 14, 18);
const GRID: Color32 = Color32::from_rgb(48, 54, 64);
const LABEL: Color32 = Color32::from_rgb(140, 148, 160);
const DIM: Color32 = Color32::from_gray(85);
const LEVEL: Color32 = Color32::from_rgb(90, 200, 130);
const HOT: Color32 = Color32::from_rgb(235, 80, 70);
const NEGATIVE: Color32 = Color32::from_rgb(110, 170, 230);

const WINDOW_SIZE: LogicalSize<f32> = LogicalSize::new(980.0, 600.0);
const MIN_SIZE: LogicalSize<f32> = LogicalSize::new(900.0, 560.0);

const METER_MIN: f32 = -60.0;
const METER_MAX: f32 = 6.0;
const FALL_DB_PER_SECOND: f32 = 30.0;

pub type Editor = EguiEditor<PedalboardEditor>;

pub fn default_state() -> Arc<EguiEditorState> {
    EguiEditorState::from_size(WINDOW_SIZE, 1.0)
}

pub fn create(editor_state: Arc<EguiEditorState>, params: Arc<BassPedalboardParams>, shared: Arc<Shared>) -> Option<Editor> {
    create_egui_editor(
        editor_state,
        RepaintNotifier::new(),
        EguiNiceSettings::new().with_resize_hint(ResizeHint::resizable().with_min_logical_size(MIN_SIZE)),
        PedalboardEditor { params, shared, gui: None, meters: Meters::default() },
    )
}

/// The meters as drawn: they jump up to a new peak and fall back slowly.
struct Meters {
    input: [f32; 2],
    output: [f32; 2],
    last: Option<Instant>,
}

impl Default for Meters {
    fn default() -> Self {
        Self { input: [FLOOR_DB; 2], output: [FLOOR_DB; 2], last: None }
    }
}

impl Meters {
    fn update(&mut self, shared: &Shared) {
        let now = Instant::now();
        let fall = self.last.map_or(0.0, |t| (now - t).as_secs_f32()) * FALL_DB_PER_SECOND;
        self.last = Some(now);
        for c in 0..2 {
            self.input[c] = (self.input[c] - fall).max(shared.input_peak[c].swap(FLOOR_DB, Ordering::Relaxed));
            self.output[c] = (self.output[c] - fall).max(shared.output_peak[c].swap(FLOOR_DB, Ordering::Relaxed));
        }
    }
}

pub struct PedalboardEditor {
    params: Arc<BassPedalboardParams>,
    shared: Arc<Shared>,
    /// Only set while the window is open.
    gui: Option<GuiContext>,
    meters: Meters,
}

impl NiceEguiApp for PedalboardEditor {
    fn build(
        &mut self,
        ctx: egui::Context,
        gui: GuiContext,
        _frame: &mut nice_plug_egui::Frame,
    ) -> Result<(), nice_plug_egui::baseview::HandlerError> {
        let mut style = (*ctx.global_style()).clone();
        style.visuals = egui::Visuals::dark();
        style.visuals.panel_fill = BACKGROUND;
        ctx.set_global_style(style);
        self.gui = Some(gui);
        Ok(())
    }

    fn editor_closed(&mut self) {
        self.gui = None;
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut nice_plug_egui::Frame) {
        let Some(gui) = self.gui.as_ref() else {
            return;
        };
        let setter = &gui.param_setter();
        let (params, shared) = (&*self.params, &*self.shared);
        self.meters.update(shared);
        let meters = &self.meters;
        ui.ctx().request_repaint();

        ResizableWindow::new("resize").min_size(Vec2::new(MIN_SIZE.width, MIN_SIZE.height)).show(ui, |ui| {
            egui::Frame::default().inner_margin(10.0).show(ui, |ui| {
                ui.label(RichText::new("OPEN BASS PEDALBOARD").size(17.0).strong().color(Color32::from_gray(225)));
                ui.add_space(6.0);
                let full = ui.available_rect_before_wrap();
                ui.allocate_rect(full, Sense::hover());
                board(ui, setter, full, params, shared, meters);
            });
        });
    }
}

fn set<P: Param>(setter: &ParamSetter, param: &P, value: P::Plain) {
    setter.begin_set_parameter(param);
    setter.set_parameter(param, value);
    setter.end_set_parameter(param);
}

/// The colour of each pedal, as its housing and its knob arcs.
const COMP: Color32 = Color32::from_rgb(90, 170, 220);
const OCT: Color32 = Color32::from_rgb(170, 120, 220);
const DRIVE: Color32 = Color32::from_rgb(235, 140, 60);
const FILTER: Color32 = Color32::from_rgb(110, 200, 120);
const CHORUS: Color32 = Color32::from_rgb(80, 200, 200);
const DELAY: Color32 = Color32::from_rgb(225, 190, 80);
const EQ: Color32 = Color32::from_rgb(220, 100, 130);

fn board(ui: &mut egui::Ui, setter: &ParamSetter, full: Rect, p: &BassPedalboardParams, shared: &Shared, meters: &Meters) {
    let gap = 10.0;
    let card_w = (full.width() - 3.0 * gap) / 4.0;
    let top_h = ((full.height() - gap) * 0.56).max(250.0);
    let card = |row: usize, col: usize| {
        let (y, h) = if row == 0 { (full.top(), top_h) } else { (full.top() + top_h + gap, full.height() - top_h - gap) };
        Rect::from_min_size(Pos2::new(full.left() + col as f32 * (card_w + gap), y), Vec2::new(card_w, h))
    };

    // Row one: the pedals up front in the chain.
    let r = card(0, 0);
    pedal(ui, setter, r, "COMPRESSOR", COMP, &p.comp.on, "Evens out loud and soft notes");
    knob(ui, setter, &p.comp.sustain, "SUSTAIN", "How hard the notes are squeezed: more holds notes longer and levels the playing", COMP, 0.0, cell(r, 0));
    let zero = p.comp.level.preview_normalized(0.0);
    knob(ui, setter, &p.comp.level, "LEVEL", "Output level of the compressor, on top of the automatic make-up gain", COMP, zero, cell(r, 1));
    gain_reduction(ui, r, shared.comp_reduction_db.load(Ordering::Relaxed));

    let r = card(0, 1);
    pedal(ui, setter, r, "OCTAVER", OCT, &p.oct.on, "Adds a note one octave down. Best on one note at a time");
    knob(ui, setter, &p.oct.sub, "OCTAVE", "The level of the note an octave below", OCT, 0.0, cell(r, 0));
    knob(ui, setter, &p.oct.dry, "DRY", "The level of the original note", OCT, 0.0, cell(r, 1));

    let r = card(0, 2);
    pedal(ui, setter, r, "OVERDRIVE", DRIVE, &p.drive.on, "Warm tube-like distortion");
    knob(ui, setter, &p.drive.drive, "DRIVE", "How hard the signal is pushed into distortion", DRIVE, 0.0, cell(r, 0));
    knob(ui, setter, &p.drive.tone, "TONE", "Darker to brighter. Turn it down to tame the fizz", DRIVE, 0.0, cell(r, 1));
    knob(ui, setter, &p.drive.blend, "BLEND", "Clean bass mixed in beside the drive, so the low end stays solid", DRIVE, 0.0, cell(r, 2));
    let zero = p.drive.level.preview_normalized(0.0);
    knob(ui, setter, &p.drive.level, "LEVEL", "The level of the distorted signal", DRIVE, zero, cell(r, 3));

    let r = card(0, 3);
    pedal(ui, setter, r, "ENVELOPE FILTER", FILTER, &p.filter.on, "A filter that opens and closes with how hard you play (auto-wah)");
    knob(ui, setter, &p.filter.sens, "SENS", "How much of your playing strength moves the filter", FILTER, 0.0, cell(r, 0));
    knob(ui, setter, &p.filter.range, "RANGE", "How high the filter opens", FILTER, 0.0, cell(r, 1));
    knob(ui, setter, &p.filter.res, "RES", "The peak at the cutoff: the quacky vowel sound", FILTER, 0.0, cell(r, 2));
    knob(ui, setter, &p.filter.mix, "MIX", "Filtered against the clean bass", FILTER, 0.0, cell(r, 3));
    let down = p.filter.down.value();
    let area = cell(r, 4);
    let button = Rect::from_center_size(Pos2::new(area.center().x, area.top() + 22.0), Vec2::new(area.width() - 8.0, 24.0));
    if ui
        .put(button, egui::Button::new(if down { "DOWN" } else { "UP" }))
        .on_hover_text("UP: the filter opens as you play harder. DOWN: it closes")
        .clicked()
    {
        set(setter, &p.filter.down, !down);
    }
    let hz = shared.filter_cutoff_hz.load(Ordering::Relaxed);
    if p.filter.on.value() && hz > 0.0 {
        ui.painter().text(
            Pos2::new(area.center().x, button.bottom() + 8.0),
            Align2::CENTER_TOP,
            format!("{hz:.0} Hz"),
            FontId::proportional(12.0),
            FILTER,
        );
    }

    // Row two: modulation and time, EQ, and the board's level.
    let r = card(1, 0);
    pedal(ui, setter, r, "CHORUS", CHORUS, &p.chorus.on, "Thickens the note. The lows stay out of the chorus, so the bass stays solid");
    knob(ui, setter, &p.chorus.rate, "RATE", "The speed of the sweep", CHORUS, 0.0, cell(r, 0));
    knob(ui, setter, &p.chorus.depth, "DEPTH", "How far the pitch wobbles", CHORUS, 0.0, cell(r, 1));
    knob(ui, setter, &p.chorus.mix, "MIX", "The level of the chorus", CHORUS, 0.0, cell(r, 2));

    let r = card(1, 1);
    pedal(ui, setter, r, "DELAY", DELAY, &p.delay.on, "Echoes. Each repeat is a little darker");
    knob(ui, setter, &p.delay.time, "TIME", "The time between echoes", DELAY, 0.0, cell(r, 0));
    knob(ui, setter, &p.delay.feedback, "REPEATS", "How many times the echo repeats", DELAY, 0.0, cell(r, 1));
    knob(ui, setter, &p.delay.mix, "MIX", "The level of the echoes", DELAY, 0.0, cell(r, 2));

    let r = card(1, 2);
    pedal(ui, setter, r, "EQ", EQ, &p.eq.on, "Bass, middle and treble, up to 12 dB each way");
    let low_zero = p.eq.low.preview_normalized(0.0);
    let mid_zero = p.eq.mid.preview_normalized(0.0);
    let high_zero = p.eq.high.preview_normalized(0.0);
    knob(ui, setter, &p.eq.low, "BASS", "Lows below about 100 Hz", EQ, low_zero, cell(r, 0));
    knob(ui, setter, &p.eq.mid, "MID", "The mids around 500 Hz", EQ, mid_zero, cell(r, 1));
    knob(ui, setter, &p.eq.high, "TREBLE", "The highs above about 3 kHz", EQ, high_zero, cell(r, 2));

    let r = card(1, 3);
    io_panel(ui, setter, r, p, shared, meters);
}

/// The knob cell `i` of a pedal: three to a row.
fn cell(card: Rect, i: usize) -> Rect {
    let width = (card.width() - 12.0) / 3.0;
    let (col, row) = (i % 3, i / 3);
    Rect::from_min_size(Pos2::new(card.left() + 6.0 + col as f32 * width, card.top() + 38.0 + row as f32 * 96.0), Vec2::new(width, 88.0))
}

/// A pedal's housing, its name and its footswitch with a light.
fn pedal(ui: &mut egui::Ui, setter: &ParamSetter, rect: Rect, name: &str, color: Color32, on: &BoolParam, hover: &str) {
    let enabled = on.value();
    let painter = ui.painter();
    painter.rect_filled(rect, 8.0, Color32::from_rgb(28, 32, 38));
    painter.rect_stroke(rect, 8.0, Stroke::new(if enabled { 2.0 } else { 1.0 }, if enabled { color } else { GRID }), egui::StrokeKind::Inside);
    painter.rect_filled(Rect::from_min_size(rect.min + Vec2::new(0.0, 0.0), Vec2::new(rect.width(), 5.0)), 4.0, if enabled { color } else { DIM });
    painter.text(rect.left_top() + Vec2::new(12.0, 14.0), Align2::LEFT_TOP, name, FontId::proportional(13.0), if enabled { Color32::from_gray(235) } else { LABEL });

    let foot = Rect::from_center_size(Pos2::new(rect.center().x, rect.bottom() - 26.0), Vec2::new(rect.width() * 0.5, 30.0));
    let response = ui.interact(foot, ui.scope_id().with(name), Sense::click()).on_hover_text(hover);
    if response.clicked() {
        set(setter, on, !enabled);
    }
    let painter = ui.painter();
    painter.rect_filled(foot, 15.0, Color32::from_gray(if response.hovered() { 78 } else { 60 }));
    painter.rect_stroke(foot, 15.0, Stroke::new(1.0, Color32::from_gray(110)), egui::StrokeKind::Inside);
    painter.text(foot.center(), Align2::CENTER_CENTER, if enabled { "ON" } else { "OFF" }, FontId::proportional(12.0), if enabled { Color32::WHITE } else { LABEL });
    let led = Pos2::new(rect.right() - 16.0, rect.top() + 22.0);
    if enabled {
        painter.circle_filled(led, 8.0, color.gamma_multiply(0.3));
    }
    painter.circle_filled(led, 5.0, if enabled { color } else { Color32::from_gray(50) });
}

fn gain_reduction(ui: &mut egui::Ui, card: Rect, reduction_db: f32) {
    let area = cell(card, 2);
    let painter = ui.painter();
    painter.text(Pos2::new(area.center().x, area.top() + 4.0), Align2::CENTER_TOP, "REDUCTION", FontId::proportional(11.0), LABEL);
    let bar = Rect::from_center_size(Pos2::new(area.center().x, area.top() + 36.0), Vec2::new(area.width() - 14.0, 10.0));
    painter.rect_filled(bar, 3.0, GRAPH);
    let amount = (-reduction_db / 20.0).clamp(0.0, 1.0);
    painter.rect_filled(Rect::from_min_size(bar.min, Vec2::new(bar.width() * amount, bar.height())), 3.0, COMP);
    painter.text(Pos2::new(area.center().x, bar.bottom() + 6.0), Align2::CENTER_TOP, format!("{reduction_db:.1} dB"), FontId::proportional(12.0), LABEL);
}

fn io_panel(ui: &mut egui::Ui, setter: &ParamSetter, rect: Rect, p: &BassPedalboardParams, shared: &Shared, meters: &Meters) {
    let painter = ui.painter();
    painter.rect_filled(rect, 8.0, Color32::from_rgb(24, 27, 32));
    painter.rect_stroke(rect, 8.0, Stroke::new(1.0, GRID), egui::StrokeKind::Inside);
    painter.text(rect.left_top() + Vec2::new(12.0, 14.0), Align2::LEFT_TOP, "LEVELS", FontId::proportional(13.0), LABEL);

    let zero_in = p.input.preview_normalized(0.0);
    let zero_out = p.output.preview_normalized(0.0);
    knob(ui, setter, &p.input, "INPUT", "Level into the first pedal. Raise it for a quiet pickup, lower it for an active one", Color32::from_gray(220), zero_in, cell(rect, 0));
    knob(ui, setter, &p.output, "OUTPUT", "The level out of the last pedal", Color32::from_gray(220), zero_out, cell(rect, 1));

    // Two small horizontal meters under the knobs.
    let channels = shared.channels.load(Ordering::Relaxed).clamp(1, 2);
    let painter = ui.painter();
    let x_of = |bar: Rect, db: f32| bar.left() + ((db - METER_MIN) / (METER_MAX - METER_MIN)).clamp(0.0, 1.0) * bar.width();
    for (i, (title, values)) in [("IN", &meters.input), ("OUT", &meters.output)].into_iter().enumerate() {
        let y = rect.bottom() - 62.0 + i as f32 * 26.0;
        painter.text(Pos2::new(rect.left() + 12.0, y + 5.0), Align2::LEFT_CENTER, title, FontId::proportional(12.0), LABEL);
        for c in 0..channels {
            let bar = Rect::from_min_size(Pos2::new(rect.left() + 48.0, y + c as f32 * 7.0), Vec2::new(rect.width() - 62.0, 6.0));
            painter.rect_filled(bar, 2.0, GRAPH);
            let db = values[c];
            let color = if db > 0.0 { HOT } else if db > -6.0 { Color32::from_rgb(230, 200, 80) } else { LEVEL };
            painter.rect_filled(Rect::from_min_max(bar.min, Pos2::new(x_of(bar, db), bar.bottom())), 2.0, color);
        }
    }
}

/// A knob with its name and value under it. Drag up and down to turn it (hold Shift for fine
/// steps), double-click to reset it. The arc fills from `origin`, a normalized value.
#[allow(clippy::too_many_arguments)]
fn knob<P: Param>(ui: &mut egui::Ui, setter: &ParamSetter, param: &P, label: &str, hover: &str, color: Color32, origin: f32, area: Rect) {
    let size = 44.0;
    let knob_rect = Rect::from_center_size(Pos2::new(area.center().x, area.top() + size / 2.0 + 4.0), Vec2::splat(size));
    let id = ui.scope_id().with(label).with(param.name());
    let response = ui.interact(knob_rect, id, Sense::click_and_drag()).on_hover_text(hover);

    if response.double_clicked() {
        set(setter, param, param.default_plain_value());
    } else if response.drag_started() {
        setter.begin_set_parameter(param);
        let start = param.unmodulated_normalized_value();
        ui.data_mut(|d| d.insert_temp(id, start));
    } else if response.dragged() {
        // Accumulate the drag separately, since the parameter rounds to its step size.
        let fine = ui.input(|i| i.modifiers.shift);
        let delta = -response.drag_delta().y / if fine { 1000.0 } else { 200.0 };
        let normalized = ui.data_mut(|d| {
            let value = d.get_temp_mut_or(id, param.unmodulated_normalized_value());
            *value = (*value + delta).clamp(0.0, 1.0);
            *value
        });
        setter.set_parameter_normalized(param, normalized);
    }
    if response.drag_stopped() {
        setter.end_set_parameter(param);
    }

    let painter = ui.painter();
    let centre = knob_rect.center();
    let radius = size / 2.0 - 3.0;
    let (start, sweep) = (0.75 * PI, 1.5 * PI);
    let arc = |from: f32, to: f32| -> Vec<Pos2> {
        (0..=32).map(|i| centre + Vec2::angled(start + sweep * (from + (to - from) * i as f32 / 32.0)) * radius).collect()
    };
    let value = param.unmodulated_normalized_value();
    let accent = if value < origin { NEGATIVE } else { color };
    painter.add(Path::line(arc(0.0, 1.0), Stroke::new(4.0, GRID)));
    painter.add(Path::line(arc(origin.min(value), origin.max(value)), Stroke::new(4.0, accent)));
    let hovered = response.hovered() || response.dragged();
    painter.circle_filled(centre, radius - 6.0, Color32::from_gray(if hovered { 70 } else { 55 }));
    let angle = start + sweep * value;
    painter.line_segment(
        [centre + Vec2::angled(angle) * (radius - 14.0), centre + Vec2::angled(angle) * (radius - 7.0)],
        Stroke::new(3.0, Color32::WHITE),
    );
    painter.text(Pos2::new(area.center().x, knob_rect.bottom() + 5.0), Align2::CENTER_TOP, label, FontId::proportional(12.0), Color32::from_gray(225));
    painter.text(Pos2::new(area.center().x, knob_rect.bottom() + 20.0), Align2::CENTER_TOP, param.to_string(), FontId::proportional(11.0), LABEL);
}
