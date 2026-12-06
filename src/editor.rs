//! The window: the seven pedals as stompboxes on a board, wired by a cable from the input
//! jack to the output jack in signal order, each with a live display of what it does.

use crate::dsp::Coeffs;
use crate::pedals::{
    comp_threshold_db, drive_curve, drive_gain, filter_max_hz, filter_q, COMP_RATIO, EQ_HIGH_HZ, EQ_LOW_HZ, EQ_MID_HZ,
    FILTER_MIN_HZ,
};
use crate::{BassPedalboardParams, OpenBassPedalboard, Shared, FLOOR_DB};
use egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Shape as Path, Stroke, StrokeKind, Vec2};
use nice_plug::{context::gui::GuiContext, editor::dpi::LogicalSize, prelude::*};
use nice_plug_egui::{
    create_egui_editor, resizable_window::ResizableWindow, EguiEditor, EguiEditorState, EguiNiceSettings, NiceEguiApp,
    RepaintNotifier,
};
use std::f32::consts::{PI, TAU};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;

const BACKGROUND: Color32 = Color32::from_rgb(16, 17, 20);
/// The board the pedals sit on.
const BOARD: Color32 = Color32::from_rgb(24, 25, 29);
const BODY: Color32 = Color32::from_rgb(36, 38, 44);
const SCREEN: Color32 = Color32::from_rgb(11, 12, 15);
const GRID: Color32 = Color32::from_rgb(46, 50, 58);
const LABEL: Color32 = Color32::from_rgb(150, 156, 168);
const TEXT: Color32 = Color32::from_gray(232);
const DIM: Color32 = Color32::from_gray(90);
const CABLE: Color32 = Color32::from_rgb(58, 60, 68);
const CABLE_CORE: Color32 = Color32::from_rgb(120, 124, 136);
const LEVEL: Color32 = Color32::from_rgb(90, 200, 130);
const WARM: Color32 = Color32::from_rgb(230, 200, 80);
const HOT: Color32 = Color32::from_rgb(235, 80, 70);
const NEGATIVE: Color32 = Color32::from_rgb(110, 170, 230);

/// Each pedal's colour: its housing when on, its knob arcs and its display.
const COMP: Color32 = Color32::from_rgb(80, 160, 230);
const OCT: Color32 = Color32::from_rgb(165, 115, 230);
const DRIVE: Color32 = Color32::from_rgb(240, 135, 55);
const FILTER: Color32 = Color32::from_rgb(105, 205, 115);
const CHORUS: Color32 = Color32::from_rgb(70, 205, 205);
const DELAY: Color32 = Color32::from_rgb(230, 190, 70);
const EQ: Color32 = Color32::from_rgb(230, 95, 130);

const WINDOW_SIZE: LogicalSize<f32> = LogicalSize::new(1120.0, 700.0);
const MIN_SIZE: LogicalSize<f32> = LogicalSize::new(900.0, 600.0);

const METER_MIN: f32 = -60.0;
const METER_MAX: f32 = 6.0;
const FALL_DB_PER_SECOND: f32 = 30.0;
/// The sample rate the displays draw filter responses at.
const DISPLAY_RATE: f32 = 48_000.0;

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
            let full = ui.available_rect_before_wrap().shrink(12.0);
            ui.allocate_rect(full, Sense::hover());
            let header = Rect::from_min_size(full.min, Vec2::new(full.width(), 30.0));
            header_bar(ui, header, params);
            let board = Rect::from_min_max(Pos2::new(full.left(), header.bottom() + 8.0), full.max);
            pedalboard(ui, setter, board, params, shared, meters);
        });
    }
}

fn set<P: Param>(setter: &ParamSetter, param: &P, value: P::Plain) {
    setter.begin_set_parameter(param);
    setter.set_parameter(param, value);
    setter.end_set_parameter(param);
}

/// Blends `a` towards `b` by `t`, ignoring alpha.
fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let lerp = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(lerp(a.r(), b.r()), lerp(a.g(), b.g()), lerp(a.b(), b.b()))
}

fn header_bar(ui: &mut egui::Ui, rect: Rect, p: &BassPedalboardParams) {
    let painter = ui.painter();
    painter.text(rect.left_center(), Align2::LEFT_CENTER, "OPEN BASS PEDALBOARD", FontId::proportional(19.0), TEXT);
    painter.text(
        rect.left_center() + Vec2::new(246.0, 1.0),
        Align2::LEFT_CENTER,
        format!("v{}", OpenBassPedalboard::VERSION),
        FontId::proportional(11.0),
        DIM,
    );
    let on = [&p.comp.on, &p.oct.on, &p.drive.on, &p.filter.on, &p.chorus.on, &p.delay.on, &p.eq.on];
    let colors = [COMP, OCT, DRIVE, FILTER, CHORUS, DELAY, EQ];
    let count = on.iter().filter(|b| b.value()).count();
    // A row of lights, one per pedal in chain order, and how many are on.
    let mut x = rect.right();
    let text = if count == 0 { "all pedals off".to_owned() } else { format!("{count} of 7 on") };
    let galley = painter.layout_no_wrap(text, FontId::proportional(12.0), LABEL);
    x -= galley.size().x;
    painter.galley(Pos2::new(x, rect.center().y - galley.size().y / 2.0), galley, LABEL);
    x -= 14.0;
    for (b, color) in on.iter().zip(colors).rev() {
        let centre = Pos2::new(x - 5.0, rect.center().y);
        painter.circle_filled(centre, 4.5, if b.value() { color } else { Color32::from_gray(48) });
        x -= 14.0;
    }
}

/// What a pedal looks like and what it says on hover.
struct Pedal<'a> {
    number: usize,
    name: &'a str,
    color: Color32,
    on: &'a BoolParam,
    hover: &'a str,
}

fn pedalboard(ui: &mut egui::Ui, setter: &ParamSetter, area: Rect, p: &BassPedalboardParams, shared: &Shared, meters: &Meters) {
    ui.painter().rect_filled(area, 12.0, BOARD);
    let inner = area.shrink(12.0);
    let side = 78.0;
    let gap = 14.0;
    let row_gap = 24.0;
    let in_rect = Rect::from_min_size(inner.min, Vec2::new(side, inner.height()));
    let out_rect = Rect::from_min_max(Pos2::new(inner.right() - side, inner.top()), inner.max);
    let board = Rect::from_min_max(Pos2::new(in_rect.right() + gap, inner.top()), Pos2::new(out_rect.left() - gap, inner.bottom()));
    let row_h = (board.height() - row_gap) / 2.0;
    let row = |r: usize, i: usize, n: usize| {
        let w = (board.width() - gap * (n - 1) as f32) / n as f32;
        Rect::from_min_size(Pos2::new(board.left() + i as f32 * (w + gap), board.top() + r as f32 * (row_h + row_gap)), Vec2::new(w, row_h))
    };
    let pedals: [Rect; 7] = [row(0, 0, 4), row(0, 1, 4), row(0, 2, 4), row(0, 3, 4), row(1, 0, 3), row(1, 1, 3), row(1, 2, 3)];

    // The cable goes under everything, in signal order.
    let jack_y = |r: Rect| r.top() + 62.0;
    let y1 = jack_y(pedals[0]);
    let y2 = jack_y(pedals[4]);
    let mut route = vec![Pos2::new(in_rect.right(), y1)];
    for (i, r) in pedals.iter().enumerate() {
        if i == 4 {
            let turn_right = pedals[3].right() + gap / 2.0;
            let turn_left = board.left() - gap / 2.0;
            let mid = pedals[0].bottom() + row_gap / 2.0;
            route.extend([Pos2::new(turn_right, y1), Pos2::new(turn_right, mid), Pos2::new(turn_left, mid), Pos2::new(turn_left, y2)]);
        }
        route.push(Pos2::new(r.left(), jack_y(*r)));
        cable(ui, &route);
        route = vec![Pos2::new(r.right(), jack_y(*r))];
    }
    route.push(Pos2::new(out_rect.left(), y2));
    cable(ui, &route);

    io_column(ui, setter, in_rect, "INPUT", &p.input, "Level into the first pedal. Raise it for a quiet passive bass, lower it for a hot active one", &meters.input, shared, y1, true);
    io_column(ui, setter, out_rect, "OUTPUT", &p.output, "The level out of the last pedal", &meters.output, shared, y2, false);

    // 1. Compressor
    let r = pedals[0];
    let display = pedal(ui, setter, r, &Pedal { number: 1, name: "COMPRESSOR", color: COMP, on: &p.comp.on, hover: "Evens out loud and soft notes" });
    let zero = p.comp.level.preview_normalized(0.0);
    knobs(ui, setter, r, COMP, &[
        Knob::new(&p.comp.sustain, "SUSTAIN", "How hard the notes are squeezed: more holds notes longer and levels the playing", 0.0),
        Knob::new(&p.comp.level, "LEVEL", "Output level, on top of the automatic make-up gain", zero),
    ]);
    comp_display(ui, display, p, shared);

    // 2. Octaver
    let r = pedals[1];
    let display = pedal(ui, setter, r, &Pedal { number: 2, name: "OCTAVER", color: OCT, on: &p.oct.on, hover: "Adds a note one octave down. Best on one note at a time" });
    knobs(ui, setter, r, OCT, &[
        Knob::new(&p.oct.sub, "OCTAVE", "The level of the note an octave below", 0.0),
        Knob::new(&p.oct.dry, "DRY", "The level of the original note", 0.0),
    ]);
    octave_display(ui, display, p);

    // 3. Overdrive
    let r = pedals[2];
    let display = pedal(ui, setter, r, &Pedal { number: 3, name: "OVERDRIVE", color: DRIVE, on: &p.drive.on, hover: "Warm tube-like distortion" });
    let zero = p.drive.level.preview_normalized(0.0);
    knobs(ui, setter, r, DRIVE, &[
        Knob::new(&p.drive.drive, "DRIVE", "How hard the signal is pushed into distortion", 0.0),
        Knob::new(&p.drive.tone, "TONE", "Darker to brighter. Turn it down to tame the fizz", 0.0),
        Knob::new(&p.drive.blend, "BLEND", "Clean bass mixed in beside the drive, so the low end stays solid", 0.0),
        Knob::new(&p.drive.level, "LEVEL", "The level of the distorted signal", zero),
    ]);
    drive_display(ui, display, p);

    // 4. Envelope filter
    let r = pedals[3];
    let display = pedal(ui, setter, r, &Pedal { number: 4, name: "ENV FILTER", color: FILTER, on: &p.filter.on, hover: "A filter that opens and closes with how hard you play (auto-wah)" });
    knobs(ui, setter, r, FILTER, &[
        Knob::new(&p.filter.sens, "SENS", "How much of your playing strength moves the filter", 0.0),
        Knob::new(&p.filter.range, "RANGE", "How high the filter opens", 0.0),
        Knob::new(&p.filter.res, "RES", "The peak at the cutoff: the quacky vowel sound", 0.0),
        Knob::new(&p.filter.mix, "MIX", "Filtered against the clean bass", 0.0),
    ]);
    filter_display(ui, setter, display, p, shared);

    // 5. Chorus
    let r = pedals[4];
    let display = pedal(ui, setter, r, &Pedal { number: 5, name: "CHORUS", color: CHORUS, on: &p.chorus.on, hover: "Thickens the note. The lows stay out of the chorus, so the bass stays solid" });
    knobs(ui, setter, r, CHORUS, &[
        Knob::new(&p.chorus.rate, "RATE", "The speed of the sweep", 0.0),
        Knob::new(&p.chorus.depth, "DEPTH", "How far the pitch wobbles", 0.0),
        Knob::new(&p.chorus.mix, "MIX", "The level of the chorus", 0.0),
    ]);
    chorus_display(ui, display, p, shared);

    // 6. Delay
    let r = pedals[5];
    let display = pedal(ui, setter, r, &Pedal { number: 6, name: "DELAY", color: DELAY, on: &p.delay.on, hover: "Echoes. Each repeat is a little darker" });
    knobs(ui, setter, r, DELAY, &[
        Knob::new(&p.delay.time, "TIME", "The time between echoes", 0.0),
        Knob::new(&p.delay.feedback, "REPEATS", "How many times the echo repeats", 0.0),
        Knob::new(&p.delay.mix, "MIX", "The level of the echoes", 0.0),
    ]);
    delay_display(ui, display, p);

    // 7. EQ
    let r = pedals[6];
    let display = pedal(ui, setter, r, &Pedal { number: 7, name: "EQ", color: EQ, on: &p.eq.on, hover: "Bass, middle and treble, up to 12 dB each way" });
    knobs(ui, setter, r, EQ, &[
        Knob::new(&p.eq.low, "BASS", "The lows, as a shelf from about 100 Hz down", p.eq.low.preview_normalized(0.0)),
        Knob::new(&p.eq.mid, "MID", "The mids around 500 Hz", p.eq.mid.preview_normalized(0.0)),
        Knob::new(&p.eq.high, "TREBLE", "The highs, as a shelf from about 3 kHz up", p.eq.high.preview_normalized(0.0)),
    ]);
    eq_display(ui, display, p);
}

/// A patch cable along `points`, with an arrow where it plugs in.
fn cable(ui: &egui::Ui, points: &[Pos2]) {
    let painter = ui.painter();
    painter.add(Path::line(points.to_vec(), Stroke::new(6.0, CABLE)));
    painter.add(Path::line(points.to_vec(), Stroke::new(2.0, CABLE_CORE)));
    if let [.., from, to] = points {
        let dir = (*to - *from).normalized();
        let side = dir.rot90() * 5.0;
        let tip = *to;
        let back = tip - dir * 9.0;
        painter.add(Path::convex_polygon(vec![tip, back + side, back - side], CABLE_CORE, Stroke::NONE));
    }
}

/// The input or output end of the board: its level knob, meters and jack.
#[allow(clippy::too_many_arguments)]
fn io_column(
    ui: &mut egui::Ui,
    setter: &ParamSetter,
    rect: Rect,
    title: &str,
    param: &FloatParam,
    hover: &str,
    values: &[f32; 2],
    shared: &Shared,
    jack_y: f32,
    jack_right: bool,
) {
    let painter = ui.painter();
    painter.rect_filled(rect, 10.0, BODY);
    painter.rect_stroke(rect, 10.0, Stroke::new(1.0, GRID), StrokeKind::Inside);
    painter.text(Pos2::new(rect.center().x, rect.top() + 12.0), Align2::CENTER_TOP, title, FontId::proportional(13.0), TEXT);

    let knob_area = Rect::from_min_size(Pos2::new(rect.left(), rect.top() + 34.0), Vec2::new(rect.width(), 84.0));
    knob(ui, setter, param, "LEVEL", hover, Color32::from_gray(215), param.preview_normalized(0.0), 40.0, knob_area);

    // Meters, with a dB scale.
    let channels = shared.channels.load(Ordering::Relaxed).clamp(1, 2);
    let bars = Rect::from_min_max(Pos2::new(rect.center().x - 4.0, knob_area.bottom() + 16.0), Pos2::new(rect.center().x + 22.0, rect.bottom() - 34.0));
    let y_of = |db: f32| bars.bottom() - ((db - METER_MIN) / (METER_MAX - METER_MIN)).clamp(0.0, 1.0) * bars.height();
    let painter = ui.painter();
    for db in [0.0, -12.0, -24.0, -36.0, -48.0] {
        let y = y_of(db);
        painter.line_segment([Pos2::new(bars.left() - 6.0, y), Pos2::new(bars.left() - 2.0, y)], Stroke::new(1.0, DIM));
        painter.text(Pos2::new(bars.left() - 9.0, y), Align2::RIGHT_CENTER, format!("{db:.0}"), FontId::proportional(9.0), DIM);
    }
    let width = (bars.width() - 3.0 * (channels - 1) as f32) / channels as f32;
    for (c, &db) in values[..channels].iter().enumerate() {
        let left = bars.left() + c as f32 * (width + 3.0);
        let bar = Rect::from_min_max(Pos2::new(left, bars.top()), Pos2::new(left + width, bars.bottom()));
        painter.rect_filled(bar, 2.0, SCREEN);
        // Green, then amber from -6 dB, then red over 0 dB.
        for (from, to, color) in [(METER_MIN, -6.0, LEVEL), (-6.0, 0.0, WARM), (0.0, METER_MAX, HOT)] {
            if db > from {
                let top = y_of(db.min(to));
                painter.rect_filled(Rect::from_min_max(Pos2::new(bar.left(), top), Pos2::new(bar.right(), y_of(from))), 1.0, color);
            }
        }
    }
    let peak = values[..channels].iter().copied().fold(FLOOR_DB, f32::max);
    let text = if peak <= METER_MIN { "-∞".to_owned() } else { format!("{peak:.1}") };
    painter.text(Pos2::new(rect.center().x, rect.bottom() - 12.0), Align2::CENTER_BOTTOM, text, FontId::proportional(12.0), if peak > 0.0 { HOT } else { LABEL });

    // The jack the cable plugs into.
    let x = if jack_right { rect.right() } else { rect.left() };
    let jack = Pos2::new(x, jack_y);
    painter.circle_filled(jack, 9.0, Color32::from_gray(150));
    painter.circle_filled(jack, 6.0, Color32::from_gray(30));
}

/// A pedal's housing, number, name, light and footswitch. Returns the rect for its display.
fn pedal(ui: &mut egui::Ui, setter: &ParamSetter, rect: Rect, pedal: &Pedal) -> Rect {
    let on = pedal.on.value();
    let color = pedal.color;
    let painter = ui.painter();
    // The housing: tinted with the pedal's colour, more when it's on.
    painter.rect_filled(rect.translate(Vec2::new(0.0, 3.0)), 12.0, Color32::from_black_alpha(90));
    painter.rect_filled(rect, 12.0, mix(BODY, color, if on { 0.30 } else { 0.07 }));
    painter.rect_stroke(rect, 12.0, Stroke::new(1.5, mix(GRID, color, if on { 0.7 } else { 0.15 })), StrokeKind::Inside);

    // Number badge, name and status light.
    let badge = rect.left_top() + Vec2::new(20.0, 18.0);
    painter.circle_filled(badge, 9.0, if on { color } else { Color32::from_gray(60) });
    painter.text(badge, Align2::CENTER_CENTER, pedal.number.to_string(), FontId::proportional(11.0), if on { Color32::BLACK } else { LABEL });
    let name_size = (rect.width() / 12.5).clamp(11.5, 14.0);
    painter.text(badge + Vec2::new(16.0, 0.0), Align2::LEFT_CENTER, pedal.name, FontId::proportional(name_size), if on { TEXT } else { LABEL });
    let led = rect.right_top() + Vec2::new(-16.0, 18.0);
    if on {
        painter.circle_filled(led, 9.0, color.gamma_multiply(0.18));
        painter.circle_filled(led, 6.5, color.gamma_multiply(0.35));
    }
    painter.circle_filled(led, 4.5, if on { mix(color, Color32::WHITE, 0.35) } else { Color32::from_gray(45) });
    painter.circle_stroke(led, 5.0, Stroke::new(1.0, Color32::from_gray(20)));

    // The footswitch: a metal button that toggles the pedal.
    let centre = Pos2::new(rect.center().x, rect.bottom() - 30.0);
    let hit = Rect::from_center_size(centre, Vec2::splat(44.0));
    let response = ui.interact(hit, ui.scope_id().with(pedal.name), Sense::click()).on_hover_text(format!(
        "{}. Click to turn it {}",
        pedal.hover,
        if on { "off" } else { "on" }
    ));
    if response.clicked() {
        set(setter, pedal.on, !on);
    }
    let painter = ui.painter();
    let pressed = response.is_pointer_button_down_on();
    painter.circle_filled(centre, 20.0, Color32::from_gray(28));
    painter.circle_filled(centre, 17.0, Color32::from_gray(if response.hovered() { 175 } else { 150 }));
    painter.circle_filled(centre, if pressed { 11.0 } else { 13.0 }, Color32::from_gray(if pressed { 120 } else { 200 }));
    painter.circle_stroke(centre, 13.0, Stroke::new(1.0, Color32::from_gray(110)));
    let label_color = if on { mix(color, Color32::WHITE, 0.5) } else { DIM };
    painter.text(Pos2::new(rect.left() + 14.0, centre.y), Align2::LEFT_CENTER, if on { "ON" } else { "OFF" }, FontId::proportional(11.0), label_color);

    Rect::from_min_max(Pos2::new(rect.left() + 10.0, rect.top() + 120.0), Pos2::new(rect.right() - 10.0, rect.bottom() - 60.0))
}

struct Knob<'a> {
    param: &'a FloatParam,
    label: &'a str,
    hover: &'a str,
    origin: f32,
}

impl<'a> Knob<'a> {
    fn new(param: &'a FloatParam, label: &'a str, hover: &'a str, origin: f32) -> Self {
        Self { param, label, hover, origin }
    }
}

/// A pedal's knobs, in one row under its name.
fn knobs(ui: &mut egui::Ui, setter: &ParamSetter, rect: Rect, color: Color32, row: &[Knob]) {
    let width = (rect.width() - 12.0) / row.len() as f32;
    let size = (width - 10.0).clamp(26.0, 40.0);
    for (i, k) in row.iter().enumerate() {
        let area = Rect::from_min_size(Pos2::new(rect.left() + 6.0 + i as f32 * width, rect.top() + 38.0), Vec2::new(width, 80.0));
        knob(ui, setter, k.param, k.label, k.hover, color, k.origin, size, area);
    }
}

/// A pedal's screen and the colour to draw in it, dimmed while the pedal is off.
fn screen(ui: &egui::Ui, rect: Rect, color: Color32, on: bool) -> (egui::Painter, Color32) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 6.0, SCREEN);
    painter.rect_stroke(rect, 6.0, Stroke::new(1.0, Color32::from_gray(8)), StrokeKind::Inside);
    (painter, if on { color } else { mix(color, DIM, 0.75) })
}

fn caption(painter: &egui::Painter, rect: Rect, text: &str) {
    painter.text(rect.left_top() + Vec2::new(6.0, 4.0), Align2::LEFT_TOP, text, FontId::proportional(10.0), DIM);
}

fn value_text(painter: &egui::Painter, rect: Rect, text: String, color: Color32) {
    painter.text(rect.right_top() + Vec2::new(-6.0, 4.0), Align2::RIGHT_TOP, text, FontId::proportional(11.0), color);
}

/// The input-to-output curve for the Sustain setting, with the gain reduction as a bar.
fn comp_display(ui: &egui::Ui, rect: Rect, p: &BassPedalboardParams, shared: &Shared) {
    let on = p.comp.on.value();
    let (painter, color) = screen(ui, rect, COMP, on);
    let reduction = if on { shared.comp_reduction_db.load(Ordering::Relaxed) } else { 0.0 };
    caption(&painter, rect, "REDUCTION");
    value_text(&painter, rect, format!("{reduction:.1} dB"), color);

    let bar = Rect::from_min_max(Pos2::new(rect.left() + 8.0, rect.bottom() - 14.0), Pos2::new(rect.right() - 8.0, rect.bottom() - 7.0));
    painter.rect_filled(bar, 2.0, Color32::from_gray(30));
    let amount = (-reduction / 20.0).clamp(0.0, 1.0);
    painter.rect_filled(Rect::from_min_size(bar.min, Vec2::new(bar.width() * amount, bar.height())), 2.0, color);

    // The static curve, input -48..0 dB across, output the same up.
    let plot = Rect::from_min_max(Pos2::new(rect.left() + 8.0, rect.top() + 20.0), Pos2::new(rect.right() - 8.0, bar.top() - 6.0));
    if plot.height() < 12.0 {
        return;
    }
    let threshold = comp_threshold_db(p.comp.sustain.value());
    let to_pos = |input: f32, output: f32| {
        Pos2::new(plot.left() + (input + 48.0) / 48.0 * plot.width(), plot.bottom() - ((output + 48.0) / 48.0).clamp(0.0, 1.0) * plot.height())
    };
    painter.line_segment([to_pos(-48.0, -48.0), to_pos(0.0, 0.0)], Stroke::new(1.0, GRID));
    let curve: Vec<Pos2> = (0..=48)
        .map(|i| {
            let input = -48.0 + i as f32;
            let output = if input > threshold { threshold + (input - threshold) / COMP_RATIO } else { input };
            to_pos(input, output)
        })
        .collect();
    painter.add(Path::line(curve, Stroke::new(2.0, color)));
    let knee = to_pos(threshold, threshold);
    painter.circle_filled(knee, 3.0, color);
}

/// The original note and the octave below it, at the knobs' levels.
fn octave_display(ui: &egui::Ui, rect: Rect, p: &BassPedalboardParams) {
    let (painter, color) = screen(ui, rect, OCT, p.oct.on.value());
    caption(&painter, rect, "NOTE + OCTAVE");
    let plot = Rect::from_min_max(rect.min + Vec2::new(8.0, 20.0), rect.max - Vec2::new(8.0, 8.0));
    let (dry, sub) = (p.oct.dry.value(), p.oct.sub.value());
    let y_of = |v: f32| plot.center().y - v.clamp(-1.0, 1.0) * plot.height() * 0.45;
    painter.line_segment([Pos2::new(plot.left(), plot.center().y), Pos2::new(plot.right(), plot.center().y)], Stroke::new(1.0, GRID));
    let wave = |f: &dyn Fn(f32) -> f32| -> Vec<Pos2> {
        (0..=160).map(|i| {
            let t = i as f32 / 160.0;
            Pos2::new(plot.left() + t * plot.width(), y_of(f(t)))
        }).collect()
    };
    // Two cycles of the octave down, four of the note.
    painter.add(Path::line(wave(&|t| sub * 0.9 * (8.0 * (TAU * 2.0 * t).sin()).tanh()), Stroke::new(2.0, color)));
    painter.add(Path::line(wave(&|t| dry * (TAU * 4.0 * t).sin()), Stroke::new(1.2, LABEL.gamma_multiply(0.7))));
}

/// The clipping curve for the Drive setting, with the clean blend added.
fn drive_display(ui: &egui::Ui, rect: Rect, p: &BassPedalboardParams) {
    let (painter, color) = screen(ui, rect, DRIVE, p.drive.on.value());
    caption(&painter, rect, "CLIPPING");
    value_text(&painter, rect, format!("x{:.0}", drive_gain(p.drive.drive.value())), color);
    let plot = Rect::from_center_size(rect.center() + Vec2::new(0.0, 8.0), Vec2::splat((rect.height() - 22.0).min(rect.width() - 16.0)));
    if plot.height() < 12.0 {
        return;
    }
    let (gain, blend) = (drive_gain(p.drive.drive.value()), p.drive.blend.value());
    let to_pos = |x: f32, y: f32| Pos2::new(plot.center().x + x * plot.width() * 0.5, plot.center().y - y.clamp(-1.0, 1.0) * plot.height() * 0.5);
    painter.line_segment([to_pos(-1.0, 0.0), to_pos(1.0, 0.0)], Stroke::new(1.0, GRID));
    painter.line_segment([to_pos(0.0, -1.0), to_pos(0.0, 1.0)], Stroke::new(1.0, GRID));
    painter.line_segment([to_pos(-1.0, -1.0), to_pos(1.0, 1.0)], Stroke::new(1.0, GRID));
    // A full-scale input of 0.5 across, so the whole knob range shows.
    let norm = 1.0 / (0.7 + blend * 0.5);
    let curve: Vec<Pos2> = (0..=100)
        .map(|i| {
            let x = -1.0 + i as f32 / 50.0;
            let y = (drive_curve(x * 0.5 * gain) * 0.7 + x * 0.5 * blend) * norm;
            to_pos(x, y)
        })
        .collect();
    painter.add(Path::line(curve, Stroke::new(2.0, color)));
}

/// The low-pass response at the live cutoff, over the range the filter sweeps.
fn filter_display(ui: &mut egui::Ui, setter: &ParamSetter, rect: Rect, p: &BassPedalboardParams, shared: &Shared) {
    let on = p.filter.on.value();
    let (painter, color) = screen(ui, rect, FILTER, on);
    let down = p.filter.down.value();
    let f_max = filter_max_hz(p.filter.range.value());
    let live = shared.filter_cutoff_hz.load(Ordering::Relaxed);
    let cutoff = if on && live > 0.0 { live } else if down { f_max } else { FILTER_MIN_HZ };
    caption(&painter, rect, "SWEEP");

    let plot = Rect::from_min_max(rect.min + Vec2::new(6.0, 22.0), rect.max - Vec2::new(6.0, 6.0));
    let (lo, hi) = (40f32.ln(), 10_000f32.ln());
    let x_of = |f: f32| plot.left() + (f.ln() - lo) / (hi - lo) * plot.width();
    let y_of = |db: f32| plot.top() + (1.0 - (db + 30.0) / 50.0).clamp(0.0, 1.0) * plot.height();
    // The range the filter sweeps, shaded.
    painter.rect_filled(Rect::from_x_y_ranges(x_of(FILTER_MIN_HZ)..=x_of(f_max), plot.y_range()), 0.0, color.gamma_multiply(0.10));
    painter.line_segment([Pos2::new(plot.left(), y_of(0.0)), Pos2::new(plot.right(), y_of(0.0))], Stroke::new(1.0, GRID));
    let q = filter_q(p.filter.res.value());
    let mix = p.filter.mix.value();
    let curve: Vec<Pos2> = (0..=120)
        .map(|i| {
            let f = (lo + (hi - lo) * i as f32 / 120.0).exp();
            let r = f / cutoff;
            // The analog prototype of the engine's state-variable low-pass, with its level
            // compensation and the dry mix.
            let (re, im) = (1.0 - r * r, r / q);
            let den = re * re + im * im;
            let comp = 1.0 / q.sqrt().max(1.0);
            let (wet_re, wet_im) = (re / den * comp, -im / den * comp);
            let (out_re, out_im) = (1.0 - mix + mix * wet_re, mix * wet_im);
            let db = 10.0 * (out_re * out_re + out_im * out_im).max(1e-9).log10();
            Pos2::new(plot.left() + i as f32 / 120.0 * plot.width(), y_of(db))
        })
        .collect();
    painter.add(Path::line(curve, Stroke::new(2.0, color)));
    painter.line_segment([Pos2::new(x_of(cutoff), plot.top()), Pos2::new(x_of(cutoff), plot.bottom())], Stroke::new(1.0, color.gamma_multiply(0.6)));
    value_text(&painter, rect, format!("{cutoff:.0} Hz"), color);

    // The direction switch, in the footer opposite the ON/OFF label.
    let button = Rect::from_min_size(Pos2::new(rect.right() - 42.0, rect.bottom() + 21.0), Vec2::new(42.0, 18.0));
    let text = egui::RichText::new(if down { "DOWN" } else { "UP" }).size(10.0).color(if on { TEXT } else { LABEL });
    if ui
        .put(button, egui::Button::new(text).fill(Color32::from_gray(40)))
        .on_hover_text("UP: the filter opens as you play harder. DOWN: it closes. Click to switch")
        .clicked()
    {
        set(setter, &p.filter.down, !down);
    }
}

/// The chorus's sweep, with a dot for each channel moving at the Rate.
fn chorus_display(ui: &egui::Ui, rect: Rect, p: &BassPedalboardParams, shared: &Shared) {
    let on = p.chorus.on.value();
    let (painter, color) = screen(ui, rect, CHORUS, on);
    caption(&painter, rect, "SWEEP");
    value_text(&painter, rect, p.chorus.rate.to_string(), color);
    let plot = Rect::from_min_max(rect.min + Vec2::new(8.0, 22.0), rect.max - Vec2::new(8.0, 8.0));
    let depth = p.chorus.depth.value().max(0.02);
    let y_of = |phase: f32| plot.center().y - (phase * TAU).sin() * depth * plot.height() * 0.45;
    painter.line_segment([Pos2::new(plot.left(), plot.center().y), Pos2::new(plot.right(), plot.center().y)], Stroke::new(1.0, GRID));
    let points: Vec<Pos2> = (0..=120).map(|i| {
        let t = i as f32 / 120.0;
        Pos2::new(plot.left() + t * plot.width(), y_of(t))
    }).collect();
    painter.add(Path::line(points, Stroke::new(2.0, color.gamma_multiply(0.7))));
    // The editor's own clock: a picture of the motion, not the engine's exact phase.
    let phase = if on { (ui.input(|i| i.time) as f32 * p.chorus.rate.value()).fract() } else { 0.0 };
    painter.circle_filled(Pos2::new(plot.left() + phase * plot.width(), y_of(phase)), 4.5, color);
    if shared.channels.load(Ordering::Relaxed) > 1 {
        let right = (phase + 0.25).fract();
        painter.circle_stroke(Pos2::new(plot.left() + right * plot.width(), y_of(right)), 4.5, Stroke::new(1.5, color));
    }
}

/// The note and its echoes over time, each at its level.
fn delay_display(ui: &egui::Ui, rect: Rect, p: &BassPedalboardParams) {
    let (painter, color) = screen(ui, rect, DELAY, p.delay.on.value());
    caption(&painter, rect, "ECHOES");
    let time = p.delay.time.value();
    let window = (time * 6.0).clamp(400.0, 3_000.0);
    value_text(&painter, rect, format!("{:.1} s", window / 1000.0), DIM);
    let plot = Rect::from_min_max(rect.min + Vec2::new(10.0, 22.0), rect.max - Vec2::new(10.0, 8.0));
    painter.line_segment([plot.left_bottom(), plot.right_bottom()], Stroke::new(1.0, GRID));
    let x_of = |ms: f32| plot.left() + ms / window * plot.width();
    let tap = |ms: f32, level: f32, c: Color32| {
        let x = x_of(ms);
        let top = plot.bottom() - level.clamp(0.0, 1.0) * plot.height();
        painter.line_segment([Pos2::new(x, plot.bottom()), Pos2::new(x, top)], Stroke::new(3.0, c));
        painter.circle_filled(Pos2::new(x, top), 2.5, c);
    };
    tap(0.0, 1.0, LABEL.gamma_multiply(0.7));
    let (feedback, mix) = (p.delay.feedback.value(), p.delay.mix.value());
    let mut level = mix;
    let mut n = 1;
    while level > 0.01 && n as f32 * time <= window {
        // Each repeat goes through the darkening filter; draw it a little fainter.
        tap(n as f32 * time, level, color.gamma_multiply(1.0 - 0.06 * (n - 1) as f32));
        level *= feedback;
        n += 1;
    }
}

/// The EQ's combined response.
fn eq_display(ui: &egui::Ui, rect: Rect, p: &BassPedalboardParams) {
    let (painter, color) = screen(ui, rect, EQ, p.eq.on.value());
    caption(&painter, rect, "RESPONSE");
    let plot = Rect::from_min_max(rect.min + Vec2::new(6.0, 20.0), rect.max - Vec2::new(6.0, 14.0));
    let (lo, hi) = (30f32.ln(), 12_000f32.ln());
    let x_of = |f: f32| plot.left() + (f.ln() - lo) / (hi - lo) * plot.width();
    let y_of = |db: f32| plot.center().y - (db / 15.0).clamp(-1.0, 1.0) * plot.height() * 0.5;
    for db in [-12.0, 0.0, 12.0] {
        let y = y_of(db);
        painter.line_segment([Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)], Stroke::new(1.0, if db == 0.0 { GRID } else { Color32::from_gray(28) }));
    }
    for (f, name) in [(EQ_LOW_HZ, "100"), (EQ_MID_HZ, "500"), (EQ_HIGH_HZ, "3k")] {
        painter.text(Pos2::new(x_of(f), rect.bottom() - 3.0), Align2::CENTER_BOTTOM, name, FontId::proportional(9.0), DIM);
    }
    let bands = [
        Coeffs::low_shelf(DISPLAY_RATE, EQ_LOW_HZ, p.eq.low.value()),
        Coeffs::peaking(DISPLAY_RATE, EQ_MID_HZ, 0.8, p.eq.mid.value()),
        Coeffs::high_shelf(DISPLAY_RATE, EQ_HIGH_HZ, p.eq.high.value()),
    ];
    let curve: Vec<Pos2> = (0..=120)
        .map(|i| {
            let f = (lo + (hi - lo) * i as f32 / 120.0).exp();
            let db: f32 = bands.iter().map(|b| b.magnitude_db(DISPLAY_RATE, f)).sum();
            Pos2::new(plot.left() + i as f32 / 120.0 * plot.width(), y_of(db))
        })
        .collect();
    painter.add(Path::line(curve, Stroke::new(2.0, color)));
}

/// A knob with its name and value under it. Drag up and down to turn it (hold Shift for fine
/// steps), double-click to reset it. The arc fills from `origin`, a normalized value.
#[allow(clippy::too_many_arguments)]
fn knob<P: Param>(ui: &mut egui::Ui, setter: &ParamSetter, param: &P, label: &str, hover: &str, color: Color32, origin: f32, size: f32, area: Rect) {
    let knob_rect = Rect::from_center_size(Pos2::new(area.center().x, area.top() + size / 2.0 + 2.0), Vec2::splat(size));
    let id = ui.scope_id().with(param.name());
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
    let radius = size / 2.0;
    let (start, sweep) = (0.75 * PI, 1.5 * PI);
    let arc = |from: f32, to: f32| -> Vec<Pos2> {
        (0..=32).map(|i| centre + Vec2::angled(start + sweep * (from + (to - from) * i as f32 / 32.0)) * radius).collect()
    };
    let value = param.unmodulated_normalized_value();
    let accent = if value < origin { NEGATIVE } else { color };
    painter.add(Path::line(arc(0.0, 1.0), Stroke::new(3.0, Color32::from_black_alpha(120))));
    painter.add(Path::line(arc(origin.min(value), origin.max(value)), Stroke::new(3.0, accent)));
    // The cap: a dark knob with a lighter rim and a white pointer.
    let hovered = response.hovered() || response.dragged();
    let cap = radius - 5.0;
    painter.circle_filled(centre + Vec2::new(0.0, 1.5), cap, Color32::from_black_alpha(110));
    painter.circle_filled(centre, cap, Color32::from_gray(if hovered { 52 } else { 38 }));
    painter.circle_stroke(centre, cap, Stroke::new(1.0, Color32::from_gray(if hovered { 110 } else { 80 })));
    let angle = start + sweep * value;
    painter.line_segment([centre + Vec2::angled(angle) * (cap * 0.25), centre + Vec2::angled(angle) * (cap - 2.0)], Stroke::new(2.5, Color32::WHITE));
    // Smaller text where four knobs share a narrow pedal.
    let (label_size, value_size) = if area.width() < 46.0 { (9.5, 9.0) } else { (11.0, 10.0) };
    painter.text(Pos2::new(area.center().x, knob_rect.bottom() + 5.0), Align2::CENTER_TOP, label, FontId::proportional(label_size), TEXT);
    painter.text(Pos2::new(area.center().x, knob_rect.bottom() + 18.0), Align2::CENTER_TOP, param.to_string(), FontId::proportional(value_size), LABEL);
}
