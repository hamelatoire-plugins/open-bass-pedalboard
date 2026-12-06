//! The window: the seven pedals as stompboxes on a board, wired by a cable from the input
//! jack to the output jack in signal order, each with a live display of what it does.

use crate::chain::{moved, Order, Pedal as Kind, DEFAULT_ORDER, PEDALS};
use crate::dsp::Coeffs;
use crate::layout::{resized, row_widths, MIN_PEDAL_WIDTH};
use crate::pedals::{
    comp_gain_db, eq_band, filter_q, drive_tone_stack, FILTER_MAX_HZ, COMP_THRESHOLD_DB, EQ_BANDS, EQ_BANDS_HZ, EQ_RANGE_DB,
    FILTER_MIN_HZ,
};
use crate::{BassPedalboardParams, OpenBassPedalboard, RatioParam, Shared, FLOOR_DB};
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
    let order = p.order.get();
    let on_of = |kind: Kind| match kind {
        Kind::Comp => &p.comp.on,
        Kind::Oct => &p.oct.on,
        Kind::Drive => &p.drive.on,
        Kind::Filter => &p.filter.on,
        Kind::Chorus => &p.chorus.on,
        Kind::Delay => &p.delay.on,
        Kind::Eq => &p.eq.on,
    };
    let count = order.iter().filter(|&&k| on_of(k).value()).count();
    // A row of lights, one per pedal in chain order, and how many are on.
    let mut x = rect.right();
    let text = if count == 0 { "all pedals off".to_owned() } else { format!("{count} of 7 on") };
    let galley = painter.layout_no_wrap(text, FontId::proportional(12.0), LABEL);
    x -= galley.size().x;
    painter.galley(Pos2::new(x, rect.center().y - galley.size().y / 2.0), galley, LABEL);
    x -= 14.0;
    for &kind in order.iter().rev() {
        let centre = Pos2::new(x - 5.0, rect.center().y);
        painter.circle_filled(centre, 4.5, if on_of(kind).value() { pedal_color(kind) } else { Color32::from_gray(48) });
        x -= 14.0;
    }
    if order != DEFAULT_ORDER || !p.widths.is_default() {
        let button = Rect::from_min_max(Pos2::new(x - 108.0, rect.center().y - 10.0), Pos2::new(x - 8.0, rect.center().y + 10.0));
        let text = egui::RichText::new("RESET LAYOUT").size(10.0).color(TEXT);
        if ui
            .put(button, egui::Button::new(text).fill(Color32::from_gray(40)))
            .on_hover_text("Put the pedals back in their usual order (compressor, octaver, overdrive, envelope filter, chorus, delay, EQ) and make them all the same width")
            .clicked()
        {
            p.order.set(&DEFAULT_ORDER);
            p.widths.reset();
        }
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
    let order = p.order.get();
    let weights = p.widths.get();
    // The slots on the board, in signal order: four along the top, three along the bottom,
    // each as wide as its pedal's share of the row (ADR 0014).
    let mut slots = [Rect::NOTHING; PEDALS];
    for (r, range) in ROWS.iter().enumerate() {
        let n = range.len();
        let row_weights: Vec<f32> = range.clone().map(|slot| weights[order[slot] as usize]).collect();
        let widths = row_widths(&row_weights, board.width() - gap * (n - 1) as f32, MIN_PEDAL_WIDTH);
        let top = board.top() + r as f32 * (row_h + row_gap);
        let mut x = board.left();
        for (slot, w) in range.clone().zip(widths) {
            slots[slot] = Rect::from_min_size(Pos2::new(x, top), Vec2::new(w, row_h));
            x += w + gap;
        }
    }

    // The cable goes under everything, in signal order.
    let jack_y = |r: Rect| r.top() + 62.0;
    let y1 = jack_y(slots[0]);
    let y2 = jack_y(slots[4]);
    let mut route = vec![Pos2::new(in_rect.right(), y1)];
    for (i, r) in slots.iter().enumerate() {
        if i == 4 {
            let turn_right = slots[3].right() + gap / 2.0;
            let turn_left = board.left() - gap / 2.0;
            let mid = slots[0].bottom() + row_gap / 2.0;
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

    for (slot, (&kind, &rect)) in order.iter().zip(&slots).enumerate() {
        draw_pedal(ui, setter, kind, rect, slot + 1, p, shared);
    }
    resize_borders(ui, p, &order, &slots, jack_y);
    reorder(ui, p, &order, &slots);
}

/// The slots in each row of the board.
const ROWS: [std::ops::Range<usize>; 2] = [0..4, 4..7];

/// The borders between neighbouring pedals: drag one to make the pedal on one side wider and
/// the other narrower, double-click it to make them the same width (ADR 0014).
fn resize_borders(ui: &mut egui::Ui, p: &BassPedalboardParams, order: &Order, slots: &[Rect; PEDALS], jack_y: impl Fn(Rect) -> f32) {
    let weights = p.widths.get();
    for range in ROWS {
        for slot in range.start..range.end - 1 {
            let (left, right) = (slots[slot], slots[slot + 1]);
            let (a, b) = (order[slot] as usize, order[slot + 1] as usize);
            let gap = Rect::from_min_max(Pos2::new(left.right() - 2.0, left.top()), Pos2::new(right.left() + 2.0, left.bottom()));
            let id = ui.scope_id().with(("border", slot));
            let response = ui
                .interact(gap, id, Sense::click_and_drag())
                .on_hover_text("Drag to make these pedals wider or narrower. Double-click to make them the same width")
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            if response.double_clicked() {
                let mut new = weights;
                let even = (weights[a] + weights[b]) / 2.0;
                new[a] = even;
                new[b] = even;
                p.widths.set(&new);
            } else if response.drag_started() {
                // Work from where the drag started, so rounding never makes the border creep.
                ui.data_mut(|d| d.insert_temp(id, (left.width(), right.width(), weights[a], weights[b], 0.0f32)));
            } else if response.dragged() {
                let start = ui.data(|d| d.get_temp::<(f32, f32, f32, f32, f32)>(id));
                if let Some((wa, wb, ka, kb, moved_by)) = start {
                    let moved_by = moved_by + response.drag_delta().x;
                    ui.data_mut(|d| d.insert_temp(id, (wa, wb, ka, kb, moved_by)));
                    let (na, nb) = resized((wa, wb), (ka, kb), moved_by, MIN_PEDAL_WIDTH);
                    let mut new = weights;
                    new[a] = na;
                    new[b] = nb;
                    p.widths.set(&new);
                }
            }

            // A grip in the gap, above and below the cable, that lights up under the pointer.
            let active = response.hovered() || response.dragged();
            let x = (left.right() + right.left()) / 2.0;
            let cable_y = jack_y(left);
            let color = if active { Color32::from_gray(200) } else { Color32::from_gray(58) };
            let painter = ui.painter();
            for (y0, y1) in [(left.top() + 20.0, cable_y - 14.0), (cable_y + 14.0, left.bottom() - 20.0)] {
                if y1 - y0 > 10.0 {
                    let mid = (y0 + y1) / 2.0;
                    let half = if active { (y1 - y0) / 2.0 } else { ((y1 - y0) / 2.0).min(18.0) };
                    painter.line_segment([Pos2::new(x, mid - half), Pos2::new(x, mid + half)], Stroke::new(if active { 3.0 } else { 2.0 }, color));
                }
            }
        }
    }
}

/// Dragging a pedal by its name strip moves it to the slot it's dropped on, and the pedals
/// between shift over by one (ADR 0013).
fn reorder(ui: &mut egui::Ui, p: &BassPedalboardParams, order: &Order, slots: &[Rect; PEDALS]) {
    let drag_id = ui.scope_id().with("reorder");
    let mut dragging: Option<usize> = ui.data(|d| d.get_temp(drag_id));
    let pointer = ui.input(|i| i.pointer.interact_pos());
    for (slot, rect) in slots.iter().enumerate() {
        // The name strip, short of the light.
        let strip = Rect::from_min_max(rect.min, Pos2::new(rect.right() - 30.0, rect.top() + 34.0));
        let response = ui
            .interact(strip, ui.scope_id().with(("strip", slot)), Sense::drag())
            .on_hover_text("Drag to move this pedal along the chain")
            .on_hover_cursor(egui::CursorIcon::Grab);
        if response.drag_started() {
            dragging = Some(slot);
        }
        if response.drag_stopped() && dragging == Some(slot) {
            if let Some(to) = pointer.and_then(|pos| slots.iter().position(|r| r.contains(pos))) {
                if to != slot {
                    p.order.set(&moved(order, slot, to));
                }
            }
            dragging = None;
        }
    }
    ui.data_mut(|d| match dragging {
        Some(slot) => {
            d.insert_temp(drag_id, slot);
        }
        None => d.remove::<usize>(drag_id),
    });

    // While dragging: the pedal being moved dims, the slot it would land in lights up, and its
    // name follows the pointer.
    let (Some(from), Some(pos)) = (dragging, pointer) else {
        return;
    };
    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, drag_id));
    let color = pedal_color(order[from]);
    painter.rect_filled(slots[from], 12.0, Color32::from_black_alpha(140));
    if let Some(to) = slots.iter().position(|r| r.contains(pos)) {
        if to != from {
            painter.rect_stroke(slots[to].expand(3.0), 14.0, Stroke::new(3.0, color), StrokeKind::Outside);
        }
    }
    let label = painter.layout_no_wrap(pedal_name(order[from]).to_owned(), FontId::proportional(13.0), Color32::BLACK);
    let chip = Rect::from_min_size(pos + Vec2::new(12.0, 8.0), label.size() + Vec2::new(16.0, 8.0));
    painter.rect_filled(chip, 6.0, color);
    painter.galley(chip.min + Vec2::new(8.0, 4.0), label, Color32::BLACK);
}

fn pedal_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Comp => "COMPRESSOR",
        Kind::Oct => "OCTAVER",
        Kind::Drive => "OVERDRIVE",
        Kind::Filter => "ENV FILTER",
        Kind::Chorus => "CHORUS",
        Kind::Delay => "DELAY",
        Kind::Eq => "GRAPHIC EQ",
    }
}

fn pedal_color(kind: Kind) -> Color32 {
    match kind {
        Kind::Comp => COMP,
        Kind::Oct => OCT,
        Kind::Drive => DRIVE,
        Kind::Filter => FILTER,
        Kind::Chorus => CHORUS,
        Kind::Delay => DELAY,
        Kind::Eq => EQ,
    }
}

/// One pedal, in the slot `r`, numbered by its place in the chain.
fn draw_pedal(ui: &mut egui::Ui, setter: &ParamSetter, kind: Kind, r: Rect, number: usize, p: &BassPedalboardParams, shared: &Shared) {
    match kind {
        Kind::Comp => {
        let display = pedal(ui, setter, r, &Pedal { number, name: "COMPRESSOR", color: COMP, on: &p.comp.on, hover: "Evens out loud and soft notes" });
        knobs(ui, setter, r, COMP, &[
            Knob::new(&p.comp.input, "INPUT", "Gain into the compressor. The threshold is fixed, so more input means more squeeze", p.comp.input.preview_normalized(0.0)),
            Knob::new(&p.comp.attack, "ATTACK", "How fast it clamps down. Slower lets the start of each note through for more punch", 0.0).short("ATK"),
            Knob::new(&p.comp.release, "RELEASE", "How fast it lets go after the note gets quieter", 0.0).short("REL"),
            Knob::new(&p.comp.output, "OUTPUT", "The level out of the compressor. Raise it to make up what the compression takes off", p.comp.output.preview_normalized(0.0)).short("OUT"),
        ]);
        comp_display(ui, display, p, shared);
        let ratio = p.comp.ratio.value();
        if footer_switch(ui, display, &p.comp.ratio.to_string(), p.comp.on.value(), "Ratio: 4:1 is gentle, 20:1 is close to a limiter. Click for the next one") {
            let next = RatioParam::from_index((ratio as usize + 1) % RatioParam::variants().len());
            set(setter, &p.comp.ratio, next);
        }
        }
        Kind::Oct => {
        let display = pedal(ui, setter, r, &Pedal { number, name: "OCTAVER", color: OCT, on: &p.oct.on, hover: "Adds notes one octave up and one or two octaves down. Best on one note at a time" });
        knobs(ui, setter, r, OCT, &[
            Knob::new(&p.oct.dry, "DIRECT", "The level of the original note", 0.0).short("DIR"),
            Knob::new(&p.oct.up, "+1 OCT", "The level of the note an octave above", 0.0).short("+1"),
            Knob::new(&p.oct.sub, "-1 OCT", "The level of the note an octave below", 0.0).short("-1"),
            Knob::new(&p.oct.sub2, "-2 OCT", "The level of the note two octaves below, for synth-like depth", 0.0).short("-2"),
        ]);
        octave_display(ui, display, p);
        }
        Kind::Drive => {
        let display = pedal(ui, setter, r, &Pedal { number, name: "AMP DRIVE", color: DRIVE, on: &p.drive.on, hover: "An amp-style drive and tone stack, from clean warmth to grit" });
        knobs(ui, setter, r, DRIVE, &[
            Knob::new(&p.drive.level, "LEVEL", "The level of the driven signal", p.drive.level.preview_normalized(0.0)),
            Knob::new(&p.drive.blend, "BLEND", "Clean bass mixed in beside the drive, so the low end stays solid", 0.0).short("BLND"),
            Knob::new(&p.drive.presence, "PRESENCE", "Upper-mid bite around 5 kHz, for growl and attack", p.drive.presence.preview_normalized(0.0)).short("PRES"),
            Knob::new(&p.drive.drive, "DRIVE", "How hard the amp is pushed, from warm to gritty", 0.0).short("DRV"),
        ]);
        drive_tone_panel(ui, setter, display, p);
        }
        Kind::Filter => {
        let display = pedal(ui, setter, r, &Pedal { number, name: "ENV FILTER", color: FILTER, on: &p.filter.on, hover: "A filter that opens and closes with how hard you play (auto-wah)" });
        knobs(ui, setter, r, FILTER, &[
            Knob::new(&p.filter.dry, "DRY", "The level of the unfiltered bass", 0.0),
            Knob::new(&p.filter.fx, "FX", "The level of the filtered bass", 0.0),
            Knob::new(&p.filter.decay, "DECAY", "How long the filter takes to close after each note", 0.0).short("DEC"),
            Knob::new(&p.filter.res, "Q", "The peak at the cutoff: from smooth to quacky and vocal", 0.0),
            Knob::new(&p.filter.sens, "SENS", "How much of your playing strength opens the filter", 0.0),
        ]);
        filter_display(ui, setter, display, p, shared);
        }
        Kind::Chorus => {
        let display = pedal(ui, setter, r, &Pedal { number, name: "CHORUS", color: CHORUS, on: &p.chorus.on, hover: "Thickens the note. The lows stay out of the chorus, so the bass stays solid" });
        knobs(ui, setter, r, CHORUS, &[
            Knob::new(&p.chorus.mix, "E.LEVEL", "The level of the chorus beside the dry bass", 0.0).short("LEVEL"),
            Knob::new(&p.chorus.low_filter, "LOW FILTER", "How much low end goes into the chorus. CUT keeps the lows dry and solid, FLAT chorus the whole note", 0.0).short("LOW"),
            Knob::new(&p.chorus.rate, "RATE", "The speed of the sweep", 0.0),
            Knob::new(&p.chorus.depth, "DEPTH", "How far the pitch wobbles", 0.0),
        ]);
        chorus_display(ui, display, p, shared);
        }
        Kind::Delay => {
        let display = pedal(ui, setter, r, &Pedal { number, name: "DELAY", color: DELAY, on: &p.delay.on, hover: "Echoes. Each repeat is a little darker" });
        knobs(ui, setter, r, DELAY, &[
            Knob::new(&p.delay.time, "TIME", "The time between echoes", 0.0),
            Knob::new(&p.delay.feedback, "REPEATS", "How many times the echo repeats", 0.0),
            Knob::new(&p.delay.mix, "MIX", "The level of the echoes", 0.0),
        ]);
        delay_display(ui, display, p);
        }
        Kind::Eq => {
        pedal(ui, setter, r, &Pedal { number, name: "GRAPHIC EQ", color: EQ, on: &p.eq.on, hover: "Seven bands for bass, 15 dB up or down each, and a level" });
        eq_panel(ui, setter, r, p);
        }
    }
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
    /// A shorter label for when four knobs share a narrow pedal.
    short: Option<&'a str>,
    hover: &'a str,
    origin: f32,
}

impl<'a> Knob<'a> {
    fn new(param: &'a FloatParam, label: &'a str, hover: &'a str, origin: f32) -> Self {
        Self { param, label, short: None, hover, origin }
    }

    fn short(mut self, short: &'a str) -> Self {
        self.short = Some(short);
        self
    }
}

/// A pedal's knobs, in one row under its name.
fn knobs(ui: &mut egui::Ui, setter: &ParamSetter, rect: Rect, color: Color32, row: &[Knob]) {
    let width = (rect.width() - 12.0) / row.len() as f32;
    let size = (width - 10.0).clamp(26.0, 40.0);
    for (i, k) in row.iter().enumerate() {
        let area = Rect::from_min_size(Pos2::new(rect.left() + 6.0 + i as f32 * width, rect.top() + 38.0), Vec2::new(width, 80.0));
        // The short label only when the full one wouldn't fit beside its neighbours.
        let label_size = if width < 46.0 { 9.5 } else { 11.0 };
        let full = ui.painter().layout_no_wrap(k.label.to_owned(), FontId::proportional(label_size), TEXT).size().x;
        let label = if full > width - 8.0 { k.short.unwrap_or(k.label) } else { k.label };
        knob(ui, setter, k.param, label, k.hover, color, k.origin, size, area);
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

/// The gain reduction on a ladder of lights, as on a hardware compressor, over the curve for
/// the Input and Ratio settings.
fn comp_display(ui: &egui::Ui, rect: Rect, p: &BassPedalboardParams, shared: &Shared) {
    let on = p.comp.on.value();
    let (painter, color) = screen(ui, rect, COMP, on);
    let reduction = if on { -shared.comp_reduction_db.load(Ordering::Relaxed) } else { 0.0 };
    caption(&painter, rect, "REDUCTION");
    value_text(&painter, rect, format!("{:.1} dB", -reduction), color);

    // Ten lights, lit from 1 dB up to 20 dB of reduction: green, then amber, then red.
    const STEPS: [f32; 10] = [1.0, 2.0, 3.0, 4.0, 5.0, 7.0, 10.0, 13.0, 16.0, 20.0];
    let ladder = Rect::from_min_max(Pos2::new(rect.left() + 8.0, rect.bottom() - 22.0), Pos2::new(rect.right() - 8.0, rect.bottom() - 6.0));
    let step_w = ladder.width() / STEPS.len() as f32;
    for (i, &db) in STEPS.iter().enumerate() {
        let centre = Pos2::new(ladder.left() + step_w * (i as f32 + 0.5), ladder.top() + 4.0);
        let lit_color = if db <= 5.0 { LEVEL } else if db <= 10.0 { WARM } else { HOT };
        let lit = on && reduction >= db;
        if lit {
            painter.circle_filled(centre, 5.5, lit_color.gamma_multiply(0.25));
        }
        painter.circle_filled(centre, 3.2, if lit { lit_color } else { mix(lit_color, SCREEN, 0.8) });
        if matches!(i, 0 | 2 | 4 | 6 | 9) {
            painter.text(Pos2::new(centre.x, ladder.bottom() + 1.0), Align2::CENTER_BOTTOM, format!("-{db:.0}"), FontId::proportional(8.0), DIM);
        }
    }

    // The static curve, input -48..0 dB across (before the Input gain), output the same up.
    let plot = Rect::from_min_max(Pos2::new(rect.left() + 8.0, rect.top() + 20.0), Pos2::new(rect.right() - 8.0, ladder.top() - 6.0));
    if plot.height() < 12.0 {
        return;
    }
    let (input, ratio) = (p.comp.input.value(), p.comp.ratio.value().ratio());
    let to_pos = |level: f32, out: f32| {
        Pos2::new(plot.left() + (level + 48.0) / 48.0 * plot.width(), plot.bottom() - ((out + 48.0) / 48.0).clamp(0.0, 1.0) * plot.height())
    };
    painter.line_segment([to_pos(-48.0, -48.0), to_pos(0.0, 0.0)], Stroke::new(1.0, GRID));
    // Output without the Output knob, so the curve shows the squeeze only.
    let curve: Vec<Pos2> = (0..=96)
        .map(|i| {
            let level = -48.0 + i as f32 * 0.5;
            to_pos(level, level + comp_gain_db(level + input, ratio))
        })
        .collect();
    painter.add(Path::line(curve, Stroke::new(2.0, color)));
    // Where the threshold falls for this Input setting.
    let knee = COMP_THRESHOLD_DB - input;
    if knee > -48.0 {
        painter.circle_filled(to_pos(knee, knee + comp_gain_db(COMP_THRESHOLD_DB, ratio)), 3.0, color);
    }
}

/// The original note and the octave below it, at the knobs' levels.
fn octave_display(ui: &egui::Ui, rect: Rect, p: &BassPedalboardParams) {
    let (painter, color) = screen(ui, rect, OCT, p.oct.on.value());
    caption(&painter, rect, "OUTPUT WAVE");
    let plot = Rect::from_min_max(rect.min + Vec2::new(8.0, 20.0), rect.max - Vec2::new(8.0, 8.0));
    let (dry, up, sub, sub2) = (p.oct.dry.value(), p.oct.up.value(), p.oct.sub.value(), p.oct.sub2.value());
    // One cycle of the two-octaves-down note across: the note goes round four times.
    let square = |cycles: f32, t: f32| (8.0 * (TAU * cycles * t).sin()).tanh();
    let mixed = |t: f32| {
        dry * (TAU * 4.0 * t).sin() + up * 2.0 * ((TAU * 4.0 * t).sin().abs() - 0.64) + sub * 0.9 * square(2.0, t) + sub2 * 0.9 * square(1.0, t)
    };
    let peak = (0..=160).map(|i| mixed(i as f32 / 160.0).abs()).fold(1.0f32, f32::max);
    let y_of = |v: f32| plot.center().y - (v / peak).clamp(-1.0, 1.0) * plot.height() * 0.45;
    painter.line_segment([Pos2::new(plot.left(), plot.center().y), Pos2::new(plot.right(), plot.center().y)], Stroke::new(1.0, GRID));
    let wave = |f: &dyn Fn(f32) -> f32| -> Vec<Pos2> {
        (0..=160).map(|i| {
            let t = i as f32 / 160.0;
            Pos2::new(plot.left() + t * plot.width(), y_of(f(t)))
        }).collect()
    };
    // The original note, faint, under what comes out.
    painter.add(Path::line(wave(&|t| (TAU * 4.0 * t).sin()), Stroke::new(1.0, LABEL.gamma_multiply(0.35))));
    painter.add(Path::line(wave(&mixed), Stroke::new(2.0, color)));
}

/// The amp drive's tone stack: Bass, Mid and Treble knobs over a screen showing the curve
/// they make, with switches that move the Bass and Mid bands (ADR 0016).
fn drive_tone_panel(ui: &mut egui::Ui, setter: &ParamSetter, rect: Rect, p: &BassPedalboardParams) {
    let on = p.drive.on.value();
    let (painter, color) = screen(ui, rect, DRIVE, on);
    // The tone curve, faint, behind the knobs.
    let s = p.settings().drive;
    let stack = drive_tone_stack(DISPLAY_RATE, &s);
    let (lo, hi) = (30f32.ln(), 12_000f32.ln());
    let plot = rect.shrink(4.0);
    let y_of = |db: f32| plot.center().y - (db / 15.0).clamp(-1.0, 1.0) * plot.height() * 0.45;
    let curve: Vec<Pos2> = (0..=100)
        .map(|i| {
            let f = (lo + (hi - lo) * i as f32 / 100.0).exp();
            let db: f32 = stack.iter().map(|c| c.magnitude_db(DISPLAY_RATE, f)).sum();
            Pos2::new(plot.left() + i as f32 / 100.0 * plot.width(), y_of(db))
        })
        .collect();
    painter.line_segment([Pos2::new(plot.left(), y_of(0.0)), Pos2::new(plot.right(), y_of(0.0))], Stroke::new(1.0, Color32::from_gray(26)));
    painter.add(Path::line(curve, Stroke::new(2.0, color.gamma_multiply(0.35))));

    // The band switches along the top.
    let half = (rect.width() - 12.0) / 2.0;
    let switches = [
        (&p.drive.bass_low, if s.bass_low { "BASS 40" } else { "BASS 80" }, "Moves the Bass knob between 80 Hz (punch) and 40 Hz (deep low end). Click to switch"),
        (&p.drive.mid_high, if s.mid_high { "MID 1K" } else { "MID 500" }, "Moves the Mid knob between 500 Hz (body, growl) and 1 kHz (honk, definition). Click to switch"),
    ];
    for (i, (param, text, hover)) in switches.into_iter().enumerate() {
        let button = Rect::from_min_size(Pos2::new(rect.left() + 4.0 + i as f32 * (half + 4.0), rect.top() + 4.0), Vec2::new(half, 16.0));
        let label = egui::RichText::new(text).size(9.0).color(if on { TEXT } else { LABEL });
        if ui.put(button, egui::Button::new(label).fill(Color32::from_gray(34))).on_hover_text(hover).clicked() {
            set(setter, param, !param.value());
        }
    }

    // Bass, Mid and Treble, as big as the room allows.
    let row = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + 24.0), rect.max);
    let width = row.width() / 3.0;
    let size = (row.height() - 34.0).clamp(20.0, 36.0);
    let knobs = [
        (&p.drive.bass, "BASS", "Low end, as a shelf at the Bass switch's frequency"),
        (&p.drive.mid, "MID", "The mids, at the Mid switch's frequency"),
        (&p.drive.treble, "TREBLE", "The highs, as a shelf from about 2.5 kHz"),
    ];
    for (i, (param, label, hover)) in knobs.into_iter().enumerate() {
        let area = Rect::from_min_size(Pos2::new(row.left() + i as f32 * width, row.top()), Vec2::new(width, row.height()));
        knob(ui, setter, param, label, hover, DRIVE, param.preview_normalized(0.0), size, area);
    }
}

/// The low-pass response at the live cutoff, over the range the filter sweeps.
fn filter_display(ui: &mut egui::Ui, setter: &ParamSetter, rect: Rect, p: &BassPedalboardParams, shared: &Shared) {
    let on = p.filter.on.value();
    let (painter, color) = screen(ui, rect, FILTER, on);
    let down = p.filter.down.value();
    let f_max = FILTER_MAX_HZ;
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
    let (dry, fx) = (p.filter.dry.value(), p.filter.fx.value());
    let curve: Vec<Pos2> = (0..=120)
        .map(|i| {
            let f = (lo + (hi - lo) * i as f32 / 120.0).exp();
            let r = f / cutoff;
            // The analog prototype of the engine's state-variable low-pass, with its level
            // compensation and the dry level beside it.
            let (re, im) = (1.0 - r * r, r / q);
            let den = re * re + im * im;
            let comp = 1.0 / q.sqrt().max(1.0);
            let (wet_re, wet_im) = (re / den * comp, -im / den * comp);
            let (out_re, out_im) = (dry + fx * wet_re, fx * wet_im);
            let db = 10.0 * (out_re * out_re + out_im * out_im).max(1e-9).log10();
            Pos2::new(plot.left() + i as f32 / 120.0 * plot.width(), y_of(db))
        })
        .collect();
    painter.add(Path::line(curve, Stroke::new(2.0, color)));
    painter.line_segment([Pos2::new(x_of(cutoff), plot.top()), Pos2::new(x_of(cutoff), plot.bottom())], Stroke::new(1.0, color.gamma_multiply(0.6)));
    value_text(&painter, rect, format!("{cutoff:.0} Hz"), color);

    if footer_switch(ui, rect, if down { "DOWN" } else { "UP" }, on, "UP: the filter opens as you play harder. DOWN: it closes. Click to switch") {
        set(setter, &p.filter.down, !down);
    }
}

/// A small two-way switch in a pedal's footer, opposite its ON/OFF label, under `display`.
/// Returns true when clicked.
fn footer_switch(ui: &mut egui::Ui, display: Rect, text: &str, on: bool, hover: &str) -> bool {
    let button = Rect::from_min_size(Pos2::new(display.right() - 42.0, display.bottom() + 21.0), Vec2::new(42.0, 18.0));
    let text = egui::RichText::new(text).size(10.0).color(if on { TEXT } else { LABEL });
    ui.put(button, egui::Button::new(text).fill(Color32::from_gray(40))).on_hover_text(hover).clicked()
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

/// The graphic EQ's face: a slider per band and one for the level, on a dark panel with the
/// combined response drawn behind the band sliders, each point of the curve over its slider.
fn eq_panel(ui: &mut egui::Ui, setter: &ParamSetter, pedal: Rect, p: &BassPedalboardParams) {
    let on = p.eq.on.value();
    let panel = Rect::from_min_max(Pos2::new(pedal.left() + 10.0, pedal.top() + 36.0), Pos2::new(pedal.right() - 10.0, pedal.bottom() - 60.0));
    let painter = ui.painter_at(panel);
    painter.rect_filled(panel, 6.0, SCREEN);
    let color = if on { EQ } else { mix(EQ, DIM, 0.75) };

    let scale_w = 20.0;
    let columns = EQ_BANDS + 1;
    // The level slider sits a little apart from the bands.
    let level_gap = 6.0;
    let column_w = (panel.width() - scale_w - level_gap - 4.0) / columns as f32;
    let column_x = |i: usize| panel.left() + scale_w + column_w * (i as f32 + 0.5) + if i == EQ_BANDS { level_gap } else { 0.0 };
    // In a narrow slot the band names go on two staggered lines, and each value only shows
    // while its slider is under the pointer.
    let narrow = column_w < 22.0;
    let track_top = panel.top() + if narrow { 36.0 } else { 26.0 };
    let track = Rect::from_min_max(Pos2::new(panel.left(), track_top), Pos2::new(panel.right(), panel.bottom() - 22.0));
    let y_of = |db: f32| track.center().y - (db / EQ_RANGE_DB).clamp(-1.0, 1.0) * track.height() * 0.5;

    // The dB scale and the lines across.
    for (db, text) in [(EQ_RANGE_DB, "+15"), (0.0, "0"), (-EQ_RANGE_DB, "-15")] {
        let y = y_of(db);
        painter.text(Pos2::new(panel.left() + scale_w - 3.0, y), Align2::RIGHT_CENTER, text, FontId::proportional(9.0), DIM);
        painter.line_segment([Pos2::new(panel.left() + scale_w, y), Pos2::new(column_x(EQ_BANDS - 1) + column_w * 0.5, y)], Stroke::new(1.0, if db == 0.0 { GRID } else { Color32::from_gray(30) }));
    }

    // The response, drawn so it passes over each band's slider at that band's frequency.
    let bands: [Coeffs; EQ_BANDS] = std::array::from_fn(|i| eq_band(DISPLAY_RATE, i, p.eq.bands()[i].value()));
    let level = p.eq.level.value();
    let logs: Vec<f32> = EQ_BANDS_HZ.iter().map(|f| f.ln()).collect();
    let x_of_freq = |f: f32| {
        let l = f.ln();
        let i = logs.iter().rposition(|&b| b <= l).unwrap_or(0).min(EQ_BANDS - 2);
        let t = (l - logs[i]) / (logs[i + 1] - logs[i]);
        column_x(i) + t * (column_x(i + 1) - column_x(i))
    };
    let (lo, hi) = (35f32, 14_000f32);
    let curve: Vec<Pos2> = (0..=160)
        .map(|k| {
            let f = lo * (hi / lo).powf(k as f32 / 160.0);
            let db: f32 = bands.iter().map(|b| b.magnitude_db(DISPLAY_RATE, f)).sum::<f32>() + level;
            Pos2::new(x_of_freq(f).clamp(panel.left() + scale_w, column_x(EQ_BANDS - 1) + column_w * 0.5), y_of(db))
        })
        .collect();
    painter.add(Path::line(curve, Stroke::new(2.0, color.gamma_multiply(0.75))));

    const NAMES: [&str; EQ_BANDS] = ["50", "120", "400", "500", "800", "4.5k", "10k"];
    let mut sliders: Vec<(&FloatParam, &str, String)> =
        p.eq.bands().into_iter().zip(NAMES).map(|(b, n)| (b, n, format!("{n} Hz"))).collect();
    sliders.push((&p.eq.level, if narrow { "LVL" } else { "LEVEL" }, "The level after the EQ".to_owned()));
    for (i, (param, name, hover)) in sliders.into_iter().enumerate() {
        let x = column_x(i);
        let label_size = if narrow { 9.0 } else if column_w < 26.0 { 9.0 } else { 10.0 };
        let label_y = panel.top() + 6.0 + if narrow && i % 2 == 1 && i < EQ_BANDS { 12.0 } else { 0.0 };
        ui.painter().text(Pos2::new(x, label_y), Align2::CENTER_TOP, name, FontId::proportional(label_size), if i == EQ_BANDS { TEXT } else { LABEL });
        let column = Rect::from_min_max(Pos2::new(x - column_w * 0.5, track.top()), Pos2::new(x + column_w * 0.5, track.bottom()));
        slider(ui, setter, param, &hover, column, y_of, color, !narrow);
    }
}

/// A vertical fader with a cream cap. Drag it up or down (Shift for fine steps), double-click
/// to reset it.
#[allow(clippy::too_many_arguments)]
fn slider(ui: &mut egui::Ui, setter: &ParamSetter, param: &FloatParam, hover: &str, column: Rect, y_of: impl Fn(f32) -> f32, color: Color32, always_show_value: bool) {
    let id = ui.scope_id().with(param.name());
    let response = ui.interact(column, id, Sense::click_and_drag()).on_hover_text(format!("{hover}: {param}"));
    if response.double_clicked() {
        set(setter, param, param.default_plain_value());
    } else if response.drag_started() {
        setter.begin_set_parameter(param);
        ui.data_mut(|d| d.insert_temp(id, param.unmodulated_normalized_value()));
    } else if response.dragged() {
        let fine = ui.input(|i| i.modifiers.shift);
        let delta = -response.drag_delta().y / column.height() / if fine { 5.0 } else { 1.0 };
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
    let x = column.center().x;
    // The slot.
    painter.rect_filled(Rect::from_center_size(Pos2::new(x, column.center().y), Vec2::new(4.0, column.height() + 8.0)), 2.0, Color32::from_gray(4));
    // The fill from 0 dB to the value, in the pedal's colour.
    let value = param.value();
    let (y0, y) = (y_of(0.0), y_of(value));
    if (y - y0).abs() > 0.5 {
        painter.rect_filled(Rect::from_x_y_ranges(x - 1.5..=x + 1.5, y.min(y0)..=y.max(y0)), 1.0, color);
    }
    // The cap.
    let cap_w = (column.width() - 8.0).clamp(10.0, 16.0);
    let cap = Rect::from_center_size(Pos2::new(x, y), Vec2::new(cap_w, 20.0));
    let active = response.hovered() || response.dragged();
    painter.rect_filled(cap.translate(Vec2::new(0.0, 2.0)), 4.0, Color32::from_black_alpha(140));
    painter.rect_filled(cap, 4.0, if active { Color32::from_rgb(252, 248, 232) } else { Color32::from_rgb(228, 222, 200) });
    painter.line_segment([Pos2::new(cap.left() + 2.0, y), Pos2::new(cap.right() - 2.0, y)], Stroke::new(1.5, Color32::from_gray(70)));
    if !always_show_value && !active {
        return;
    }
    let text = if value.abs() >= 10.0 { format!("{value:+.0}") } else if value == 0.0 { "0".to_owned() } else { format!("{value:+.1}") };
    painter.text(Pos2::new(x, column.bottom() + 6.0), Align2::CENTER_TOP, text, FontId::proportional(9.0), if value == 0.0 { DIM } else { LABEL });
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
