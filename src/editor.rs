//! The window: the seven pedals as stompboxes on a board, wired by a cable from the input
//! jack to the output jack in signal order, each with a live display of what it does.

use crate::chain::{category_of, moved, paths_of, toggled, with, Layout, Order, Pedal as Kind, CATEGORIES, SLOTS};
use crate::dsp::Coeffs;
use crate::layout::{resized, row_widths, MIN_PEDAL_WIDTH};
use crate::pages;
use crate::expression;
use crate::midi::{self, Target};
use crate::preset_menu::BoardPresets;
use crate::ab::Slot;
use crate::scenes::{Bank, Snapshot, SCENES};
use crate::update_check::{self, Notice, Updates};
use crate::pedals::{
    comp_gain_db, eq_band, eq_prewarp, filter_q, drive_tone_stack, FILTER_MAX_HZ, COMP_RMS_CAL_DB, COMP_THRESHOLD_DB, EQ_BANDS, EQ_BANDS_HZ, EQ_RANGE_DB,
    FILTER_MIN_HZ, FILTER_CLEAN_LOW_HZ, FILTER_CLEAN_LOW_LEVEL,
};
use crate::{BassPedalboardParams, CabEnclosureParam, DiLowCutParam, CabMicParam, CabTypeParam, DelayDivisionParam, DelayModeParam, MainsParam, OpenBassPedalboard, RatioParam, Shared, SynthVoice, Task, WahRange, FLOOR_DB};
use crate::amp::{cab_high_cut_hz, cab_low_cut_hz};
use crate::cabinet;
use crate::accessibility::key_step;
use crate::ir::response_frequency;
use crate::loading::{Loader, RESPONSE_POINTS};
use crate::quantize::{quantize, QuantizeMode};
use crate::effects::{fuzz_curve, fuzz_gain, tremolo_gain, wah_hz, wah_q_at, FREEZE_SECONDS, WAH_RANGES};
use egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Shape as Path, Stroke, StrokeKind, Vec2};
use nice_plug::{context::gui::GuiContext, editor::dpi::LogicalSize, prelude::*};
use nice_plug_egui::{
    create_egui_editor, resizable_window::ResizableWindow, EguiEditor, EguiEditorState, EguiNiceSettings, NiceEguiApp,
    RepaintNotifier,
};
use std::f32::consts::{PI, TAU};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

const BACKGROUND: Color32 = Color32::from_rgb(16, 17, 20);
/// The board the pedals sit on.
const BOARD: Color32 = Color32::from_rgb(24, 25, 29);
const BODY: Color32 = Color32::from_rgb(36, 38, 44);
const SCREEN: Color32 = Color32::from_rgb(11, 12, 15);
const GRID: Color32 = Color32::from_rgb(46, 50, 58);
const LABEL: Color32 = Color32::from_rgb(150, 156, 168);
const TEXT: Color32 = Color32::from_gray(232);
/// The dimmest text (ADR 0068): 4.5:1 or better on every panel. It was grey 90, which failed.
const DIM: Color32 = Color32::from_gray(141);
/// The off status light and badge: 3:1 or better against the body (WCAG 1.4.11).
const OFF_LIGHT: Color32 = Color32::from_gray(116);
const OFF_BADGE: Color32 = Color32::from_gray(116);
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
const TUNER: Color32 = Color32::from_rgb(205, 210, 220);
const SYNTH: Color32 = Color32::from_rgb(205, 225, 70);
const FUZZ: Color32 = Color32::from_rgb(230, 70, 60);
const GATE: Color32 = Color32::from_rgb(135, 155, 180);
const PHASER: Color32 = Color32::from_rgb(245, 115, 175);
const FLANGER: Color32 = Color32::from_rgb(120, 140, 245);
const TREMOLO: Color32 = Color32::from_rgb(95, 215, 165);
const REVERB: Color32 = Color32::from_rgb(160, 130, 215);
const WAH: Color32 = Color32::from_rgb(210, 160, 95);
const FREEZE: Color32 = Color32::from_rgb(140, 215, 245);
const SPLIT: Color32 = Color32::from_rgb(120, 225, 200);
const MERGE: Color32 = Color32::from_rgb(200, 165, 240);
const NAM: Color32 = Color32::from_rgb(225, 85, 60);
const CAB: Color32 = Color32::from_rgb(175, 145, 115);
const CRUSH: Color32 = Color32::from_rgb(255, 235, 140);
const PITCH: Color32 = Color32::from_rgb(130, 200, 255);
const BASS_OD: Color32 = Color32::from_rgb(255, 190, 170);
const MULTIBAND: Color32 = Color32::from_rgb(225, 90, 205);
const DI: Color32 = Color32::from_rgb(150, 165, 70);

/// Where the preset menu starts in the header, from its left edge, and how much room it gets.
const PRESET_MENU_X: f32 = 290.0;
const PRESET_MENU_WIDTH: f32 = 300.0;
/// The update menu (ADR 0051) sits just after the preset menu, before the pedal lights.
const UPDATE_MENU_X: f32 = PRESET_MENU_X + PRESET_MENU_WIDTH + 8.0 + 64.0 + 8.0;
const UPDATE_MENU_WIDTH: f32 = 110.0;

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

pub fn create(
    editor_state: Arc<EguiEditorState>,
    params: Arc<BassPedalboardParams>,
    shared: Arc<Shared>,
    loader: Arc<Loader>,
    executor: AsyncExecutor<OpenBassPedalboard>,
) -> Option<Editor> {
    let files = Files { loader, executor, dialog_open: Arc::new(AtomicBool::new(false)), picked: Arc::new(Mutex::new(None)) };
    create_egui_editor(
        editor_state,
        RepaintNotifier::new(),
        EguiNiceSettings::new().with_resize_hint(ResizeHint::resizable().with_min_logical_size(MIN_SIZE)),
        PedalboardEditor {
            presets: BoardPresets::new(params.user_preset.clone()),
            updates: Updates::new(),
            params,
            shared,
            gui: None,
            meters: Meters::default(),
            files,
            scenes: SceneBar::default(),
            midi: MidiPanel::default(),
        },
    )
}

/// Which file a dialog or a load is for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum FileKind {
    Model,
    Ir,
}

impl FileKind {
    fn extensions(self) -> &'static [&'static str] {
        match self {
            FileKind::Model => &["nam"],
            FileKind::Ir => &["wav"],
        }
    }
}

/// The NAM and Cab pedals' files: choosing them, and loading them on the background thread
/// (ADR 0021). Adapted from Open NAM Player's editor.
struct Files {
    loader: Arc<Loader>,
    executor: AsyncExecutor<OpenBassPedalboard>,
    dialog_open: Arc<AtomicBool>,
    /// A file the dialog picked, for the next frame to load.
    picked: Arc<Mutex<Option<(FileKind, PathBuf)>>>,
}

impl Files {
    fn path(&self, kind: FileKind) -> String {
        match kind {
            FileKind::Model => self.loader.model_path(),
            FileKind::Ir => self.loader.ir_path(),
        }
    }

    /// Saves the path in the session and loads it on the background thread. An empty path
    /// unloads.
    fn load(&self, kind: FileKind, path: String) {
        let executor = &self.executor;
        match kind {
            FileKind::Model => {
                self.loader.set_model_path(path);
                self.loader.request_model(|| executor.execute_background(Task::LoadModel));
            }
            FileKind::Ir => {
                self.loader.set_ir_path(path);
                self.loader.request_cab(|| executor.execute_background(Task::LoadCab));
            }
        }
    }

    /// Loads what the dialog picked, if anything. Once a frame.
    fn poll(&self) {
        let picked = self.picked.lock().ok().and_then(|mut p| p.take());
        if let Some((kind, path)) = picked {
            self.load(kind, path.to_string_lossy().into_owned());
        }
    }

    /// Opens the file dialog. It blocks, so on Windows and Linux it runs on its own thread and
    /// the host stays responsive; macOS only allows dialogs on the main thread.
    fn open_dialog(&self, kind: FileKind) {
        if self.dialog_open.swap(true, Ordering::AcqRel) {
            return;
        }
        let current = self.path(kind);
        let folder = std::path::Path::new(&current).parent().filter(|p| p.is_dir()).map(std::path::Path::to_owned);
        let picked = self.picked.clone();
        let open = self.dialog_open.clone();
        let pick = move || {
            let (title, filter) = match kind {
                FileKind::Model => ("Load a NAM model", "NAM models"),
                FileKind::Ir => ("Load a cabinet IR", "WAV impulse responses"),
            };
            let mut dialog = rfd::FileDialog::new().set_title(title).add_filter(filter, kind.extensions());
            if let Some(folder) = folder {
                dialog = dialog.set_directory(folder);
            }
            if let Some(path) = dialog.pick_file() {
                if let Ok(mut p) = picked.lock() {
                    *p = Some((kind, path));
                }
            }
            open.store(false, Ordering::Release);
        };
        if cfg!(target_os = "macos") {
            pick();
        } else {
            std::thread::spawn(pick);
        }
    }

    /// Loads the previous or next file of the same kind in the same folder, wrapping around, so
    /// a folder of captures can be tried one after another.
    fn step(&self, kind: FileKind, direction: isize) {
        let current = PathBuf::from(self.path(kind));
        let Some(folder) = current.parent() else { return };
        let Ok(entries) = std::fs::read_dir(folder) else { return };
        let mut files: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().and_then(|e| e.to_str()).is_some_and(|e| kind.extensions().iter().any(|x| x.eq_ignore_ascii_case(e))))
            .collect();
        files.sort();
        if files.is_empty() {
            return;
        }
        let at = files.iter().position(|p| *p == current).map_or(0, |i| (i as isize + direction).rem_euclid(files.len() as isize) as usize);
        self.load(kind, files[at].to_string_lossy().into_owned());
    }
}

/// The meters as drawn: they jump up to a new peak and fall back slowly.
struct Meters {
    input: [f32; 2],
    output: [f32; 2],
    /// The input's peak hold, per channel: it holds for `HOLD_SECONDS`, then falls like the bar.
    input_hold: [f32; 2],
    hold_for: [f32; 2],
    /// Seconds left on the input's clip light (ADR 0068: lit as well as red).
    clip_for: f32,
    last: Option<Instant>,
}

/// The input peak above which the clip light lights, in dBFS.
const CLIP_DB: f32 = -1.0;
const HOLD_SECONDS: f32 = 1.5;
const CLIP_SECONDS: f32 = 1.5;

impl Default for Meters {
    fn default() -> Self {
        Self { input: [FLOOR_DB; 2], output: [FLOOR_DB; 2], input_hold: [FLOOR_DB; 2], hold_for: [0.0; 2], clip_for: 0.0, last: None }
    }
}

impl Meters {
    fn update(&mut self, shared: &Shared) {
        let now = Instant::now();
        let secs = self.last.map_or(0.0, |t| (now - t).as_secs_f32());
        let fall = secs * FALL_DB_PER_SECOND;
        self.last = Some(now);
        for c in 0..2 {
            let peak = shared.input_peak[c].swap(FLOOR_DB, Ordering::Relaxed);
            self.input[c] = (self.input[c] - fall).max(peak);
            if self.input[c] >= self.input_hold[c] {
                self.input_hold[c] = self.input[c];
                self.hold_for[c] = HOLD_SECONDS;
            } else {
                self.hold_for[c] = (self.hold_for[c] - secs).max(0.0);
                if self.hold_for[c] == 0.0 {
                    self.input_hold[c] = (self.input_hold[c] - fall).max(self.input[c]);
                }
            }
            if peak >= CLIP_DB {
                self.clip_for = CLIP_SECONDS;
            }
            self.output[c] = (self.output[c] - fall).max(shared.output_peak[c].swap(FLOOR_DB, Ordering::Relaxed));
        }
        self.clip_for = (self.clip_for - secs).max(0.0);
    }
}

/// The MIDI and expression window's state (ADR 0059, ADR 0060). Only the editor holds it.
#[derive(Default)]
struct MidiPanel {
    open: bool,
    /// The target waiting for a CC to learn, if Learn was pressed.
    learning: Option<Target>,
    /// The CC count when Learn was pressed: a new count means a CC has arrived.
    learn_count: u32,
}

/// A slider for a float parameter, with the host's gesture around each drag.
fn float_control(ui: &mut egui::Ui, setter: &ParamSetter, param: &FloatParam, label: &str, range: std::ops::RangeInclusive<f32>) {
    let mut value = param.value();
    let response = ui.add(egui::Slider::new(&mut value, range).text(label));
    if response.drag_started() {
        setter.begin_set_parameter(param);
    }
    if response.changed() {
        setter.set_parameter(param, value);
    }
    if response.drag_stopped() {
        setter.end_set_parameter(param);
    }
}

/// The MIDI and expression window: Learn for each footswitch and the expression, and the
/// expression pedal's target and calibration (ADR 0059, ADR 0060).
fn midi_window(ctx: &egui::Context, panel: &mut MidiPanel, params: &BassPedalboardParams, shared: &Shared, setter: &ParamSetter) {
    let mut open = panel.open;
    egui::Window::new("MIDI and expression").open(&mut open).resizable(false).show(ctx, |ui| {
        // A learn finishes when a CC arrives after Learn was pressed.
        if let Some(target) = panel.learning {
            let count = shared.midi_cc_count.load(Ordering::Relaxed);
            if count != panel.learn_count {
                params.midi.learn(shared.midi_last_cc.load(Ordering::Relaxed) as u8, target);
                panel.learning = None;
            }
        }
        ui.label("Press Learn, then move the controller. Each target has one CC.");
        ui.separator();
        let learned = |target: Target| (0..midi::CCS as u8).find(|&cc| params.midi.lookup(cc) == Some(target));
        let mut targets: Vec<Target> = midi::footswitch_pedals().map(Target::Footswitch).collect();
        targets.push(Target::Expression);
        // Twenty-four targets don't fit the window's height: they scroll, so the program change
        // note and the expression pedal below stay on screen.
        egui::ScrollArea::vertical().max_height(220.0).auto_shrink([false, true]).show(ui, |ui| {
            egui::Grid::new("midi-targets").num_columns(3).spacing([12.0, 4.0]).show(ui, |ui| {
                for target in targets {
                    let name = match target {
                        Target::Footswitch(pedal) => format!("{} footswitch", pedal_name(pedal)),
                        Target::Expression => "Expression".to_owned(),
                    };
                    ui.label(name);
                    let cc = match learned(target) {
                        Some(cc) => format!("CC {cc}"),
                        None => "not learned".to_owned(),
                    };
                    ui.label(cc);
                    ui.horizontal(|ui| {
                        if ui.button("Learn").clicked() {
                            panel.learning = Some(target);
                            panel.learn_count = shared.midi_cc_count.load(Ordering::Relaxed);
                        }
                        if let Some(cc) = learned(target) {
                            if ui.button("Clear").clicked() {
                                params.midi.clear(cc);
                            }
                        }
                    });
                    ui.end_row();
                }
            });
        });
        if panel.learning.is_some() {
            ui.label("Waiting for a CC...");
        }
        ui.separator();
        ui.label("Program change loads user preset N (1 is the first in the preset menu). Needs this window or the editor open.");
        ui.separator();
        ui.heading("Expression pedal");
        let choice = params.expr.target.value();
        let current = expression::target_name(choice);
        egui::ComboBox::from_id_salt("expr-target").selected_text(current).show_ui(ui, |ui| {
            for index in 0..=expression::TARGETS.len() as i32 {
                if ui.selectable_label(index == choice, expression::target_name(index)).clicked() && index != choice {
                    setter.begin_set_parameter(&params.expr.target);
                    setter.set_parameter(&params.expr.target, index);
                    setter.end_set_parameter(&params.expr.target);
                }
            }
        });
        float_control(ui, setter, &params.expr.heel, "Heel", 0.0..=1.0);
        float_control(ui, setter, &params.expr.toe, "Toe", 0.0..=1.0);
        float_control(ui, setter, &params.expr.curve, "Curve", 0.25..=4.0);
        let mut invert = params.expr.invert.value();
        if ui.checkbox(&mut invert, "Invert").changed() {
            setter.begin_set_parameter(&params.expr.invert);
            setter.set_parameter(&params.expr.invert, invert);
            setter.end_set_parameter(&params.expr.invert);
        }
    });
    panel.open = open;
}

pub struct PedalboardEditor {
    params: Arc<BassPedalboardParams>,
    shared: Arc<Shared>,
    /// The MIDI and expression window (ADR 0059, ADR 0060).
    midi: MidiPanel,
    /// Only set while the window is open.
    gui: Option<GuiContext>,
    meters: Meters,
    /// The header's preset menu (ADR 0020).
    presets: BoardPresets,
    /// The header's update menu and the opt-in check (ADR 0051).
    updates: Updates,
    files: Files,
    /// The scene bar under the header (ADR 0061).
    scenes: SceneBar,
}

/// The scene bar's state: the bank as the session holds it, the scene the player last chose,
/// and the scene number the host last had, so a host change is recalled once.
#[derive(Default)]
struct SceneBar {
    bank: Bank,
    selected: Option<usize>,
    seen: i32,
}

impl SceneBar {
    /// Saves the bank into the session's text, so it's saved with the session.
    fn persist(&self, params: &BassPedalboardParams) {
        if let Ok(mut text) = params.scenes.write() {
            *text = self.bank.to_json();
        }
    }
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
        self.presets.refresh();
        let text = self.params.scenes.read().map(|t| t.clone()).unwrap_or_default();
        self.scenes = SceneBar { bank: Bank::from_json(&text), selected: None, seen: self.params.scene.value() };
        // Only does anything if the player has turned the update check on (ADR 0051).
        self.updates.start();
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
        let presets = &mut self.presets;
        let scenes = &mut self.scenes;
        let updates = &mut self.updates;
        let files = &self.files;
        files.poll();
        self.meters.update(shared);
        let meters = &self.meters;
        let midi = &mut self.midi;
        ui.ctx().request_repaint();

        // A scene the host set (automation, or a recorded scene number) is recalled once.
        let wanted = params.scene.value();
        if wanted != scenes.seen {
            scenes.seen = wanted;
            if wanted > 0 {
                recall_scene(scenes, setter, params, wanted as usize - 1);
            }
        }
        // A program change from MIDI loads that user preset here, where the GUI context is (ADR 0059).
        let program = shared.program_request.swap(0, Ordering::Relaxed);
        if program > 0 {
            presets.load_index(program as usize - 1, gui, params);
        }

        ResizableWindow::new("resize").min_size(Vec2::new(MIN_SIZE.width, MIN_SIZE.height)).show(ui, |ui| {
            let full = ui.available_rect_before_wrap().shrink(10.0);
            ui.allocate_rect(full, Sense::hover());
            let header = Rect::from_min_size(full.min, Vec2::new(full.width(), 30.0));
            // The lights start after the update menu, so they never run under it at 900 pixels.
            header_bar(ui, header, header.left() + UPDATE_MENU_X + UPDATE_MENU_WIDTH + 12.0, params);
            // The preset menu sits after the title, in the room the title leaves.
            let menu = Rect::from_min_size(header.min + Vec2::new(PRESET_MENU_X, 0.0), Vec2::new(PRESET_MENU_WIDTH, header.height()));
            let mut menu_ui = ui.new_child(egui::UiBuilder::new().max_rect(menu).layout(egui::Layout::left_to_right(egui::Align::Center)));
            presets.ui(&mut menu_ui, gui, params);
            // The scene bar sits under the header, and the board under it.
            let bar = Rect::from_min_size(Pos2::new(full.left(), header.bottom() + 2.0), Vec2::new(full.width(), SCENE_BAR_H));
            scene_bar(ui, setter, bar, params, shared, scenes);
            reset_button(ui, bar, params);
            // The MIDI window's button sits after the preset menu (ADR 0059).
            let midi_button = Rect::from_min_size(menu.right_top() + Vec2::new(8.0, 0.0), Vec2::new(64.0, header.height()));
            if ui.put(midi_button, egui::Button::new("MIDI")).clicked() {
                midi.open = !midi.open;
            }
            // The update menu (ADR 0051) comes after the MIDI button.
            let update_rect = Rect::from_min_size(header.min + Vec2::new(UPDATE_MENU_X, 0.0), Vec2::new(UPDATE_MENU_WIDTH, header.height()));
            let mut update_ui = ui.new_child(egui::UiBuilder::new().max_rect(update_rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
            update_menu(&mut update_ui, updates);
            let board = Rect::from_min_max(Pos2::new(full.left(), bar.bottom() + 4.0), full.max);
            pedalboard(ui, setter, board, params, shared, meters, files);
        });
        if midi.open {
            midi_window(ui.ctx(), midi, params, shared, setter);
        }
    }
}

/// The header's update menu (ADR 0051): the notice when a newer release is out, and the opt-in
/// setting. The text says exactly what is sent. Nothing is downloaded or installed.
fn update_menu(ui: &mut egui::Ui, updates: &mut Updates) {
    let notice: Option<Notice> = updates.visible();
    // A new release lights the menu's text, so the notice doesn't look like the idle menu.
    let label = match &notice {
        Some(_) => egui::RichText::new("New version").color(WARM).strong(),
        None => egui::RichText::new("Updates"),
    };
    egui::ComboBox::from_id_salt("update-menu").width(UPDATE_MENU_WIDTH).selected_text(label).show_ui(ui, |ui| {
        if let Some(n) = &notice {
            ui.label(format!("{} is out.", n.tag));
            if ui.button("Open release page").clicked() {
                update_check::open_release_page(&n.url);
            }
            if ui.button("Skip this version").clicked() {
                updates.skip(&n.tag);
            }
            if ui.button("Dismiss").clicked() {
                updates.dismiss();
            }
            ui.separator();
        }
        let mut on = updates.state.enabled;
        if ui.checkbox(&mut on, "Check for updates").changed() {
            updates.set_enabled(on);
        }
        ui.label(egui::RichText::new("Off by default. When on, at most once a day, it asks GitHub for the latest release. Sent: your IP address and this plugin's version. Nothing is downloaded or installed.").small());
    });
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

/// The title and version, then, at the right, a light per pedal and how many are on. The lights
/// are left out when they would reach `free_from`, where the header's menus end.
fn header_bar(ui: &mut egui::Ui, rect: Rect, free_from: f32, p: &BassPedalboardParams) {
    let painter = ui.painter();
    painter.text(rect.left_center(), Align2::LEFT_CENTER, "OPEN BASS PEDALBOARD", FontId::proportional(19.0), TEXT);
    painter.text(
        rect.left_center() + Vec2::new(246.0, 1.0),
        Align2::LEFT_CENTER,
        format!("v{}", OpenBassPedalboard::VERSION),
        FontId::proportional(11.0),
        DIM,
    );
    let layout = p.order.layout();
    let order = layout.order;
    let on_of = |kind: Kind| p.on(kind);
    // An empty slot (the old Tuner kind, ADR 0026) is never on.
    let lit = |kind: Kind| kind != Kind::Tuner && on_of(kind).value();
    let count = order.iter().filter(|&&k| lit(k)).count();
    // A row of lights, one per pedal in chain order, and how many are on.
    let mut x = rect.right();
    let text = if count == 0 { "all pedals off".to_owned() } else { format!("{count} of 7 on") };
    let galley = painter.layout_no_wrap(text, FontId::proportional(12.0), LABEL);
    x -= galley.size().x;
    painter.galley(Pos2::new(x, rect.center().y - galley.size().y / 2.0), galley, LABEL);
    // Seven lights need 7 x 14 pixels beside the count.
    if x - 14.0 - 14.0 * SLOTS as f32 >= free_from {
        x -= 14.0;
        for &kind in order.iter().rev() {
            let centre = Pos2::new(x - 5.0, rect.center().y);
            painter.circle_filled(centre, 4.5, if lit(kind) { pedal_color(kind) } else { OFF_LIGHT });
            x -= 14.0;
        }
    }
}

/// RESET, at the right end of the scene bar: shown when the order or the widths aren't the usual
/// ones (ADR 0014). It used to sit in the header, where the update menu covered it at 900 pixels.
fn reset_button(ui: &mut egui::Ui, rect: Rect, p: &BassPedalboardParams) {
    if p.order.layout() == Layout::default() && p.widths.is_default() {
        return;
    }
    let button = Rect::from_min_max(Pos2::new(rect.right() - 64.0, rect.center().y - 10.0), Pos2::new(rect.right(), rect.center().y + 10.0));
    let text = egui::RichText::new("RESET").size(10.0).color(TEXT);
    if ui
        .put(button, egui::Button::new(text).fill(Color32::from_gray(40)).stroke(Stroke::new(1.0, GRID)))
        .on_hover_text("Put the pedals back in their usual order (compressor, octaver, overdrive, envelope filter, chorus, delay, EQ) and make them all the same width")
        .clicked()
    {
        p.order.set_layout(&Layout::default());
        p.widths.reset();
    }
}

/// The scene bar's height under the header (ADR 0061, ADR 0066).
const SCENE_BAR_H: f32 = 24.0;

/// Recalls scene `n` (0 to 7) if it's filled, and selects it. An empty scene is only selected,
/// so Save can store the board into it.
fn recall_scene(bar: &mut SceneBar, setter: &ParamSetter, params: &BassPedalboardParams, n: usize) {
    bar.selected = Some(n);
    if let Some(state) = bar.bank.scenes[n].clone() {
        state.recall(params, setter);
    }
}

/// The scene bar: eight scene buttons and Save (ADR 0061), then the A/B switch and the copy
/// and the loudness match (ADR 0066). Switching uses the board's own fades (`scenes.rs`, `ab.rs`).
fn scene_bar(ui: &mut egui::Ui, setter: &ParamSetter, rect: Rect, params: &BassPedalboardParams, shared: &Shared, bar: &mut SceneBar) {
    let mut row = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
    let weak = row.visuals().weak_text_color();
    row.label(egui::RichText::new("SCENES").size(10.0).color(LABEL));
    let current = Snapshot::capture(params);
    for n in 0..SCENES {
        let stored = bar.bank.scenes[n].as_ref();
        let edited = bar.selected == Some(n) && stored.is_some_and(|s| *s != current);
        let label = format!("{}{}", n + 1, if edited { " •" } else { "" });
        let hover = match stored {
            Some(_) => format!("Recall scene {}. A dot means the board has changed since it was saved", n + 1),
            None => format!("Scene {} is empty: select it, then Save to store the board here", n + 1),
        };
        let button = egui::Button::new(egui::RichText::new(label).size(11.0)).selected(bar.selected == Some(n)).min_size(Vec2::new(30.0, 20.0));
        if row.add(button).on_hover_text(hover).clicked() {
            // The host's scene number follows the button, and isn't recalled a second time.
            bar.seen = (n + 1) as i32;
            set(setter, &params.scene, (n + 1) as i32);
            recall_scene(bar, setter, params, n);
        }
    }
    let save = bar.selected.map_or("Select a scene first".to_owned(), |n| format!("Save the board into scene {}, replacing it", n + 1));
    if row.add_enabled(bar.selected.is_some(), egui::Button::new("Save").min_size(Vec2::new(0.0, 20.0))).on_hover_text(save).clicked() {
        if let Some(n) = bar.selected {
            bar.bank.scenes[n] = Some(current.clone());
            bar.persist(params);
        }
    }

    row.add_space(10.0);
    // Named, so the two states aren't taken for the split board's paths A and B.
    row.label(egui::RichText::new("COMPARE").size(10.0).color(LABEL))
        .on_hover_text("A/B: two board states at matched loudness, to hear a change in tone and not in level");
    let mut compare = shared.compare.lock().unwrap_or_else(|e| e.into_inner());
    let level = shared.level_db.load(Ordering::Relaxed);
    compare.note_level(level);
    for slot in [Slot::A, Slot::B] {
        let name = if slot == Slot::A { "A" } else { "B" };
        let hover = if compare.is_filled(slot) {
            format!("Switch to state {name}, matched to the level of the state you leave")
        } else {
            format!("State {name} is empty: pressing it copies the board into it and keeps playing")
        };
        let button = egui::Button::new(egui::RichText::new(name).size(11.0)).selected(compare.active() == slot).min_size(Vec2::new(26.0, 20.0));
        if row.add(button).on_hover_text(hover).clicked() {
            if let Some(state) = compare.switch(slot, current.clone(), level) {
                state.recall(params, setter);
            }
        }
    }
    let other = compare.active().other();
    let other_name = if other == Slot::A { "A" } else { "B" };
    if row.add(egui::Button::new(format!("Copy to {other_name}")).min_size(Vec2::new(0.0, 20.0)))
        .on_hover_text(format!("Copy the board into state {other_name}, replacing it"))
        .clicked()
    {
        compare.copy_to_other(current.clone(), level);
    }
    let readout = if !compare.is_filled(other) {
        String::new()
    } else if !compare.matched() {
        "level not matched yet".to_owned()
    } else if compare.trim_db().abs() < 0.5 {
        "matched".to_owned()
    } else {
        format!("{:+.1} dB", compare.trim_db())
    };
    row.label(egui::RichText::new(readout).size(10.0).color(weak))
        .on_hover_text("The output trim that matches the two states' loudness (ADR 0066), or that the other state hasn't been heard yet");
    shared.match_db.store(compare.trim_db(), Ordering::Relaxed);
}

/// What a pedal looks like and what it says on hover.
struct Pedal<'a> {
    number: usize,
    name: &'a str,
    color: Color32,
    on: &'a BoolParam,
    hover: &'a str,
}

/// The height of the overview strip above the pages, and of the tabs under it (ADR 0024).
const OVERVIEW_H: f32 = 30.0;
const TABS_H: f32 = 20.0;
const STRIP_GAP: f32 = 4.0;

/// Whether a slot has a rect on the page now. A slot off the page has none.
fn on_page(r: &Rect) -> bool {
    r.min.x.is_finite() && r.min.y.is_finite() && r.max.x.is_finite() && r.max.y.is_finite()
}

fn pedalboard(ui: &mut egui::Ui, setter: &ParamSetter, area: Rect, p: &BassPedalboardParams, shared: &Shared, meters: &Meters, files: &Files) {
    ui.painter().rect_filled(area, 12.0, BOARD);
    let inner = area.shrink(10.0);
    let side = 78.0;
    let gap = 14.0;
    let row_gap = 20.0;
    let in_rect = Rect::from_min_size(inner.min, Vec2::new(side, inner.height()));
    let out_rect = Rect::from_min_max(Pos2::new(inner.right() - side, inner.top()), inner.max);
    let board = Rect::from_min_max(Pos2::new(in_rect.right() + gap, inner.top()), Pos2::new(out_rect.left() - gap, inner.bottom()));
    let layout = p.order.layout();
    let order = layout.order;
    let weights = p.widths.get();
    let split_merge = paths_of(&order);

    // With a Split, an overview of the whole chain and a tab for each page sit above the page
    // (ADR 0024). Without one, the board is one page, as before.
    let page_area = if split_merge.is_some() {
        overview(ui, setter, p, &layout, Rect::from_min_size(board.min, Vec2::new(board.width(), OVERVIEW_H)));
        let tabs = Rect::from_min_size(Pos2::new(board.left(), board.top() + OVERVIEW_H + STRIP_GAP), Vec2::new(board.width(), TABS_H));
        page_tabs(ui, p, &layout, tabs);
        Rect::from_min_max(Pos2::new(board.left(), tabs.bottom() + STRIP_GAP), board.max)
    } else {
        board
    };

    // The rows of the page on show, each with the area it's drawn in: two rows at most, of up
    // to four pedals each.
    let page = pages::shown(&layout, p.page.get());
    let row_slots = pages::rows_of(&pages::slots_of(&layout, page));
    let row_h = if row_slots.len() > 1 { (page_area.height() - row_gap) / 2.0 } else { page_area.height() };
    let rows: Vec<(Vec<usize>, Rect)> = row_slots
        .into_iter()
        .enumerate()
        .map(|(i, row)| {
            let top = page_area.top() + i as f32 * (row_h + row_gap);
            (row, Rect::from_min_size(Pos2::new(page_area.left(), top), Vec2::new(page_area.width(), row_h)))
        })
        .collect();
    let mut slots = [Rect::NOTHING; SLOTS];
    for (row, area) in &rows {
        let row_weights: Vec<f32> = row.iter().map(|&slot| weights[order[slot] as usize]).collect();
        let widths = row_widths(&row_weights, area.width() - gap * (row.len() - 1) as f32, MIN_PEDAL_WIDTH);
        let mut x = area.left();
        for (&slot, w) in row.iter().zip(widths) {
            slots[slot] = Rect::from_min_size(Pos2::new(x, area.top()), Vec2::new(w, row_h));
            x += w + gap;
        }
    }

    // The cable goes under everything, in signal order, through the pedals on the page.
    let first = rows.first().map(|(row, _)| slots[row[0]]);
    let last = rows.last().and_then(|(row, _)| row.last().map(|&slot| slots[slot]));
    let input_y = first.map_or(page_area.top() + 62.0, jack_y);
    let output_y = last.map_or(page_area.top() + 62.0, jack_y);
    let input = Pos2::new(in_rect.right(), input_y);
    let output = Pos2::new(out_rect.left(), output_y);
    page_cables(ui, &slots, &rows, input, output, gap, row_gap, split_merge);
    input_column(ui, setter, in_rect, p, meters, shared, input_y);
    let tools = [
        (&p.rumble, "RUMBLE", "Rumble filter: a 20 Hz high-pass that takes out the sub-bass rumble, and leaves the low E and B alone"),
        (&p.mono_low, "MONO LOW", "Mono below 120 Hz: sums the low end of both channels. Out-of-phase stereo basses cancel when summed, so use it for a mono bass"),
        (&p.small_speaker, "SMALL SPK", "Small speaker: adds harmonics that follow the note, so the bass reads on a phone or laptop speaker. Listen before using it with a full rig"),
        (&p.headphones, "PHONES", "Headphones: crossfeed, so a little of each channel reaches the other ear as it does from speakers, and a mono bass keeps its level"),
    ];
    io_column(ui, setter, out_rect, "OUTPUT", &p.output, "The level out of the last pedal", &meters.output, shared, output_y, false, Some(&p.auto_gain), &tools);

    if rows.is_empty() {
        // An empty path says so, and how to fill it.
        let name = if page == pages::Page::A { "PATH A" } else { "PATH B" };
        let painter = ui.painter();
        painter.rect_stroke(page_area, 12.0, Stroke::new(1.0, GRID), StrokeKind::Inside);
        painter.text(page_area.center() - Vec2::new(0.0, 8.0), Align2::CENTER_CENTER, format!("{name}: EMPTY"), FontId::proportional(13.0), LABEL);
        painter.text(
            page_area.center() + Vec2::new(0.0, 12.0),
            Align2::CENTER_CENTER,
            "Put an effect between the Split and the Merge on this path with its A/B switch",
            FontId::proportional(11.0),
            DIM,
        );
    }

    for (slot, (&kind, &rect)) in order.iter().zip(&slots).enumerate() {
        if on_page(&rect) {
            draw_pedal(ui, setter, kind, rect, slot + 1, p, shared, files);
        }
    }
    // A switch on each effect between a Split and a Merge, to put it on path A or B (ADR 0019).
    if let Some((split, merge)) = split_merge {
        for (slot, &rect) in slots.iter().enumerate().take(merge.unwrap_or(SLOTS)).skip(split + 1) {
            if on_page(&rect) {
                path_switch(ui, p, &layout, rect, slot);
            }
        }
    }
    let row_slots: Vec<Vec<usize>> = rows.iter().map(|(row, _)| row.clone()).collect();
    resize_borders(ui, p, &order, &slots, &row_slots);
    reorder(ui, p, &layout, &slots);
    effect_picker(ui, p, &layout, &slots);
}

/// The height of a pedal's jacks: the cable runs through them.
fn jack_y(r: Rect) -> f32 {
    r.top() + 62.0
}

/// The cable through a page's pedals, in signal order: from the input along a row, turning at
/// the end of a row to the start of the next. On the main page of a split board, the cable from
/// the Split to the Merge runs below the row under a label, because the signal goes round the
/// paths on the other pages (ADR 0019, ADR 0024).
#[allow(clippy::too_many_arguments)]
fn page_cables(
    ui: &egui::Ui,
    slots: &[Rect; SLOTS],
    rows: &[(Vec<usize>, Rect)],
    input: Pos2,
    output: Pos2,
    gap: f32,
    row_gap: f32,
    split_merge: Option<(usize, Option<usize>)>,
) {
    let jack_in = |r: Rect| Pos2::new(r.left(), jack_y(r));
    let jack_out = |r: Rect| Pos2::new(r.right(), jack_y(r));
    let row_of = |slot: usize| rows.iter().position(|(row, _)| row.contains(&slot));
    let seq: Vec<usize> = rows.iter().flat_map(|(row, _)| row.iter().copied()).collect();
    let (Some(&first), Some(&last_slot)) = (seq.first(), seq.last()) else {
        cable(ui, &[input, output]);
        return;
    };
    cable(ui, &[input, jack_in(slots[first])]);
    let mid_y = rows.first().map_or(0.0, |(_, r)| r.bottom() + row_gap / 2.0);
    let bypass_y = rows.first().map_or(0.0, |(_, r)| r.bottom() + row_gap / 2.0);
    for pair in seq.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let (ra, rb) = (slots[a], slots[b]);
        if split_merge == Some((a, Some(b))) {
            let turn_x = ra.right() + gap / 2.0;
            let back_x = rb.left() - gap / 2.0;
            cable(ui, &[jack_out(ra), Pos2::new(turn_x, jack_y(ra)), Pos2::new(turn_x, bypass_y), Pos2::new(back_x, bypass_y), Pos2::new(back_x, jack_y(rb)), jack_in(rb)]);
            // On a layer above the pedals, so their shadows don't cover it; popups stay above it.
            let painter = ui.painter().clone().with_layer_id(egui::LayerId::new(egui::Order::Middle, ui.scope_id().with("path-label")));
            let centre = Pos2::new((turn_x + back_x) / 2.0, bypass_y);
            let text = painter.layout_no_wrap("PATH A + B".to_owned(), FontId::proportional(10.0), LABEL);
            let chip = Rect::from_center_size(centre, text.size() + Vec2::new(10.0, 4.0));
            painter.rect_filled(chip, 6.0, BOARD);
            painter.galley(chip.min + Vec2::new(5.0, 2.0), text, LABEL);
        } else if row_of(a) == row_of(b) {
            cable(ui, &[jack_out(ra), jack_in(rb)]);
        } else {
            let turn_x = ra.right() + gap / 2.0;
            let back_x = rb.left() - gap / 2.0;
            cable(ui, &[jack_out(ra), Pos2::new(turn_x, jack_y(ra)), Pos2::new(turn_x, mid_y), Pos2::new(back_x, mid_y), Pos2::new(back_x, jack_y(rb)), jack_in(rb)]);
        }
    }
    let last = slots[last_slot];
    match split_merge {
        // No Merge: the paths join at the end of the board, so the cable runs on from the Split.
        Some((split, None)) if last_slot == split => {
            let turn_x = last.right() + gap / 2.0;
            let out_x = output.x - gap / 2.0;
            cable(ui, &[jack_out(last), Pos2::new(turn_x, jack_y(last)), Pos2::new(turn_x, bypass_y), Pos2::new(out_x, bypass_y), Pos2::new(out_x, output.y), output]);
        }
        _ => cable(ui, &[jack_out(last), output]),
    }
}

/// The overview strip: every effect in signal order, with its page under its name and its light.
/// Click a tile to show the page it's on; click its light to turn the effect on or off (ADR 0024).
fn overview(ui: &mut egui::Ui, setter: &ParamSetter, p: &BassPedalboardParams, layout: &Layout, rect: Rect) {
    let gap = 8.0;
    let tile_w = (rect.width() - gap * (SLOTS - 1) as f32) / SLOTS as f32;
    let current = pages::shown(layout, p.page.get());
    for slot in 0..SLOTS {
        let kind = layout.order[slot];
        let tile = Rect::from_min_size(Pos2::new(rect.left() + slot as f32 * (tile_w + gap), rect.top()), Vec2::new(tile_w, rect.height()));
        let page = pages::page_of(layout, slot);
        let here = page == current;
        let on = p.on(kind).value();
        let color = pedal_color(kind);
        let painter = ui.painter();
        painter.rect_filled(tile, 8.0, if here { mix(BODY, color, 0.28) } else { Color32::from_gray(30) });
        painter.rect_stroke(tile, 8.0, Stroke::new(if here { 1.5 } else { 1.0 }, if here { color } else { GRID }), StrokeKind::Inside);
        let name = format!("{} {}", slot + 1, pedal_name(kind));
        painter.text(tile.left_top() + Vec2::new(9.0, 9.0), Align2::LEFT_CENTER, name, FontId::proportional(9.5), if on { TEXT } else { LABEL });
        let place = match page {
            pages::Page::Main => "MAIN",
            pages::Page::A => "PATH A",
            pages::Page::B => "PATH B",
        };
        painter.text(tile.left_top() + Vec2::new(9.0, 21.0), Align2::LEFT_CENTER, place, FontId::proportional(9.0), DIM);
        let led = tile.right_top() + Vec2::new(-12.0, 21.0);
        if on {
            painter.circle_filled(led, 6.0, color.gamma_multiply(0.35));
        }
        painter.circle_filled(led, 4.0, if on { mix(color, Color32::WHITE, 0.35) } else { Color32::from_gray(45) });

        let body = ui
            .interact(tile, ui.scope_id().with(("tile", slot)), Sense::click())
            .on_hover_text(format!("Show the page {} is on", pedal_name(kind)))
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if body.clicked() {
            p.page.set(page);
        }
        let light = ui
            .interact(Rect::from_center_size(led, Vec2::splat(20.0)), ui.scope_id().with(("light", slot)), Sense::click())
            .on_hover_text(format!("Click to turn {} {}", pedal_name(kind), if on { "off" } else { "on" }))
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if light.clicked() {
            set(setter, p.on(kind), !on);
        }
    }
}

/// The tabs under the overview: the main page, then path A and path B, each with how many
/// pedals it holds (ADR 0024).
fn page_tabs(ui: &mut egui::Ui, p: &BassPedalboardParams, layout: &Layout, rect: Rect) {
    use pages::Page;
    let current = pages::shown(layout, p.page.get());
    let gap = 8.0;
    let tab_w = (rect.width() - gap * 2.0) / 3.0;
    for (i, (page, name, hover)) in [
        (Page::Main, "MAIN", "The pedals before the Split, the Split and the Merge, and the pedals after the Merge"),
        (Page::A, "PATH A", "The pedals between the Split and the Merge on path A"),
        (Page::B, "PATH B", "The pedals between the Split and the Merge on path B"),
    ]
    .into_iter()
    .enumerate()
    {
        let tab = Rect::from_min_size(Pos2::new(rect.left() + i as f32 * (tab_w + gap), rect.top()), Vec2::new(tab_w, rect.height()));
        let count = pages::slots_of(layout, page).len();
        let text = format!("{name}  ·  {count} pedal{}", if count == 1 { "" } else { "s" });
        let response = ui.put(tab, egui::Button::selectable(current == page, egui::RichText::new(text).size(11.0))).on_hover_text(hover);
        if response.clicked() {
            p.page.set(page);
        }
    }
}

/// The switch on an effect between a Split and a Merge: which path it's on (ADR 0019).
fn path_switch(ui: &mut egui::Ui, p: &BassPedalboardParams, layout: &Layout, rect: Rect, slot: usize) {
    let on_b = layout.path_b[slot];
    let button = Rect::from_center_size(Pos2::new(rect.right() - 30.0, Chrome::of(rect).switch_centre(rect).y), Vec2::new(30.0, 20.0));
    let text = egui::RichText::new(if on_b { "B" } else { "A" }).size(11.0).strong().color(TEXT);
    let hover = "Which path this effect is on: A or B, the two paths between the Split and the Merge. Click to put it on the other one";
    if ui.put(button, egui::Button::new(text).fill(Color32::from_gray(50))).on_hover_text(hover).clicked() {
        p.order.set_layout(&toggled(layout, slot));
    }
}

/// The borders between neighbouring pedals: drag one to make the pedal on one side wider and
/// the other narrower, double-click it to make them the same width (ADR 0014).
fn resize_borders(ui: &mut egui::Ui, p: &BassPedalboardParams, order: &Order, slots: &[Rect; SLOTS], rows: &[Vec<usize>]) {
    let weights = p.widths.get();
    for row in rows {
        for pair in row.windows(2) {
            let (slot, next) = (pair[0], pair[1]);
            let (left, right) = (slots[slot], slots[next]);
            let (a, b) = (order[slot] as usize, order[next] as usize);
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
fn reorder(ui: &mut egui::Ui, p: &BassPedalboardParams, layout: &Layout, slots: &[Rect; SLOTS]) {
    let order = &layout.order;
    let drag_id = ui.scope_id().with("reorder");
    let mut dragging: Option<usize> = ui.data(|d| d.get_temp(drag_id));
    let pointer = ui.input(|i| i.pointer.interact_pos());
    for (slot, rect) in slots.iter().enumerate() {
        if !on_page(rect) {
            continue;
        }
        // The name strip, short of the light.
        let strip = Rect::from_min_max(rect.min, Pos2::new(rect.right() - 30.0, rect.top() + 34.0));
        let hover = match category_of(order[slot]) {
            Some(category) => format!("{}, {}. Click to choose another effect for this slot. Drag to move this pedal along the chain", pedal_name(order[slot]), category.to_lowercase()),
            None => "Click to choose an effect for this slot".to_owned(),
        };
        let response = ui
            .interact(strip, ui.scope_id().with(("strip", slot)), Sense::click_and_drag())
            .on_hover_text(hover)
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        // An empty slot has nothing else on it, so all of it opens the list.
        let body_clicked = order[slot] == Kind::Tuner && {
            let body = Rect::from_min_max(Pos2::new(rect.left(), strip.bottom()), rect.max);
            ui.interact(body, ui.scope_id().with(("empty", slot)), Sense::click())
                .on_hover_text("Click to choose an effect for this slot")
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
        };
        if response.clicked() || body_clicked {
            let picker = ui.scope_id().with("picker");
            let open: Option<usize> = ui.data(|d| d.get_temp(picker));
            ui.data_mut(|d| d.insert_temp(picker, if open == Some(slot) { usize::MAX } else { slot }));
        }
        if response.drag_started() {
            dragging = Some(slot);
        }
        if response.drag_stopped() && dragging == Some(slot) {
            if let Some(to) = pointer.and_then(|pos| slots.iter().position(|r| r.contains(pos))) {
                if to != slot {
                    p.order.set_layout(&moved(layout, slot, to));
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

/// The list of effects that opens under a pedal's name: picking one puts it in that slot, and
/// one already on the board trades places with it (ADR 0018).
fn effect_picker(ui: &mut egui::Ui, p: &BassPedalboardParams, layout: &Layout, slots: &[Rect; SLOTS]) {
    let order = &layout.order;
    let picker = ui.scope_id().with("picker");
    let Some(slot) = ui.data(|d| d.get_temp::<usize>(picker)).filter(|&s| s < SLOTS && on_page(&slots[s])) else {
        ui.data_mut(|d| d.remove::<usize>(picker.with("focused")));
        return;
    };
    let anchor = slots[slot].left_top() + Vec2::new(8.0, 34.0);
    // Focus goes to the effect in the slot (the first effect for an empty slot) when the list
    // opens, so the arrow keys, Space and Enter work from the start (ADR 0068). It's asked for
    // until it takes, since the click that opened the list can clear it on that frame.
    let focused_once = picker.with("focused");
    let focus_now = ui.data(|d| d.get_temp::<usize>(focused_once)) != Some(slot);
    let target = if order[slot] == Kind::Tuner { CATEGORIES[0].1[0] } else { order[slot] };
    let mut chosen = None;
    let area = egui::Area::new(picker.with("area")).order(egui::Order::Foreground).fixed_pos(anchor).constrain_to(ui.ctx().content_rect().shrink(6.0)).show(ui.ctx(), |ui| {
        egui::Frame::popup(ui.style()).fill(Color32::from_rgb(30, 32, 38)).stroke(Stroke::new(1.0, GRID)).show(ui, |ui| {
            let heading = match order[slot] {
                Kind::Tuner => format!("SLOT {}: CHOOSE AN EFFECT", slot + 1),
                kind => format!("SLOT {}: {}", slot + 1, pedal_name(kind)),
            };
            ui.label(egui::RichText::new(heading).size(11.0).color(LABEL));
            ui.add_space(2.0);
            // By category, in two columns so the list fits the minimum window; the tuner is built
            // into the input (ADR 0026), so it's in none.
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                for column in picker_columns() {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        for (i, &(category, kinds)) in column.iter().enumerate() {
                            ui.add_space(if i > 0 { 6.0 } else { 2.0 });
                            category_heading(ui, category);
                            for &kind in kinds {
                                let place = order.iter().position(|&k| k == kind);
                                let response = picker_row(ui, kind, place, slot);
                                if focus_now && kind == target {
                                    if response.has_focus() {
                                        ui.data_mut(|d| d.insert_temp(focused_once, slot));
                                    } else {
                                        response.request_focus();
                                    }
                                }
                                if response.clicked() {
                                    chosen = Some(kind);
                                }
                            }
                        }
                    });
                }
            });
        });
    });
    let clicked_outside = ui.input(|i| i.pointer.any_click())
        && ui.input(|i| i.pointer.interact_pos()).is_some_and(|pos| !area.response.rect.contains(pos) && !slots[slot].contains(pos));
    if let Some(kind) = chosen {
        p.order.set_layout(&with(layout, slot, kind));
    }
    if chosen.is_some() || clicked_outside || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        ui.data_mut(|d| d.insert_temp(picker, usize::MAX));
    }
}

/// The picker's categories in two columns, split where the effects (not the categories) are
/// closest to half, so neither column runs much longer than the other.
fn picker_columns() -> [&'static [(&'static str, &'static [Kind])]; 2] {
    let total: usize = CATEGORIES.iter().map(|(_, kinds)| kinds.len()).sum();
    let mut best = (usize::MAX, 1);
    let mut before = 0;
    for split in 1..CATEGORIES.len() {
        before += CATEGORIES[split - 1].1.len();
        let off = before.abs_diff(total - before);
        if off < best.0 {
            best = (off, split);
        }
    }
    let (left, right) = CATEGORIES.split_at(best.1);
    [left, right]
}

/// A category's name over a hairline, the width of the column.
fn category_heading(ui: &mut egui::Ui, category: &str) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(PICKER_ROW_WIDTH, 16.0), Sense::hover());
    let painter = ui.painter();
    painter.text(rect.left_center() + Vec2::new(2.0, -1.0), Align2::LEFT_CENTER, category, FontId::proportional(10.0), DIM);
    painter.line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0, GRID));
}

const PICKER_ROW_WIDTH: f32 = 178.0;

/// One effect in the picker: its colour, its name and, when it's elsewhere on the board, the
/// slot it's in. The whole row is the button, so hover and focus light it from edge to edge.
fn picker_row(ui: &mut egui::Ui, kind: Kind, place: Option<usize>, slot: usize) -> egui::Response {
    let current = place == Some(slot);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(PICKER_ROW_WIDTH, 20.0), Sense::click());
    let color = pedal_color(kind);
    let painter = ui.painter();
    if current {
        painter.rect_filled(rect, 4.0, mix(Color32::from_rgb(30, 32, 38), color, 0.28));
    } else if response.hovered() || response.has_focus() {
        painter.rect_filled(rect, 4.0, Color32::from_gray(52));
    }
    if response.has_focus() {
        painter.rect_stroke(rect, 4.0, Stroke::new(1.5, LABEL), StrokeKind::Inside);
    }
    painter.circle_filled(rect.left_center() + Vec2::new(10.0, 0.0), 4.5, color);
    let name = if current || response.hovered() { TEXT } else { LABEL };
    painter.text(rect.left_center() + Vec2::new(22.0, 0.0), Align2::LEFT_CENTER, pedal_name(kind), FontId::proportional(12.0), name);
    if current {
        painter.text(rect.right_center() - Vec2::new(8.0, 0.0), Align2::RIGHT_CENTER, "HERE", FontId::proportional(9.5), TEXT);
    } else if let Some(other) = place {
        // A chip with the slot it's in: picking it swaps the two.
        let label = painter.layout_no_wrap(format!("SLOT {}", other + 1), FontId::proportional(9.5), LABEL);
        let chip = Rect::from_min_size(rect.right_center() - Vec2::new(label.size().x + 14.0, label.size().y / 2.0 + 2.0), label.size() + Vec2::new(8.0, 4.0));
        painter.rect_stroke(chip, 3.0, Stroke::new(1.0, GRID), StrokeKind::Inside);
        painter.galley(chip.min + Vec2::new(4.0, 2.0), label, LABEL);
    }
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(match place {
        Some(o) if o == slot => "In this slot now".to_owned(),
        Some(o) => format!("On the board in slot {}: picking it swaps the two", o + 1),
        None => "Not on the board: picking it replaces this slot's effect".to_owned(),
    });
    let state = match place {
        Some(o) if o == slot => " (in this slot)".to_owned(),
        Some(o) => format!(" (in slot {})", o + 1),
        None => String::new(),
    };
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, current, format!("{}{state}", pedal_name(kind))));
    response
}

fn pedal_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Comp => "COMPRESSOR",
        Kind::Oct => "OCTAVER",
        Kind::Drive => "AMP DRIVE",
        Kind::Filter => "ENV FILTER",
        Kind::Chorus => "CHORUS",
        Kind::Delay => "DELAY",
        Kind::Eq => "GRAPHIC EQ",
        // The tuner is built into the input now (ADR 0026): in a slot, it's an empty slot.
        Kind::Tuner => "EMPTY SLOT",
        Kind::Synth => "SYNTH",
        Kind::Fuzz => "FUZZ",
        Kind::Gate => "NOISE GATE",
        Kind::Phaser => "PHASER",
        Kind::Flanger => "FLANGER",
        Kind::Tremolo => "TREMOLO",
        Kind::Reverb => "REVERB",
        Kind::Wah => "WAH",
        Kind::Freeze => "FREEZE",
        Kind::Split => "SPLIT",
        Kind::Merge => "MERGE",
        Kind::Nam => "NAM AMP",
        Kind::Cab => "CAB IR",
        Kind::Crush => "BITCRUSHER",
        Kind::Pitch => "PITCH SHIFTER",
        Kind::Overdrive => "BASS OVERDRIVE",
        Kind::Multiband => "MULTIBAND",
        Kind::Di => "DI PREAMP",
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
        Kind::Tuner => Color32::from_gray(95),
        Kind::Synth => SYNTH,
        Kind::Fuzz => FUZZ,
        Kind::Gate => GATE,
        Kind::Phaser => PHASER,
        Kind::Flanger => FLANGER,
        Kind::Tremolo => TREMOLO,
        Kind::Reverb => REVERB,
        Kind::Wah => WAH,
        Kind::Freeze => FREEZE,
        Kind::Split => SPLIT,
        Kind::Merge => MERGE,
        Kind::Nam => NAM,
        Kind::Cab => CAB,
        Kind::Crush => CRUSH,
        Kind::Pitch => PITCH,
        Kind::Overdrive => BASS_OD,
        Kind::Multiband => MULTIBAND,
        Kind::Di => DI,
    }
}

/// One pedal, in the slot `r`, numbered by its place in the chain.
#[allow(clippy::too_many_arguments)]
fn draw_pedal(ui: &mut egui::Ui, setter: &ParamSetter, kind: Kind, r: Rect, number: usize, p: &BassPedalboardParams, shared: &Shared, files: &Files) {
    match kind {
        Kind::Comp => {
        let display = pedal(ui, setter, r, &Pedal { number, name: "COMPRESSOR", color: COMP, on: &p.comp.on, hover: "Evens out loud and soft notes" });
        knobs(ui, setter, r, COMP, &[
            Knob::new(&p.comp.input, "INPUT", "Gain into the compressor. The threshold is fixed, so more input means more squeeze", p.comp.input.preview_normalized(0.0)),
            Knob::new(&p.comp.attack, "ATTACK", "How fast it clamps down. Slower lets the start of each note through for more punch", 0.0).short("ATK"),
            Knob::new(&p.comp.release, "RELEASE", "How fast it lets go after the note gets quieter", 0.0).short("REL"),
            Knob::new(&p.comp.output, "OUTPUT", "The level out of the compressor. Raise it to make up what the compression takes off", p.comp.output.preview_normalized(0.0)).short("OUT"),
            Knob::new(&p.comp.blend, "BLEND", "How much compressed sound is mixed with the note. 100% is full compression; less keeps the attack", p.comp.blend.preview_normalized(0.0)).short("BLND"),
        ]);
        comp_display(ui, display, p, shared);
        let on = p.comp.on.value();
        let ratio = p.comp.ratio.value();
        if footer_switch(ui, display, &p.comp.ratio.to_string(), on, "Ratio: 4:1 is gentle, 20:1 is close to a limiter. Click for the next one") {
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
            Knob::new(&p.drive.tight, "TIGHT", "Cuts the bass before the drive and restores it after, so low notes flub less", 0.0).short("TGHT"),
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
            Knob::new(&p.filter.sens, "SENS", "How much of your playing strength opens the filter, from a light touch to a hard pick", 0.0),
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
        let display = pedal(ui, setter, r, &Pedal { number, name: "DELAY", color: DELAY, on: &p.delay.on, hover: "Echoes. Each repeat is a little darker. Click the echoes for the wobble, modulation, ducking and sync" });
        // The echoes' screen flips the knob row between the time and the rest (ADR 0042).
        let more = delay_more_toggle(ui, display);
        if more {
            knobs(ui, setter, r, DELAY, &[
                Knob::new(&p.delay.wobble, "WOBBLE", "The tape wow and flutter on the repeats. 100 is the shipped depth, 0 none", 0.0).short("WOB"),
                Knob::new(&p.delay.mod_depth, "MOD", "How far a slow sine wobbles the time of the repeats, from none to a warble", 0.0),
                Knob::new(&p.delay.mod_rate, "MOD RATE", "The speed of the modulation", 0.0).short("RATE"),
                Knob::new(&p.delay.duck_depth, "DUCK", "How far the repeats drop while you play, with Duck on", 0.0),
            ]);
        } else {
            knobs(ui, setter, r, DELAY, &[
                Knob::new(&p.delay.time, "TIME", "The time between echoes. With Sync on it follows the host's tempo", 0.0),
                Knob::new(&p.delay.feedback, "REPEATS", "How many times the echo repeats", 0.0),
                Knob::new(&p.delay.mix, "MIX", "The level of the echoes", 0.0),
                Knob::new(&p.delay.low_cut, "LOW CUT", "Cuts the low end out of the repeats only, so they don't mud the bass. FLAT keeps them all. The dry bass is never cut", 0.0).short("LOW"),
            ]);
        }
        delay_display(ui, display, p);
        if more {
            let division = p.delay.division.value();
            let next_division = DelayDivisionParam::ALL[(division as usize + 1) % DelayDivisionParam::ALL.len()];
            let release = p.delay.duck_release.value();
            let releases = [0.1f32, 0.3, 0.6, 1.0, 2.0];
            let next_release = releases.iter().copied().find(|&v| v > release + 0.001).unwrap_or(releases[0]);
            let labels = [
                (format!("SYNC {}", DelayDivisionParam::variants()[division as usize]), p.delay.sync.value(), "Click for the next note length. It applies when Sync is on"),
                (format!("REL {:.1} s", release), true, "How long the repeats take to come back after the bass stops. Click for the next setting"),
                (String::from("TRAILS"), p.delay.trails.value(), "The repeats ring out after the footswitch goes off, instead of stopping (ADR 0062). Click to switch"),
            ];
            let items: Vec<(&str, bool, &str)> = labels.iter().map(|(t, v, h)| (t.as_str(), *v, *h)).collect();
            if let Some(i) = footer_row(ui, display, &items, p.delay.on.value()) {
                match i {
                    0 => set(setter, &p.delay.division, next_division),
                    1 => set(setter, &p.delay.duck_release, next_release),
                    _ => set(setter, &p.delay.trails, !p.delay.trails.value()),
                }
            }
        } else {
            let bbd = p.delay.mode.value() == DelayModeParam::Bbd;
            let duck = p.delay.duck.value();
            let sync = p.delay.sync.value();
            let items = [
                (if bbd { "BBD" } else { "DIG" }, bbd, "DIG is the digital line. BBD darkens the repeats the way a bucket-brigade chip does, more on long delays. Click to switch"),
                ("DUCK", duck, "Turns the repeats down while you play, so they don't crowd the note. Click to switch"),
                ("SYNC", sync, "Takes the time from the host's tempo, as the note length on the next page. Click to switch"),
            ];
            if let Some(i) = footer_row(ui, display, &items, p.delay.on.value()) {
                match i {
                    0 => set(setter, &p.delay.mode, if bbd { DelayModeParam::Digital } else { DelayModeParam::Bbd }),
                    1 => set(setter, &p.delay.duck, !duck),
                    _ => set(setter, &p.delay.sync, !sync),
                }
            }
        }
        }
        Kind::Eq => {
        pedal(ui, setter, r, &Pedal { number, name: "GRAPHIC EQ", color: EQ, on: &p.eq.on, hover: "Seven bands for bass, 15 dB up or down each, and a level" });
        eq_panel(ui, setter, r, p);
        }
        Kind::Tuner => empty_slot(ui, r, number),
        Kind::Synth => {
        let display = pedal(ui, setter, r, &Pedal { number, name: "SYNTH", color: SYNTH, on: &p.synth.on, hover: "A monophonic bass synth that follows the note you play" });
        knobs(ui, setter, r, SYNTH, &[
            Knob::new(&p.synth.dry, "DRY", "The level of your bass", 0.0),
            Knob::new(&p.synth.synth, "SYNTH", "The level of the synth", 0.0).short("SYN"),
            Knob::new(&p.synth.sens, "SENS", "How much playing strength opens the synth and its filter", 0.0),
            Knob::new(&p.synth.ctrl, "CTRL", "The filter's cutoff. On Wobble it's the wobble speed, on Glide the slide time", 0.0),
        ]);
        synth_display(ui, setter, display, p, shared);
        }
        Kind::Fuzz => {
        let display = pedal(ui, setter, r, &Pedal { number, name: "FUZZ", color: FUZZ, on: &p.fuzz.on, hover: "A bass fuzz, with clean low end kept under it" });
        knobs(ui, setter, r, FUZZ, &[
            Knob::new(&p.fuzz.fuzz, "FUZZ", "How hard it's pushed, from grit to a square-wave buzz", 0.0),
            Knob::new(&p.fuzz.tone, "TONE", "Darker to brighter", 0.0),
            Knob::new(&p.fuzz.blend, "LOWS", "Clean bass under the fuzz, below about 250 Hz, so the fundamental stays solid", 0.0),
            Knob::new(&p.fuzz.bias, "BIAS", "How much a loud note sags the clipper, so a decaying note breaks up and sputters. 0 is the static fuzz", 0.0),
            Knob::new(&p.fuzz.level, "LEVEL", "The level of the fuzz", p.fuzz.level.preview_normalized(0.0)),
        ]);
        fuzz_display(ui, display, p);
        }
        Kind::Overdrive => {
        let display = pedal(ui, setter, r, &Pedal { number, name: "BASS OVERDRIVE", color: BASS_OD, on: &p.overdrive.on, hover: "A stompbox overdrive with the bass's low end kept dry under it" });
        knobs(ui, setter, r, BASS_OD, &[
            Knob::new(&p.overdrive.drive, "DRIVE", "How hard the highs are pushed into the clipper", 0.0),
            Knob::new(&p.overdrive.tone, "TONE", "Darker to brighter, after the clipper", 0.0),
            Knob::new(&p.overdrive.lows, "LOWS", "The dry bass under the drive, below about 150 Hz, so the fundamental stays solid. At 0 the drive takes the whole bass", 0.0),
            Knob::new(&p.overdrive.level, "LEVEL", "The level of the overdrive", p.overdrive.level.preview_normalized(0.0)),
        ]);
        bass_od_display(ui, display, p);
        let thin = p.overdrive.thin.value();
        if footer_switch(ui, display, if thin { "THIN" } else { "FULL" }, p.overdrive.on.value(), "Thin drives the mids harder, as an op-amp's mid hump, for a tighter, more cutting top. Full is the flat drive. Click to switch") {
            set(setter, &p.overdrive.thin, !thin);
        }
        }
        Kind::Gate => {
        let display = pedal(ui, setter, r, &Pedal { number, name: "NOISE GATE", color: GATE, on: &p.gate.on, hover: "Silences hum and noise between notes" });
        knobs(ui, setter, r, GATE, &[
            Knob::new(&p.gate.threshold, "THRESHOLD", "How loud a note has to be to open the gate. Set it just above the hum", 0.0).short("THRESH"),
            Knob::new(&p.gate.release, "RELEASE", "How fast it closes after a note, so long notes can ring out", 0.0).short("REL"),
            Knob::new(&p.gate.range, "RANGE", "How far a closed gate drops. All the way down is silence; less lets some of the note's tail and noise through", 0.0),
            Knob::new(&p.gate.hold, "HOLD", "How long it stays open after the note falls under the threshold, so a decaying note doesn't chatter", 0.0),
        ]);
        gate_display(ui, display, p, shared);
        let mains = p.gate.mains.value();
        if footer_switch(ui, display, &format!("HUM {}", p.gate.mains.to_string()), p.gate.on.value(), "Filters the mains hum out of the detector only, so hum doesn't hold the gate open. Click for the next setting") {
            let next = MainsParam::from_index((mains as usize + 1) % MainsParam::variants().len());
            set(setter, &p.gate.mains, next);
        }
        }
        Kind::Phaser => {
        let display = pedal(ui, setter, r, &Pedal { number, name: "PHASER", color: PHASER, on: &p.phaser.on, hover: "A sweeping phaser over everything above the low end" });
        knobs(ui, setter, r, PHASER, &[
            Knob::new(&p.phaser.rate, "RATE", "The speed of the sweep", 0.0),
            Knob::new(&p.phaser.depth, "DEPTH", "How wide the sweep is", 0.0),
            Knob::new(&p.phaser.feedback, "RES", "Resonance: a sharper, more vocal sweep", 0.0),
            Knob::new(&p.phaser.mix, "MIX", "How deep the notches are", 0.0),
        ]);
        sweep_display(ui, display, PHASER, p.phaser.on.value(), p.phaser.rate.value(), p.phaser.depth.value(), &p.phaser.rate.to_string(), "SWEEP · JFET");
        }
        Kind::Flanger => {
        let display = pedal(ui, setter, r, &Pedal { number, name: "FLANGER", color: FLANGER, on: &p.flanger.on, hover: "A jet-like flanger. The lows stay out of it" });
        knobs(ui, setter, r, FLANGER, &[
            Knob::new(&p.flanger.rate, "RATE", "The speed of the sweep", 0.0),
            Knob::new(&p.flanger.depth, "DEPTH", "How wide the sweep is", 0.0),
            Knob::new(&p.flanger.feedback, "REGEN", "Feedback: from subtle to metallic", 0.0),
            Knob::new(&p.flanger.mix, "MIX", "The level of the flanged copy", 0.0),
        ]);
        sweep_display(ui, display, FLANGER, p.flanger.on.value(), p.flanger.rate.value(), p.flanger.depth.value(), &p.flanger.rate.to_string(), "SWEEP");
        let (sweep, thru, invert) = (p.flanger.sweep.value(), p.flanger.through_zero.value(), p.flanger.regen_invert.value());
        let switches = [
            (if sweep { "LOG" } else { "LIN" }, "LIN sweeps the delay evenly; LOG moves through octaves at the same rate, like a tape or BBD", sweep, &p.flanger.sweep),
            (if thru { "THRU 0" } else { "NO THRU" }, "THRU 0 sweeps the wet through zero for the classic whoosh. The lows are kept out", thru, &p.flanger.through_zero),
            (if invert { "REGEN -" } else { "REGEN +" }, "REGEN - inverts the feedback for a hollow, comb-like sound", invert, &p.flanger.regen_invert),
        ];
        let labels: Vec<(&str, bool, &str)> = switches.iter().map(|(t, h, v, _)| (*t, *v, *h)).collect();
        if let Some(i) = footer_row(ui, display, &labels, p.flanger.on.value()) {
            set(setter, switches[i].3, !switches[i].2);
        }
        }
        Kind::Tremolo => {
        let display = pedal(ui, setter, r, &Pedal { number, name: "TREMOLO", color: TREMOLO, on: &p.tremolo.on, hover: "The volume pulses up and down" });
        knobs(ui, setter, r, TREMOLO, &[
            Knob::new(&p.tremolo.rate, "RATE", "The speed of the pulse", 0.0),
            Knob::new(&p.tremolo.depth, "DEPTH", "How far the volume dips", 0.0),
        ]);
        tremolo_display(ui, display, p);
        // Each footer button cycles its own choice (ADR 0044).
        let (shape, lows, stereo, sync) = (p.tremolo.shape.value(), p.tremolo.lows.value(), p.tremolo.stereo.value(), p.tremolo.sync.value());
        let shape_label = match shape {
            crate::TremoloShapeParam::Sine => "SINE",
            crate::TremoloShapeParam::Square => "SQUARE",
            crate::TremoloShapeParam::Optical => "OPTICAL",
        };
        let lows_label = match lows {
            crate::TremoloLowsParam::Pulse => "PULSE",
            crate::TremoloLowsParam::Steady => "STEADY",
            crate::TremoloLowsParam::Opposite => "OPPOSITE",
        };
        let stereo_label = match stereo {
            crate::TremoloStereoParam::Same => "SAME",
            crate::TremoloStereoParam::Opposite => "OPPOSITE",
        };
        let sync_label = match sync {
            crate::TremoloSyncParam::Free => "FREE",
            crate::TremoloSyncParam::Bar => "1/1",
            crate::TremoloSyncParam::Half => "1/2",
            crate::TremoloSyncParam::Quarter => "1/4",
            crate::TremoloSyncParam::DottedQuarter => "1/4.",
            crate::TremoloSyncParam::Eighth => "1/8",
            crate::TremoloSyncParam::TripletEighth => "1/8T",
            crate::TremoloSyncParam::Sixteenth => "1/16",
        };
        let switches = [
            (shape_label, "The LFO shape: SINE pulses smoothly, SQUARE chops, OPTICAL is an LED and an LDR, a quick dip and a slow swell. Click to change"),
            (lows_label, "Which bands pulse: PULSE moves the whole sound, STEADY keeps the bass below 250 Hz level and pulses the top, OPPOSITE moves the bass against the top. Click to change"),
            (stereo_label, "SAME pulses both channels together. OPPOSITE pulses them out of step, an auto-pan that keeps the mono sum steady. Click to change"),
            (sync_label, "FREE runs at the RATE knob. The others run one pulse per division of the host's tempo. Click to change"),
        ];
        let items: Vec<(&str, bool, &str)> = switches.iter().map(|(t, h)| (*t, true, *h)).collect();
        if let Some(i) = footer_row(ui, display, &items, p.tremolo.on.value()) {
            match i {
                0 => set(setter, &p.tremolo.shape, match shape {
                    crate::TremoloShapeParam::Sine => crate::TremoloShapeParam::Square,
                    crate::TremoloShapeParam::Square => crate::TremoloShapeParam::Optical,
                    crate::TremoloShapeParam::Optical => crate::TremoloShapeParam::Sine,
                }),
                1 => set(setter, &p.tremolo.lows, match lows {
                    crate::TremoloLowsParam::Pulse => crate::TremoloLowsParam::Steady,
                    crate::TremoloLowsParam::Steady => crate::TremoloLowsParam::Opposite,
                    crate::TremoloLowsParam::Opposite => crate::TremoloLowsParam::Pulse,
                }),
                2 => set(setter, &p.tremolo.stereo, match stereo {
                    crate::TremoloStereoParam::Same => crate::TremoloStereoParam::Opposite,
                    crate::TremoloStereoParam::Opposite => crate::TremoloStereoParam::Same,
                }),
                _ => {
                    use crate::TremoloSyncParam as S;
                    const ORDER: [S; 8] = [S::Free, S::Bar, S::Half, S::Quarter, S::DottedQuarter, S::Eighth, S::TripletEighth, S::Sixteenth];
                    let at = ORDER.iter().position(|&v| v == sync).unwrap_or(0);
                    set(setter, &p.tremolo.sync, ORDER[(at + 1) % ORDER.len()]);
                }
            }
        }
        }
        Kind::Reverb => {
        let display = pedal(ui, setter, r, &Pedal { number, name: "REVERB", color: REVERB, on: &p.reverb.on, hover: "A room around the bass, with the lows kept out of it" });
        knobs(ui, setter, r, REVERB, &[
            Knob::new(&p.reverb.decay, "DECAY", "How long the tail lasts", 0.0),
            Knob::new(&p.reverb.tone, "TONE", "Darker to brighter", 0.0),
            Knob::new(&p.reverb.low_cut, "LOW CUT", "How much low end is kept out of the reverb, so it doesn't muddy the bass", 0.0).short("LOW"),
            Knob::new(&p.reverb.mix, "MIX", "The level of the reverb", 0.0),
            Knob::new(&p.reverb.duck, "DUCK", "How far the reverb dips while you play, so it sits under the bass. 0 is off", 0.0).short("DUCK"),
        ]);
        reverb_display(ui, display, p);
        }
        Kind::Wah => {
        let display = pedal(ui, setter, r, &Pedal { number, name: "WAH", color: WAH, on: &p.wah.on, hover: "A wah voiced for bass. Automate Position from the host to rock it" });
        knobs(ui, setter, r, WAH, &[
            Knob::new(&p.wah.position, "POSITION", "Heel down (dark) to toe down (bright). Automate it, or drag across the screen", 0.0).short("POS"),
            Knob::new(&p.wah.q, "Q", "How sharp the peak is at the heel", 0.0),
            Knob::new(&p.wah.q_follow, "FOLLOW", "How far the peak thins out as the pedal goes toe down (Q follow)", 0.0).short("FOL"),
            Knob::new(&p.wah.lows, "LOWS", "How much of the low end is kept under the wah, so a low E still sounds", 0.0).short("LOW"),
            Knob::new(&p.wah.mix, "MIX", "Wah against the clean bass", 0.0),
        ]);
        wah_display(ui, setter, display, p);
        let guitar = p.wah.range.value() == WahRange::Guitar;
        if footer_switch(ui, display, if guitar { "GUITAR" } else { "BASS" }, p.wah.on.value(), "BASS sweeps 180 Hz to 1.6 kHz; GUITAR sweeps 350 Hz to 2.2 kHz. Click to switch") {
            set(setter, &p.wah.range, if guitar { WahRange::Bass } else { WahRange::Guitar });
        }
        }
        Kind::Freeze => {
        let display = pedal(ui, setter, r, &Pedal { number, name: "FREEZE", color: FREEZE, on: &p.freeze.on, hover: "Holds the note you just played for as long as it's on" });
        knobs(ui, setter, r, FREEZE, &[
            Knob::new(&p.freeze.level, "LEVEL", "The level of the held note", 0.0),
            Knob::new(&p.freeze.dry, "DRY", "The level of what you play over it", 0.0),
            Knob::new(&p.freeze.octave, "OCTAVE", "The level of the held note an octave down, or up with UP", 0.0),
            Knob::new(&p.freeze.swell, "SWELL", "How long the held note takes to fade in", 0.0),
        ]);
        freeze_display(ui, display, p, shared);
        let up = p.freeze.octave_up.value();
        if footer_switch(ui, display, if up { "UP" } else { "DOWN" }, up, "Sets the octave layer an octave up (2x) or down (0.5x). Click to switch") {
            set(setter, &p.freeze.octave_up, !up);
        }
        }
        Kind::Split => {
        let display = pedal(ui, setter, r, &Pedal { number, name: "SPLIT", color: SPLIT, on: &p.split.on, hover: "Sends the bass down two paths, A and B, until the MERGE. Put effects on either path with its A/B switch" });
        knobs(ui, setter, r, SPLIT, &[
            Knob::new(&p.split.freq, "CROSSOVER", "Where the lows (path A) meet the highs (path B). Only in X-OVER", 0.0).short("XO"),
        ]);
        let crossover = p.split.crossover.value();
        if footer_switch(ui, display, if crossover { "X-OVER" } else { "BOTH" }, p.split.on.value(), "X-OVER: lows to path A, highs to path B, so clean lows and effects on the highs. BOTH: each path gets the whole bass. Click to switch") {
            set(setter, &p.split.crossover, !crossover);
        }
        }
        Kind::Nam => {
        let display = pedal(ui, setter, r, &Pedal { number, name: "NAM AMP", color: NAM, on: &p.nam.on, hover: "Plays a Neural Amp Modeler capture of a bass amp or preamp" });
        knobs(ui, setter, r, NAM, &[
            Knob::new(&p.nam.input, "INPUT", "The level into the capture: more drives it harder", p.nam.input.preview_normalized(0.0)),
            Knob::new(&p.nam.output, "OUTPUT", "The level out of the capture", p.nam.output.preview_normalized(0.0)).short("OUT"),
            Knob::new(&p.nam.crossover, "XOVER", "Where the clean bass stops: the lows below it skip the capture, like a DI beside the amp", p.nam.crossover.preview_normalized(0.0)).short("XO"),
        ]);
        nam_display(ui, display, p, files);
        let normalize = p.nam.normalize.value();
        if footer_switch(ui, display, if normalize { "NORM" } else { "RAW" }, p.nam.on.value(), "NORM brings every capture to the same loudness, from its file. RAW plays it as captured. Click to switch") {
            set(setter, &p.nam.normalize, !normalize);
        }
        }
        Kind::Crush => {
        let display = pedal(ui, setter, r, &Pedal { number, name: "BITCRUSHER", color: CRUSH, on: &p.bitcrusher.on, hover: "Crushes the bass to fewer bits and a lower rate: grit and aliasing, with clean lows kept under it" });
        knobs(ui, setter, r, CRUSH, &[
            Knob::new(&p.bitcrusher.bits, "BITS", "Bit depth: fewer bits give a coarser, grittier sound", 0.0),
            Knob::new(&p.bitcrusher.rate, "RATE", "How often the sound is held: lower is harsher and more aliased", 0.0),
            Knob::new(&p.bitcrusher.lows, "LOWS", "Clean bass under the crush, below about 200 Hz, so the fundamental stays solid", 0.0),
            Knob::new(&p.bitcrusher.mix, "MIX", "The crushed bass against the dry bass", 0.0),
            Knob::new(&p.bitcrusher.level, "LEVEL", "The level of the crushed bass", p.bitcrusher.level.preview_normalized(0.0)),
        ]);
        crush_display(ui, display, p);
        let alias = p.bitcrusher.alias.value();
        if footer_switch(ui, display, if alias { "AA 8TH" } else { "AA 4TH" }, p.bitcrusher.on.value(), "The anti-alias before the held samples. 8TH cuts the alias harder, about 40 dB more, and darkens the top above about 2.7 kHz. 4TH is the crusher's own. Click to switch") {
            set(setter, &p.bitcrusher.alias, !alias);
        }
        }
        Kind::Pitch => {
        let display = pedal(ui, setter, r, &Pedal { number, name: "PITCH SHIFTER", color: PITCH, on: &p.pitch.on, hover: "Shifts the bass up or down by up to an octave, following the note: +12 an octave up, +7 a fifth, -2 drop tuning" });
        knobs(ui, setter, r, PITCH, &[
            Knob::new(&p.pitch.semitones, "SHIFT", "The shift in semitones: +12 an octave up, +7 a fifth, -2 drop tuning", p.pitch.semitones.preview_normalized(0.0)),
            Knob::new(&p.pitch.mix, "MIX", "The shifted bass against the dry bass", p.pitch.mix.preview_normalized(0.0)),
            Knob::new(&p.pitch.level, "LEVEL", "The level of the shifted bass", p.pitch.level.preview_normalized(0.0)),
        ]);
        pitch_display(ui, display, p);
        }
        Kind::Multiband => {
        let display = pedal(ui, setter, r, &Pedal { number, name: "MULTIBAND", color: MULTIBAND, on: &p.multiband.on, hover: "Splits the bass at 150 Hz and compresses the lows and the top on their own detectors, so a slap doesn't pump the lows" });
        knobs(ui, setter, r, MULTIBAND, &[
            Knob::new(&p.multiband.amount, "COMP", "How far over the threshold the bass goes. At 0 the pedal is a bypass", p.multiband.amount.preview_normalized(6.0)),
            Knob::new(&p.multiband.balance, "BALANCE", "Lows against highs: right squashes the top harder, left the lows", p.multiband.balance.preview_normalized(0.0)).short("BAL"),
            Knob::new(&p.multiband.blend, "BLEND", "How much compressed sound is mixed with the note. 100% is full compression", p.multiband.blend.preview_normalized(1.0)).short("BLND"),
            Knob::new(&p.multiband.output, "OUTPUT", "The level out of the pedal, to make up what the compression takes off", p.multiband.output.preview_normalized(6.0)).short("OUT"),
        ]);
        multiband_display(ui, display, p, shared);
        }
        Kind::Di => {
        let display = pedal(ui, setter, r, &Pedal { number, name: "DI PREAMP", color: DI, on: &p.di.on, hover: "A bass DI preamp: a clipper in Valve or Tight voicing, with a clean blend that keeps the bass untouched" });
        // Level, blend and drive along the top, as on the Amp Drive; the four tone bands sit in
        // the display, over their curve, so no knob gets less than a readable width.
        knobs(ui, setter, r, DI, &[
            Knob::new(&p.di.level, "LEVEL", "The output level of the preamp", p.di.level.preview_normalized(0.0)),
            Knob::new(&p.di.blend, "BLEND", "The clean bass mixed back in, so the fundamental stays solid", 0.0).short("BLND"),
            Knob::new(&p.di.drive, "DRIVE", "How hard the preamp is pushed into its clipper", 0.0).short("DRV"),
        ]);
        di_panel(ui, setter, display, p);
        }
        Kind::Cab => {
        let display = pedal(ui, setter, r, &Pedal { number, name: "CAB IR", color: CAB, on: &p.cab.on, hover: "Plays a speaker cabinet from an impulse response (.wav)" });
        knobs(ui, setter, r, CAB, &[
            Knob::new(&p.cab.mix, "MIX", "The cabinet against the direct bass: blend in a DI for the low end", 0.0),
            Knob::new(&p.cab.low_cut, "LOW CUT", "Takes out rumble below this", 0.0).short("LOW"),
            Knob::new(&p.cab.high_cut, "HIGH CUT", "Takes out fizz above this", 0.0).short("HIGH"),
            Knob::new(&p.cab.level, "LEVEL", "The level of the cabinet", p.cab.level.preview_normalized(0.0)),
        ]);
        cab_display(ui, display, p, files);
        cab_selectors(ui, setter, display, p);
        }
        Kind::Merge => {
        let display = pedal(ui, setter, r, &Pedal { number, name: "MERGE", color: MERGE, on: &p.merge.on, hover: "Joins the two paths back into one: a level and a pan for each, and a phase flip for B" });
        knobs(ui, setter, r, MERGE, &[
            Knob::new(&p.merge.level_a, "LEVEL A", "The level of path A", 0.0).short("A"),
            Knob::new(&p.merge.level_b, "LEVEL B", "The level of path B", 0.0).short("B"),
            Knob::new(&p.merge.pan_a, "PAN A", "Where path A sits: left, centre or right", 0.5).short("PAN A"),
            Knob::new(&p.merge.pan_b, "PAN B", "Where path B sits: left, centre or right", 0.5).short("PAN B"),
        ]);
        let flip = p.merge.flip_b.value();
        if footer_switch(ui, display, if flip { "FLIP" } else { "NORM" }, p.merge.on.value(), "FLIP inverts path B's phase. With the crossover on, it makes a notch at the crossover (about 120 Hz, nearly silent there) and thins the bass around it. Click to switch") {
            set(setter, &p.merge.flip_b, !flip);
        }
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
    auto: Option<&BoolParam>,
    toggles: &[(&BoolParam, &str, &str)],
) {
    let painter = ui.painter();
    painter.rect_filled(rect, 10.0, BODY);
    painter.rect_stroke(rect, 10.0, Stroke::new(1.0, GRID), StrokeKind::Inside);
    painter.text(Pos2::new(rect.center().x, rect.top() + 12.0), Align2::CENTER_TOP, title, FontId::proportional(13.0), TEXT);

    let knob_area = Rect::from_min_size(Pos2::new(rect.left(), rect.top() + 34.0), Vec2::new(rect.width(), 84.0));
    knob(ui, setter, param, "LEVEL", hover, Color32::from_gray(215), param.preview_normalized(0.0), 40.0, knob_area);

    // Auto gain's switch, with the gain it's applying (ADR 0022).
    let mut meters_top = knob_area.bottom() + 16.0;
    if let Some(auto) = auto {
        let on = auto.value();
        let button = Rect::from_center_size(Pos2::new(rect.center().x, knob_area.bottom() + 8.0), Vec2::new(rect.width() - 16.0, 20.0));
        let db = shared.auto_gain_db.load(Ordering::Relaxed);
        let label = if on { format!("AUTO {db:+.1}") } else { "AUTO".to_owned() };
        let text = egui::RichText::new(label).size(10.0).color(if on { Color32::BLACK } else { LABEL });
        let fill = if on { LEVEL } else { Color32::from_gray(40) };
        if ui
            .put(button, egui::Button::new(text).fill(fill).stroke(Stroke::new(1.0, GRID)).wrap_mode(egui::TextWrapMode::Extend))
            .on_hover_text("Auto gain: keeps the board as loud as the bass going into it, so switching pedals changes the tone, not the volume. It follows slowly and holds while you're not playing")
            .clicked()
        {
            set(setter, auto, !on);
        }
        meters_top = button.bottom() + 14.0;
    }

    // The listening tools (ADR 0064, ADR 0065) fold into one TOOLS button under auto gain: they're
    // set once for the room or the headphones, not played. The button lights, with how many are
    // on, whenever one is, so a tool that changes the sound is never out of sight.
    let mut cursor = meters_top - 10.0;
    if !toggles.is_empty() {
        let lit = toggles.iter().filter(|(param, _, _)| param.value()).count();
        let button = Rect::from_min_size(Pos2::new(rect.left() + 8.0, cursor), Vec2::new(rect.width() - 16.0, 18.0));
        let id = ui.scope_id().with("output-tools");
        let mut open = ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
        let text = if lit == 0 { "TOOLS".to_owned() } else { format!("TOOLS {lit}") };
        let text = egui::RichText::new(text).size(9.0).color(if lit > 0 { Color32::BLACK } else { LABEL });
        let fill = if lit > 0 { LEVEL } else { Color32::from_gray(40) };
        let names: Vec<&str> = toggles.iter().filter(|(param, _, _)| param.value()).map(|(_, label, _)| *label).collect();
        let hover = if names.is_empty() {
            "Listening tools: rumble filter, mono lows, small speaker and headphones. All off".to_owned()
        } else {
            format!("Listening tools on: {}", names.join(", "))
        };
        let response = ui.put(button, egui::Button::new(text).fill(fill).stroke(Stroke::new(1.0, GRID)).wrap_mode(egui::TextWrapMode::Extend)).on_hover_text(hover);
        if response.clicked() {
            open = !open;
        }
        if open {
            // The menu opens to the left of the column, over the board.
            let area = egui::Area::new(id.with("menu"))
                .order(egui::Order::Foreground)
                .fixed_pos(Pos2::new(rect.left() - 6.0, button.top()))
                .pivot(Align2::RIGHT_TOP)
                .constrain_to(ui.ctx().content_rect().shrink(6.0))
                .show(ui.ctx(), |ui| {
                    egui::Frame::popup(ui.style()).fill(Color32::from_rgb(30, 32, 38)).stroke(Stroke::new(1.0, GRID)).show(ui, |ui| {
                        ui.set_width(260.0);
                        ui.label(egui::RichText::new("LISTENING TOOLS").size(11.0).color(LABEL));
                        ui.add_space(2.0);
                        for (param, label, hover) in toggles {
                            let mut on = param.value();
                            if ui.checkbox(&mut on, egui::RichText::new(*label).size(11.0).color(TEXT)).changed() {
                                set(setter, *param, on);
                            }
                            ui.label(egui::RichText::new(*hover).size(10.0).color(DIM));
                            ui.add_space(4.0);
                        }
                    });
                });
            let outside = ui.input(|i| i.pointer.any_click())
                && ui.input(|i| i.pointer.interact_pos()).is_some_and(|pos| !area.response.rect.contains(pos) && !button.contains(pos));
            if outside || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                open = false;
            }
        }
        ui.data_mut(|d| d.insert_temp(id, open));
        cursor = button.bottom() + 4.0;
    }
    meters_top = cursor + 10.0;

    // Meters, with a dB scale.
    let channels = shared.channels.load(Ordering::Relaxed).clamp(1, 2);
    let bars = Rect::from_min_max(Pos2::new(rect.center().x - 4.0, meters_top), Pos2::new(rect.center().x + 22.0, rect.bottom() - 34.0));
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
    painter.circle_filled(badge, 9.0, if on { color } else { OFF_BADGE });
    painter.text(badge, Align2::CENTER_CENTER, pedal.number.to_string(), FontId::proportional(11.0), if on { Color32::BLACK } else { LABEL });
    let name_size = (rect.width() / 12.5).clamp(11.5, 14.0);
    let name_rect = painter.text(badge + Vec2::new(16.0, 0.0), Align2::LEFT_CENTER, pedal.name, FontId::proportional(name_size), if on { TEXT } else { LABEL });
    // A small arrow after the name: clicking the name picks another effect (ADR 0018).
    let tip = Pos2::new(name_rect.right() + 8.0, name_rect.center().y + 2.0);
    painter.add(Path::convex_polygon(vec![tip + Vec2::new(-4.0, -3.0), tip + Vec2::new(4.0, -3.0), tip + Vec2::new(0.0, 2.0)], LABEL, Stroke::NONE));
    let led = rect.right_top() + Vec2::new(-16.0, 18.0);
    if on {
        painter.circle_filled(led, 9.0, color.gamma_multiply(0.18));
        painter.circle_filled(led, 6.5, color.gamma_multiply(0.35));
    }
    painter.circle_filled(led, 4.5, if on { mix(color, Color32::WHITE, 0.35) } else { OFF_LIGHT });
    painter.circle_stroke(led, 5.0, Stroke::new(1.0, Color32::from_gray(20)));

    // The footswitch: a metal button that toggles the pedal.
    let chrome = Chrome::of(rect);
    let centre = chrome.switch_centre(rect);
    let k = chrome.switch_scale;
    let hit = Rect::from_center_size(centre, Vec2::splat(44.0 * k));
    let response = ui.interact(hit, ui.scope_id().with(pedal.name), Sense::click()).on_hover_text(format!(
        "{}. Click to turn it {}",
        pedal.hover,
        if on { "off" } else { "on" }
    ));
    // Space or Enter on a focused footswitch clicks it (egui), so it works from the keyboard too.
    let state = if on { "on" } else { "off" };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::CheckBox, true, format!("{} footswitch, {state}", pedal.name)));
    if response.clicked() {
        set(setter, pedal.on, !on);
    }
    let painter = ui.painter();
    let pressed = response.is_pointer_button_down_on();
    painter.circle_filled(centre, 20.0 * k, Color32::from_gray(28));
    painter.circle_filled(centre, 17.0 * k, Color32::from_gray(if response.hovered() { 175 } else { 150 }));
    painter.circle_filled(centre, if pressed { 11.0 * k } else { 13.0 * k }, Color32::from_gray(if pressed { 120 } else { 200 }));
    painter.circle_stroke(centre, 13.0 * k, Stroke::new(1.0, Color32::from_gray(110)));
    if response.has_focus() {
        focus_ring(painter, centre, 22.0 * k);
    }
    let label_color = if on { mix(color, Color32::WHITE, 0.5) } else { DIM };
    painter.text(Pos2::new(rect.left() + 14.0, centre.y), Align2::LEFT_CENTER, if on { "ON" } else { "OFF" }, FontId::proportional(11.0), label_color);

    // The display ends above the footswitch's top edge, leaving room for two rows of footer switches.
    Rect::from_min_max(Pos2::new(rect.left() + 10.0, rect.top() + chrome.display_top), Pos2::new(rect.right() - 10.0, rect.bottom() - chrome.footer_bottom))
}

/// Pedals in a row shorter than this pack their knobs, footer and footswitch tighter, so the
/// display keeps some height at the minimum size (900 x 600) and on a split board's pages.
const COMPACT_BELOW: f32 = 280.0;

/// Where a pedal's parts sit, from its top and its bottom.
struct Chrome {
    /// The knob row's top, its height, and the largest knob.
    knob_top: f32,
    knob_h: f32,
    knob_max: f32,
    /// Where the display starts, from the top.
    display_top: f32,
    /// Where the display ends, from the bottom, leaving room for the footer (two rows at most)
    /// above the footswitch.
    footer_bottom: f32,
    /// The footswitch's centre, from the bottom, and its size against the full one.
    switch_up: f32,
    switch_scale: f32,
}

impl Chrome {
    fn of(pedal: Rect) -> Self {
        if pedal.height() < COMPACT_BELOW {
            Chrome { knob_top: 34.0, knob_h: 62.0, knob_max: 28.0, display_top: 98.0, footer_bottom: 86.0, switch_up: 24.0, switch_scale: 0.85 }
        } else {
            Chrome { knob_top: 38.0, knob_h: 80.0, knob_max: 40.0, display_top: 120.0, footer_bottom: 100.0, switch_up: 30.0, switch_scale: 1.0 }
        }
    }

    fn switch_centre(&self, pedal: Rect) -> Pos2 {
        Pos2::new(pedal.center().x, pedal.bottom() - self.switch_up)
    }
}
/// The footer's first row sits this far under the display, and each switch is 18 pixels high.
const FOOTER_TOP: f32 = 4.0;
const FOOTER_ROW_GAP: f32 = 2.0;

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
    let chrome = Chrome::of(rect);
    let width = (rect.width() - 12.0) / row.len() as f32;
    let size = (width - 10.0).clamp(24.0, chrome.knob_max);
    for (i, k) in row.iter().enumerate() {
        let area = Rect::from_min_size(Pos2::new(rect.left() + 6.0 + i as f32 * width, rect.top() + chrome.knob_top), Vec2::new(width, chrome.knob_h));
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

    // Ten lights, lit from 1 dB up to 20 dB of reduction: green, then amber, then red. A short
    // display (a split board's page at the minimum size) drops their numbers.
    const STEPS: [f32; 10] = [1.0, 2.0, 3.0, 4.0, 5.0, 7.0, 10.0, 13.0, 16.0, 20.0];
    let short = rect.height() < 44.0;
    let ladder = if short {
        Rect::from_min_max(Pos2::new(rect.left() + 8.0, rect.bottom() - 12.0), Pos2::new(rect.right() - 8.0, rect.bottom() - 4.0))
    } else {
        Rect::from_min_max(Pos2::new(rect.left() + 8.0, rect.bottom() - 22.0), Pos2::new(rect.right() - 8.0, rect.bottom() - 6.0))
    };
    let step_w = ladder.width() / STEPS.len() as f32;
    for (i, &db) in STEPS.iter().enumerate() {
        let centre = Pos2::new(ladder.left() + step_w * (i as f32 + 0.5), ladder.top() + 4.0);
        let lit_color = if db <= 5.0 { LEVEL } else if db <= 10.0 { WARM } else { HOT };
        let lit = on && reduction >= db;
        if lit {
            painter.circle_filled(centre, 5.5, lit_color.gamma_multiply(0.25));
        }
        painter.circle_filled(centre, 3.2, if lit { lit_color } else { mix(lit_color, SCREEN, 0.8) });
        if !short && matches!(i, 0 | 2 | 4 | 6 | 9) {
            painter.text(Pos2::new(centre.x, ladder.bottom() + 1.0), Align2::CENTER_BOTTOM, format!("-{db:.0}"), FontId::proportional(8.0), DIM);
        }
    }

    // The static curve, input -48..0 dB across (before the Input gain), output the same up.
    let plot = Rect::from_min_max(Pos2::new(rect.left() + 8.0, rect.top() + 20.0), Pos2::new(rect.right() - 8.0, ladder.top() - 6.0));
    if plot.height() < 12.0 {
        return;
    }
    let (input, ratio) = (p.comp.input.value(), p.comp.ratio.value().ratio());
    // The detector reads COMP_RMS_CAL_DB above the level, so the curve shifts with it.
    let cal = COMP_RMS_CAL_DB;
    let to_pos = |level: f32, out: f32| {
        Pos2::new(plot.left() + (level + 48.0) / 48.0 * plot.width(), plot.bottom() - ((out + 48.0) / 48.0).clamp(0.0, 1.0) * plot.height())
    };
    painter.line_segment([to_pos(-48.0, -48.0), to_pos(0.0, 0.0)], Stroke::new(1.0, GRID));
    // Output without the Output knob, so the curve shows the squeeze only.
    let curve: Vec<Pos2> = (0..=96)
        .map(|i| {
            let level = -48.0 + i as f32 * 0.5;
            to_pos(level, level + comp_gain_db(level + input + cal, ratio))
        })
        .collect();
    painter.add(Path::line(curve, Stroke::new(2.0, color)));
    // Where the threshold falls for this Input setting.
    let knee = COMP_THRESHOLD_DB - input - cal;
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
/// The DI preamp's panel: the tone curve faint behind the knobs, with the Valve/Tight and 500/800 Hz
/// switches along the top.
fn di_panel(ui: &mut egui::Ui, setter: &ParamSetter, rect: Rect, p: &BassPedalboardParams) {
    let on = p.di.on.value();
    let (painter, color) = screen(ui, rect, DI, on);
    let s = p.settings().di;
    let stack = crate::effects::di_tone_stack(DISPLAY_RATE, &s);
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

    // The clipper, the mid frequency and the low cut, in a row along the top.
    let third = (rect.width() - 16.0) / 3.0;
    let switches = [
        (&p.di.valve, if s.valve { "VALVE" } else { "TIGHT" }, "Valve: an asymmetric clipper with even harmonics, warmer. Tight: a symmetric clipper, harder. Click to switch"),
        (&p.di.mid_high, if s.mid_high { "MID 800" } else { "MID 500" }, "Moves the Mid knob between 500 Hz (body) and 800 Hz (punch). Click to switch"),
    ];
    let slot = |i: usize| Rect::from_min_size(Pos2::new(rect.left() + 4.0 + i as f32 * (third + 4.0), rect.top() + 4.0), Vec2::new(third, 16.0));
    let switch_label = |text: &str| egui::RichText::new(text).size(9.0).color(if on { TEXT } else { LABEL });
    // Three to a row in a 140-pixel pedal: less padding, and never on two lines.
    let padding = std::mem::replace(&mut ui.spacing_mut().button_padding, Vec2::new(2.0, 1.0));
    for (i, (param, text, hover)) in switches.into_iter().enumerate() {
        if ui.put(slot(i), egui::Button::new(switch_label(text)).fill(Color32::from_gray(34)).wrap_mode(egui::TextWrapMode::Extend)).on_hover_text(hover).clicked() {
            set(setter, param, !param.value());
        }
    }
    let low_cut = p.di.low_cut.value();
    let (cut_text, next) = match low_cut {
        DiLowCutParam::Off => ("CUT OFF", DiLowCutParam::Hz90),
        DiLowCutParam::Hz90 => ("CUT 90", DiLowCutParam::Hz120),
        DiLowCutParam::Hz120 => ("CUT 120", DiLowCutParam::Hz160),
        DiLowCutParam::Hz160 => ("CUT 160", DiLowCutParam::Off),
    };
    if ui
        .put(slot(2), egui::Button::new(switch_label(cut_text)).fill(Color32::from_gray(34)).wrap_mode(egui::TextWrapMode::Extend))
        .on_hover_text("The high-pass before the clipper, so less bass drives it. Off, 90, 120 or 160 Hz. Click to step")
        .clicked()
    {
        set(setter, &p.di.low_cut, next);
    }
    ui.spacing_mut().button_padding = padding;

    // Grunt, Mid, Attack and Presence, as big as the room allows, with short names when narrow.
    let row = Rect::from_min_max(Pos2::new(rect.left(), rect.top() + 24.0), rect.max);
    let width = row.width() / 4.0;
    let size = (row.height() - 34.0).clamp(20.0, 34.0);
    let narrow = width < 56.0;
    let bands = [
        (&p.di.grunt, if narrow { "GRNT" } else { "GRUNT" }, "Low shelf at 100 Hz: the body under the note"),
        (&p.di.mid, "MID", "Mid peak, at 500 Hz or 800 Hz with the switch above, for a bass to cut through a mix"),
        (&p.di.attack, if narrow { "ATK" } else { "ATTACK" }, "Peak at 1.8 kHz: pick attack and definition"),
        (&p.di.presence, if narrow { "PRES" } else { "PRESENCE" }, "High shelf at 3 kHz: air and top end"),
    ];
    for (i, (param, label, hover)) in bands.into_iter().enumerate() {
        let area = Rect::from_min_size(Pos2::new(row.left() + i as f32 * width, row.top()), Vec2::new(width, row.height()));
        knob(ui, setter, param, label, hover, DI, param.preview_normalized(0.0), size, area);
    }
}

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
            // The analog prototype of the engine's state-variable filter, with the dry level
            // beside it. The band-pass adds the clean low (a 120 Hz low-pass, ADR 0031).
            let (re, im) = (1.0 - r * r, r / q);
            let den = re * re + im * im;
            // j·(r/q) / (1 - r² + j·r/q), with the peak at unity, and the clean low beside it.
            let r2 = f / FILTER_CLEAN_LOW_HZ;
            let (lre, lim) = (1.0 - r2 * r2, std::f32::consts::SQRT_2 * r2);
            let d2 = lre * lre + lim * lim;
            let (wet_re, wet_im) = (im * im / den + FILTER_CLEAN_LOW_LEVEL * lre / d2, im * re / den - FILTER_CLEAN_LOW_LEVEL * lim / d2);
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

/// A small two-way switch in a pedal's footer/// A small two-way switch in a pedal's footer, opposite its ON/OFF label, under `display`.
/// Returns true when clicked.
/// Several footer switches in a row under the display, right-aligned. Returns the one clicked, if any.
fn footer_row(ui: &mut egui::Ui, display: Rect, items: &[(&str, bool, &str)], on: bool) -> Option<usize> {
    // Fill the rows left to right; a switch that wouldn't fit the display's width starts the second row.
    let mut rows: Vec<Vec<usize>> = vec![Vec::new()];
    let mut used = 0.0f32;
    for (i, (text, _, _)) in items.iter().enumerate() {
        let width = footer_width(text);
        let empty = rows.last().is_none_or(|row| row.is_empty());
        if empty || used + 4.0 + width <= display.width() {
            used += if empty { width } else { 4.0 + width };
            if let Some(row) = rows.last_mut() {
                row.push(i);
            }
        } else {
            rows.push(vec![i]);
            used = width;
        }
    }
    let mut clicked = None;
    for (r, row) in rows.iter().enumerate() {
        let y = display.bottom() + FOOTER_TOP + r as f32 * (18.0 + FOOTER_ROW_GAP);
        let mut right = display.right();
        for &i in row.iter().rev() {
            let (text, value, hover) = items[i];
            let width = footer_width(text);
            let button = Rect::from_min_size(Pos2::new(right - width, y), Vec2::new(width, 18.0));
            let color = if on && value { TEXT } else { LABEL };
            let label = egui::RichText::new(text).size(10.0).color(color);
            if ui.put(button, egui::Button::new(label).fill(Color32::from_gray(40))).on_hover_text(hover).clicked() {
                clicked = Some(i);
            }
            right = button.left() - 4.0;
        }
    }
    clicked
}

fn footer_switch(ui: &mut egui::Ui, display: Rect, text: &str, on: bool, hover: &str) -> bool {
    footer_switch_at(ui, display, true, text, on, hover)
}

fn footer_switch_at(ui: &mut egui::Ui, display: Rect, right: bool, text: &str, on: bool, hover: &str) -> bool {
    // 42 pixels is enough for the usual words; a longer one (X-OVER) gets the room it needs.
    let width = footer_width(text);
    let x = if right { display.right() - width } else { display.left() };
    let button = Rect::from_min_size(Pos2::new(x, display.bottom() + FOOTER_TOP), Vec2::new(width, 18.0));
    let text = egui::RichText::new(text).size(10.0).color(if on { TEXT } else { LABEL });
    ui.put(button, egui::Button::new(text).fill(Color32::from_gray(40))).on_hover_text(hover).clicked()
}

/// The width of a footer switch for its words: 42 pixels is enough for the usual ones.
fn footer_width(text: &str) -> f32 {
    (text.chars().count() as f32 * 7.0 + 18.0).max(42.0)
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

/// Whether the delay shows its second knob row, flipped by a click on the echoes' screen.
fn delay_more_toggle(ui: &mut egui::Ui, display: Rect) -> bool {
    let id = ui.scope_id().with("delay_more");
    let more = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false);
    if ui.interact(display, id, Sense::click()).on_hover_text("Click to switch between the time and repeats, and the wobble, modulation and ducking").clicked() {
        ui.data_mut(|d| d.insert_temp(id, !more));
        return !more;
    }
    more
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
    let chrome = Chrome::of(pedal);
    let switch_top = chrome.switch_up + 20.0 * chrome.switch_scale;
    let panel = Rect::from_min_max(Pos2::new(pedal.left() + 10.0, pedal.top() + 36.0), Pos2::new(pedal.right() - 10.0, pedal.bottom() - switch_top - 10.0));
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

    // The summed response the engine runs: the pre-warped band gains (ADR 0043), so the curve
    // passes over each slider at that band's frequency.
    let sliders = p.eq.bands().map(|b| b.value());
    let gains = eq_prewarp(DISPLAY_RATE, &sliders);
    let bands: [Coeffs; EQ_BANDS] = std::array::from_fn(|i| eq_band(DISPLAY_RATE, i, gains[i]));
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

    const NAMES: [&str; EQ_BANDS] = ["40", "100", "250", "630", "1.6k", "4k", "10k"];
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
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, format!("{hover}: {param}")));
    if response.has_focus() {
        let step = key_step(ui);
        if step != 0.0 {
            // Up raises the value, which is the same way the drag goes.
            setter.begin_set_parameter(param);
            setter.set_parameter_normalized(param, (param.unmodulated_normalized_value() + step).clamp(0.0, 1.0));
            setter.end_set_parameter(param);
        }
    }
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
    if response.has_focus() {
        painter.rect_stroke(cap.expand(2.0), 5.0, Stroke::new(2.0, LABEL), StrokeKind::Outside);
    }
    painter.line_segment([Pos2::new(cap.left() + 2.0, y), Pos2::new(cap.right() - 2.0, y)], Stroke::new(1.5, Color32::from_gray(70)));
    if !always_show_value && !active {
        return;
    }
    let text = if value.abs() >= 10.0 { format!("{value:+.0}") } else if value == 0.0 { "0".to_owned() } else { format!("{value:+.1}") };
    painter.text(Pos2::new(x, column.bottom() + 6.0), Align2::CENTER_TOP, text, FontId::proportional(9.0), if value == 0.0 { DIM } else { LABEL });
}

/// The note names, from C.
const NOTE_NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/// The nearest note to `hz` (A4 = 440 Hz), its octave, and how far off it is in cents.
fn note_of(hz: f32) -> (&'static str, i32, f32) {
    note_at(hz, 440.0)
}

/// The note nearest `hz` against an A4 of `reference` Hz, its octave, and how far off it is in
/// cents.
fn note_at(hz: f32, reference: f32) -> (&'static str, i32, f32) {
    let midi = 69.0 + 12.0 * (hz / reference).log2();
    let nearest = midi.round();
    let n = nearest as i32;
    (NOTE_NAMES[n.rem_euclid(12) as usize], n.div_euclid(12) - 1, (midi - nearest) * 100.0)
}

/// A slot with no effect: a board saved with the Tuner pedal in a slot, from before the tuner
/// was built into the input (ADR 0026). Its name opens the effect list like any pedal's.
fn empty_slot(ui: &egui::Ui, rect: Rect, number: usize) {
    let painter = ui.painter();
    painter.rect_filled(rect, 12.0, Color32::from_rgb(24, 26, 31));
    painter.rect_stroke(rect, 12.0, Stroke::new(1.0, GRID), StrokeKind::Inside);
    let badge = rect.left_top() + Vec2::new(20.0, 18.0);
    painter.circle_filled(badge, 9.0, Color32::from_gray(50));
    painter.text(badge, Align2::CENTER_CENTER, number.to_string(), FontId::proportional(11.0), LABEL);
    let name = painter.text(badge + Vec2::new(16.0, 0.0), Align2::LEFT_CENTER, "EMPTY SLOT", FontId::proportional(13.0), LABEL);
    let tip = Pos2::new(name.right() + 8.0, name.center().y + 2.0);
    painter.add(Path::convex_polygon(vec![tip + Vec2::new(-4.0, -3.0), tip + Vec2::new(4.0, -3.0), tip + Vec2::new(0.0, 2.0)], LABEL, Stroke::NONE));
    // A plus in a dashed ring, and the hint under it: the whole slot opens the list.
    let hovered = ui.rect_contains_pointer(rect);
    let ink = if hovered { TEXT } else { LABEL };
    let centre = rect.center() - Vec2::new(0.0, 12.0);
    let dashes = 24;
    for i in (0..dashes).step_by(2) {
        let a = |k: usize| k as f32 / dashes as f32 * std::f32::consts::TAU;
        let at = |t: f32| centre + Vec2::angled(t) * 20.0;
        painter.line_segment([at(a(i)), at(a(i + 1))], Stroke::new(1.5, ink));
    }
    painter.line_segment([centre - Vec2::new(8.0, 0.0), centre + Vec2::new(8.0, 0.0)], Stroke::new(2.0, ink));
    painter.line_segment([centre - Vec2::new(0.0, 8.0), centre + Vec2::new(0.0, 8.0)], Stroke::new(2.0, ink));
    painter.text(centre + Vec2::new(0.0, 34.0), Align2::CENTER_CENTER, "Click to choose an effect", FontId::proportional(11.0), if hovered { LABEL } else { DIM });
}

/// The Input column (ADR 0026, ADR 0049, ADR 0068): the built-in tuner first in the chain, which
/// hears the bass before any pedal, then TUNE and MUTE, the A4 reference, and the input meter with
/// the LEVEL knob beside it. The meter and knob match the Output column's, so the two read as a pair.
fn input_column(ui: &mut egui::Ui, setter: &ParamSetter, rect: Rect, p: &BassPedalboardParams, meters: &Meters, shared: &Shared, jack_y: f32) {
    // Laid out like the Output column, so the two read as a pair: LEVEL on top, then the tuner
    // (screen, TUNE and MUTE, the A4 reference), then the meters to the bottom.
    let painter = ui.painter().clone();
    painter.rect_filled(rect, 10.0, BODY);
    painter.rect_stroke(rect, 10.0, Stroke::new(1.0, GRID), StrokeKind::Inside);
    painter.text(Pos2::new(rect.center().x, rect.top() + 12.0), Align2::CENTER_TOP, "INPUT", FontId::proportional(13.0), TEXT);

    let knob_area = Rect::from_min_size(Pos2::new(rect.left(), rect.top() + 34.0), Vec2::new(rect.width(), 84.0));
    knob(
        ui,
        setter,
        &p.input,
        "LEVEL",
        "Level into the first pedal. Raise it for a quiet passive bass, lower it for a hot active one. Nominal: a bass DI that peaks near -12 dBFS",
        Color32::from_gray(215),
        p.input.preview_normalized(0.0),
        40.0,
        knob_area,
    );

    // The tuner's screen: the note and its octave, the stretch-fit cents, and a needle for -50
    // to +50 cents (ADR 0026, ADR 0049).
    let on = p.tuner.on.value();
    let screen = Rect::from_min_size(Pos2::new(rect.left() + 8.0, knob_area.bottom() + 6.0), Vec2::new(rect.width() - 16.0, 70.0));
    painter.rect_filled(screen, 6.0, SCREEN);
    if on {
        painter.rect_stroke(screen, 6.0, Stroke::new(1.0, TUNER.gamma_multiply(0.6)), StrokeKind::Inside);
    }
    let hz = if on { shared.tuner_hz.load(Ordering::Relaxed) } else { 0.0 };
    let fit_hz = if on { shared.tuner_fit_hz.load(Ordering::Relaxed) } else { 0.0 };
    let reference = shared.tuner_reference_hz.load(Ordering::Relaxed).max(1.0);
    // The last note held, so the screen doesn't go blank between notes (shown dimmed).
    let memory = ui.scope_id().with("tuner-last");
    let last: Option<(&'static str, i32)> = ui.data(|d| d.get_temp(memory));
    let center = screen.center().x;
    let note_y = screen.top() + 24.0;
    let bar = Rect::from_min_max(Pos2::new(screen.left() + 8.0, screen.bottom() - 13.0), Pos2::new(screen.right() - 8.0, screen.bottom() - 8.0));
    painter.rect_filled(bar, 2.0, Color32::from_gray(if hz > 0.0 { 30 } else { 24 }));
    painter.line_segment([Pos2::new(bar.center().x, bar.top() - 3.0), Pos2::new(bar.center().x, bar.bottom() + 3.0)], Stroke::new(1.0, DIM));
    if hz > 0.0 {
        // The needle is the fast reading (ADR 0026); the number is the stretch fit's, once the
        // note has held for 0.4 s (ADR 0049).
        let needle = note_at(hz, reference);
        let fit = (fit_hz > 0.0).then(|| note_at(fit_hz, reference));
        let (name, octave) = fit.map_or((needle.0, needle.1), |(n, o, _)| (n, o));
        ui.data_mut(|d| d.insert_temp(memory, (name, octave)));
        let shown = fit.map_or(needle.2, |(_, _, c)| c);
        let color = tune_color(shown);
        painter.text(Pos2::new(center - 4.0, note_y), Align2::CENTER_CENTER, name, FontId::proportional(28.0), color);
        painter.text(Pos2::new(center + 12.0, note_y - 6.0), Align2::LEFT_CENTER, octave.to_string(), FontId::proportional(11.0), LABEL);
        let (text, text_color) = match fit {
            Some((_, _, c)) => (format!("{c:+.1} cents"), color),
            None => ("--".to_owned(), LABEL),
        };
        painter.text(Pos2::new(center, screen.top() + 46.0), Align2::CENTER_CENTER, text, FontId::proportional(10.0), text_color);
        let x = bar.center().x + (needle.2 / 50.0).clamp(-1.0, 1.0) * bar.width() / 2.0;
        painter.line_segment([Pos2::new(x, bar.top() - 4.0), Pos2::new(x, bar.bottom() + 4.0)], Stroke::new(3.0, tune_color(needle.2)));
    } else {
        let (name, octave) = last.map_or(("--", String::new()), |(n, o)| (n, o.to_string()));
        painter.text(Pos2::new(center - 4.0, note_y), Align2::CENTER_CENTER, name, FontId::proportional(28.0), DIM);
        painter.text(Pos2::new(center + 12.0, note_y - 6.0), Align2::LEFT_CENTER, octave, FontId::proportional(11.0), DIM);
        let hint = if on { "play a note" } else { "TUNER" };
        painter.text(Pos2::new(center, screen.top() + 46.0), Align2::CENTER_CENTER, hint, FontId::proportional(10.0), DIM);
    }
    let _ = ui.interact(screen, ui.scope_id().with("tuner-display"), Sense::hover()).on_hover_text(
        "The tuner, always first in the chain: it hears your bass before any pedal, down to a five-string's low B. The needle is -50 to +50 cents: green within half a cent, amber within 5, red past that",
    );

    // TUNE and MUTE: two switches styled like the Output column's AUTO, lit when on. The text
    // says ON as well, so the state isn't colour alone (ADR 0068).
    // Stacked: the column is too narrow for the two side by side once one says ON.
    let tune = Rect::from_min_size(Pos2::new(screen.left(), screen.bottom() + 6.0), Vec2::new(screen.width(), 20.0));
    let mute_rect = Rect::from_min_size(Pos2::new(screen.left(), tune.bottom() + 4.0), Vec2::new(screen.width(), 20.0));
    let switch = |ui: &mut egui::Ui, r: Rect, label: &str, lit: bool, color: Color32, hover: &str| {
        let text = egui::RichText::new(label).size(9.5).strong().color(if lit { Color32::BLACK } else { LABEL });
        ui.put(r, egui::Button::new(text).fill(if lit { color } else { Color32::from_gray(40) }).stroke(Stroke::new(1.0, GRID)).wrap_mode(egui::TextWrapMode::Extend))
            .on_hover_text(hover)
    };
    let response = switch(ui, tune, if on { "TUNE ON" } else { "TUNE" }, on, TUNER, "Turn the tuner on or off. It sits first in the chain, before any pedal");
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, "Tuner, TUNE"));
    if response.clicked() {
        set(setter, &p.tuner.on, !on);
    }
    let mute = p.tuner.mute.value();
    let response = switch(
        ui,
        mute_rect,
        if mute { "MUTE ON" } else { "MUTE" },
        mute,
        // Dimmed while the tuner is off, since it only mutes while tuning.
        if on { WARM } else { mix(Color32::from_gray(40), WARM, 0.45) },
        "Mute while tuning: silences the board while the tuner is on, as a tuner pedal does. Turn it off to let the bass through",
    );
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, mute, "Mute while tuning"));
    if response.clicked() {
        set(setter, &p.tuner.mute, !mute);
    }

    // The A4 reference (ADR 0049), 430 to 450 Hz: a setting, so small and plain, under the switches.
    let a4_row = Rect::from_min_size(Pos2::new(screen.left(), mute_rect.bottom() + 4.0), Vec2::new(screen.width(), 16.0));
    let mut a4 = p.tuner.reference.value();
    let response = ui
        .scope(|ui| {
            ui.style_mut().drag_value_text_style = egui::TextStyle::Small;
            ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
            ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::NONE;
            ui.put(
                a4_row,
                egui::DragValue::new(&mut a4)
                    .range(430.0..=450.0)
                    .speed(0.1)
                    .custom_formatter(|v, _| if v.fract().abs() < 0.05 { format!("A4 {v:.0} Hz") } else { format!("A4 {v:.1} Hz") })
                    .custom_parser(|s| s.trim().trim_start_matches("A4").trim_start_matches('=').trim().trim_end_matches("Hz").trim().parse::<f64>().ok()),
            )
        })
        .inner
        .on_hover_text("The reference pitch the tuner measures against, A4 in Hz: 440 by default. Drag, or double-click to type a value from 430 to 450");
    if response.changed() {
        set(setter, &p.tuner.reference, a4);
    }

    // The meters to the bottom, placed as the Output column's are: a dB scale, green, amber and
    // red, a peak-hold line, a clip light above, and the peak underneath.
    let channels = shared.channels.load(Ordering::Relaxed).clamp(1, 2);
    let bars = Rect::from_min_max(Pos2::new(rect.center().x - 4.0, a4_row.bottom() + 22.0), Pos2::new(rect.center().x + 22.0, rect.bottom() - 34.0));
    let y_of = |db: f32| bars.bottom() - ((db - METER_MIN) / (METER_MAX - METER_MIN)).clamp(0.0, 1.0) * bars.height();
    for db in [0.0, -12.0, -24.0, -36.0, -48.0] {
        let y = y_of(db);
        painter.line_segment([Pos2::new(bars.left() - 6.0, y), Pos2::new(bars.left() - 2.0, y)], Stroke::new(1.0, DIM));
        painter.text(Pos2::new(bars.left() - 9.0, y), Align2::RIGHT_CENTER, format!("{db:.0}"), FontId::proportional(9.0), DIM);
    }
    let width = (bars.width() - 3.0 * (channels - 1) as f32) / channels as f32;
    for (c, &db) in meters.input[..channels].iter().enumerate() {
        let left = bars.left() + c as f32 * (width + 3.0);
        let bar = Rect::from_min_max(Pos2::new(left, bars.top()), Pos2::new(left + width, bars.bottom()));
        painter.rect_filled(bar, 2.0, SCREEN);
        for (from, to, color) in [(METER_MIN, -6.0, LEVEL), (-6.0, 0.0, WARM), (0.0, METER_MAX, HOT)] {
            if db > from {
                let top = y_of(db.min(to));
                painter.rect_filled(Rect::from_min_max(Pos2::new(bar.left(), top), Pos2::new(bar.right(), y_of(from))), 1.0, color);
            }
        }
        // The peak hold: a line that stays a moment at the loudest level, then falls.
        let hold = meters.input_hold[c];
        if hold > METER_MIN {
            let y = y_of(hold);
            painter.line_segment([Pos2::new(bar.left(), y), Pos2::new(bar.right(), y)], Stroke::new(2.0, TEXT));
        }
    }
    // The clip light, centred over the bars: lit near 0 dBFS, and for a moment after.
    let clip = Pos2::new(bars.center().x, bars.top() - 10.0);
    let lit = meters.clip_for > 0.0;
    painter.circle_filled(clip, 4.0, if lit { HOT } else { Color32::from_gray(55) });
    painter.circle_stroke(clip, 4.0, Stroke::new(1.0, Color32::from_gray(if lit { 240 } else { 95 })));
    painter.text(Pos2::new(clip.x - 8.0, clip.y), Align2::RIGHT_CENTER, "CLIP", FontId::proportional(8.0), if lit { HOT } else { DIM });
    let _ = ui.interact(Rect::from_center_size(clip, Vec2::splat(12.0)), ui.scope_id().with("clip-light"), Sense::hover()).on_hover_text(
        "Clip light: lights when the input nears 0 dBFS, the level where the signal distorts. Lower the input LEVEL if it lights",
    );
    let peak = meters.input[..channels].iter().copied().fold(FLOOR_DB, f32::max);
    let text = if peak <= METER_MIN { "-∞".to_owned() } else { format!("{peak:.1}") };
    painter.text(Pos2::new(bars.center().x, bars.bottom() + 8.0), Align2::CENTER_TOP, text, FontId::proportional(10.0), if peak > CLIP_DB { HOT } else { DIM });

    // The jack the cable plugs into.
    let jack = Pos2::new(rect.right(), jack_y);
    let painter = ui.painter();
    painter.circle_filled(jack, 9.0, Color32::from_gray(150));
    painter.circle_filled(jack, 6.0, Color32::from_gray(30));
}

/// The tuner's colour bands (ADR 0049): green within half a cent, amber within 5 cents, red past.
fn tune_color(cents: f32) -> Color32 {
    if cents.abs() <= 0.5 {
        LEVEL
    } else if cents.abs() <= 5.0 {
        WARM
    } else {
        HOT
    }
}


/// The synth's voice, picked by clicking the arrows either side, and the note it's following.
fn synth_display(ui: &mut egui::Ui, setter: &ParamSetter, rect: Rect, p: &BassPedalboardParams, shared: &Shared) {
    let on = p.synth.on.value();
    let (painter, color) = screen(ui, rect, SYNTH, on);
    caption(&painter, rect, "TYPE");
    let hz = shared.synth_hz.load(Ordering::Relaxed);
    if on && hz > 0.0 {
        let (name, octave, _) = note_of(hz);
        value_text(&painter, rect, format!("{name}{octave}"), color);
    }
    let voice = p.synth.voice.value();
    let count = SynthVoice::variants().len();
    let size = (rect.height() * 0.22).clamp(12.0, 20.0);
    painter.text(rect.center() + Vec2::new(0.0, 4.0), Align2::CENTER_CENTER, p.synth.voice.to_string().to_uppercase(), FontId::proportional(size), color);
    painter.text(
        rect.center() + Vec2::new(0.0, 6.0 + size),
        Align2::CENTER_TOP,
        format!("{} of {count}", voice as usize + 1),
        FontId::proportional(9.0),
        DIM,
    );
    // Arrows either side step through the types.
    for (dir, x) in [(-1i32, rect.left() + 14.0), (1, rect.right() - 14.0)] {
        let centre = Pos2::new(x, rect.center().y + 4.0);
        let hit = Rect::from_center_size(centre, Vec2::new(24.0, 36.0));
        let response = ui.interact(hit, ui.scope_id().with(("synth_type", dir)), Sense::click()).on_hover_text(if dir < 0 { "The previous type" } else { "The next type" });
        let c = if response.hovered() { TEXT } else { color };
        let d = dir as f32;
        painter.add(Path::convex_polygon(
            vec![centre + Vec2::new(5.0 * d, 0.0), centre + Vec2::new(-4.0 * d, -7.0), centre + Vec2::new(-4.0 * d, 7.0)],
            c,
            Stroke::NONE,
        ));
        if response.clicked() {
            let next = (voice as i32 + dir).rem_euclid(count as i32) as usize;
            set(setter, &p.synth.voice, SynthVoice::from_index(next));
        }
    }
}

/// The pitch shifter's interval, named for the usual ones (ADR 0057).
fn pitch_display(ui: &egui::Ui, rect: Rect, p: &BassPedalboardParams) {
    let (painter, color) = screen(ui, rect, PITCH, p.pitch.on.value());
    let semis = p.pitch.semitones.value();
    let name = match semis.round() as i32 {
        _ if (semis - semis.round()).abs() > 0.05 => format!("{semis:+.1} ST"),
        12 => "OCTAVE UP".to_string(),
        -12 => "OCTAVE DOWN".to_string(),
        7 => "FIFTH UP".to_string(),
        -2 => "DROP".to_string(),
        n => format!("{n:+} ST"),
    };
    caption(&painter, rect, "INTERVAL");
    value_text(&painter, rect, name, color);
}

/// The bitcrusher's held staircase for its bit depth and rate, drawn with the quantizer the
/// engine uses: one cycle of a sine, held and rounded to the bit depth.
/// The two bands' gain reduction at the end of the last block (ADR 0056), the low band first.
fn multiband_display(ui: &egui::Ui, rect: Rect, p: &BassPedalboardParams, shared: &Shared) {
    let on = p.multiband.on.value();
    let (painter, color) = screen(ui, rect, MULTIBAND, on);
    let [low, high] = [0, 1].map(|band| if on { shared.multiband_reduction_db[band].load(Ordering::Relaxed) } else { 0.0 });
    caption(&painter, rect, "REDUCTION");
    // A bar per band, 0 to 20 dB, with its value; one line of numbers when the display is short.
    if rect.height() < 46.0 {
        value_text(&painter, rect, format!("{low:.1} / {high:.1} dB"), color);
        return;
    }
    for (i, (name, db)) in [("LOW", low), ("HIGH", high)].into_iter().enumerate() {
        let y = rect.top() + 26.0 + i as f32 * 16.0;
        painter.text(Pos2::new(rect.left() + 6.0, y), Align2::LEFT_CENTER, name, FontId::proportional(9.0), LABEL);
        let bar = Rect::from_min_max(Pos2::new(rect.left() + 36.0, y - 3.0), Pos2::new(rect.right() - 46.0, y + 3.0));
        painter.rect_filled(bar, 2.0, Color32::from_gray(26));
        let fill = (db.abs() / 20.0).clamp(0.0, 1.0);
        painter.rect_filled(Rect::from_min_max(bar.min, Pos2::new(bar.left() + bar.width() * fill, bar.bottom())), 2.0, color);
        painter.text(Pos2::new(rect.right() - 6.0, y), Align2::RIGHT_CENTER, if db.abs() < 0.05 { "0.0 dB".to_owned() } else { format!("{:.1} dB", -db.abs()) }, FontId::proportional(9.5), color);
    }
}

fn crush_display(ui: &egui::Ui, rect: Rect, p: &BassPedalboardParams) {
    let (painter, color) = screen(ui, rect, CRUSH, p.bitcrusher.on.value());
    let bits = p.bitcrusher.bits.value();
    let rate = p.bitcrusher.rate.value();
    caption(&painter, rect, "STAIRS");
    value_text(&painter, rect, format!("{bits:.1} bit, {:.1} kHz", rate / 1_000.0), color);
    let plot = Rect::from_min_max(rect.min + Vec2::new(8.0, 22.0), rect.max - Vec2::new(8.0, 8.0));
    if plot.height() < 12.0 {
        return;
    }
    let to_pos = |x: f32, y: f32| Pos2::new(plot.left() + x * plot.width(), plot.center().y - y.clamp(-1.0, 1.0) * plot.height() * 0.5);
    // The held samples across one cycle: about one per 400 Hz of rate, at least three.
    let holds = (rate / 400.0).round().clamp(3.0, 56.0) as usize;
    let mut points = Vec::with_capacity(2 * holds);
    for k in 0..holds {
        let x0 = k as f32 / holds as f32;
        let x1 = (k + 1) as f32 / holds as f32;
        let level = quantize((0.9 * (TAU * x0).sin()) as f64, bits as f64, QuantizeMode::MidTread) as f32;
        points.push(to_pos(x0, level));
        points.push(to_pos(x1, level));
    }
    painter.line_segment([to_pos(0.0, 0.0), to_pos(1.0, 0.0)], Stroke::new(1.0, GRID));
    painter.add(Path::line(points, Stroke::new(2.0, color)));
}

/// The overdrive's clipping curve for its drive and voice, with the dry low band under it.
fn bass_od_display(ui: &egui::Ui, rect: Rect, p: &BassPedalboardParams) {
    let (painter, color) = screen(ui, rect, BASS_OD, p.overdrive.on.value());
    caption(&painter, rect, "CLIPPING");
    let gain = crate::pedals::drive_gain(p.overdrive.drive.value());
    let thin = p.overdrive.thin.value();
    value_text(&painter, rect, format!("x{gain:.0}"), color);
    let plot = Rect::from_center_size(rect.center() + Vec2::new(0.0, 8.0), Vec2::splat((rect.height() - 22.0).min(rect.width() - 16.0)));
    if plot.height() < 12.0 {
        return;
    }
    let to_pos = |x: f32, y: f32| Pos2::new(plot.center().x + x * plot.width() * 0.5, plot.center().y - y.clamp(-1.0, 1.0) * plot.height() * 0.5);
    painter.line_segment([to_pos(-1.0, 0.0), to_pos(1.0, 0.0)], Stroke::new(1.0, GRID));
    painter.line_segment([to_pos(0.0, -1.0), to_pos(0.0, 1.0)], Stroke::new(1.0, GRID));
    let curve: Vec<Pos2> = (0..=100)
        .map(|i| {
            let x = -1.0 + i as f32 / 50.0;
            let y = if thin { (x * 0.3 * gain).tanh() } else { crate::pedals::drive_curve(x * 0.3 * gain) };
            to_pos(x, y)
        })
        .collect();
    painter.add(Path::line(curve, Stroke::new(2.0, color)));
}

/// The fuzz's clipping curve for its Fuzz setting.
fn fuzz_display(ui: &egui::Ui, rect: Rect, p: &BassPedalboardParams) {
    let (painter, color) = screen(ui, rect, FUZZ, p.fuzz.on.value());
    caption(&painter, rect, "CLIPPING");
    let gain = fuzz_gain(p.fuzz.fuzz.value());
    value_text(&painter, rect, format!("x{gain:.0}"), color);
    let plot = Rect::from_center_size(rect.center() + Vec2::new(0.0, 8.0), Vec2::splat((rect.height() - 22.0).min(rect.width() - 16.0)));
    if plot.height() < 12.0 {
        return;
    }
    let to_pos = |x: f32, y: f32| Pos2::new(plot.center().x + x * plot.width() * 0.5, plot.center().y - y.clamp(-1.0, 1.0) * plot.height() * 0.5);
    painter.line_segment([to_pos(-1.0, 0.0), to_pos(1.0, 0.0)], Stroke::new(1.0, GRID));
    painter.line_segment([to_pos(0.0, -1.0), to_pos(0.0, 1.0)], Stroke::new(1.0, GRID));
    let curve: Vec<Pos2> = (0..=100).map(|i| {
        let x = -1.0 + i as f32 / 50.0;
        to_pos(x, fuzz_curve(x * 0.3 * gain))
    }).collect();
    painter.add(Path::line(curve, Stroke::new(2.0, color)));
}

/// The level the gate hears against its threshold, and whether it's open.
fn gate_display(ui: &egui::Ui, rect: Rect, p: &BassPedalboardParams, shared: &Shared) {
    let on = p.gate.on.value();
    let (painter, color) = screen(ui, rect, GATE, on);
    let open = on && shared.gate_open.load(Ordering::Relaxed);
    caption(&painter, rect, "LEVEL");
    let led = Pos2::new(rect.right() - 14.0, rect.top() + 11.0);
    painter.circle_filled(led, 4.5, if open { LEVEL } else if on { HOT } else { Color32::from_gray(45) });
    painter.text(led - Vec2::new(10.0, 0.0), Align2::RIGHT_CENTER, if open { "OPEN" } else { "CLOSED" }, FontId::proportional(10.0), if on { LABEL } else { DIM });
    let bar = Rect::from_min_max(Pos2::new(rect.left() + 10.0, rect.center().y - 6.0), Pos2::new(rect.right() - 10.0, rect.center().y + 8.0));
    let (lo, hi) = (-96.0, 0.0);
    let x_of = |db: f32| bar.left() + ((db - lo) / (hi - lo)).clamp(0.0, 1.0) * bar.width();
    painter.rect_filled(bar, 3.0, Color32::from_gray(26));
    let level = if on { shared.gate_level_db.load(Ordering::Relaxed) } else { lo };
    painter.rect_filled(Rect::from_min_max(bar.min, Pos2::new(x_of(level), bar.bottom())), 3.0, color.gamma_multiply(0.8));
    let t = p.gate.threshold.value();
    let x = x_of(t);
    painter.line_segment([Pos2::new(x, bar.top() - 5.0), Pos2::new(x, bar.bottom() + 5.0)], Stroke::new(2.0, TEXT));
    painter.text(Pos2::new(x, bar.bottom() + 7.0), Align2::CENTER_TOP, format!("{t:.0} dB"), FontId::proportional(9.0), LABEL);
}

/// A modulation effect's sweep, with a dot moving at its Rate on the editor's clock.
fn sweep_display(ui: &egui::Ui, rect: Rect, color: Color32, on: bool, rate: f32, depth: f32, rate_text: &str, title: &str) {
    let (painter, color) = screen(ui, rect, color, on);
    caption(&painter, rect, title);
    value_text(&painter, rect, rate_text.to_owned(), color);
    let plot = Rect::from_min_max(rect.min + Vec2::new(8.0, 22.0), rect.max - Vec2::new(8.0, 8.0));
    let depth = depth.max(0.02);
    let y_of = |phase: f32| plot.center().y - (phase * TAU).sin() * depth * plot.height() * 0.45;
    painter.line_segment([Pos2::new(plot.left(), plot.center().y), Pos2::new(plot.right(), plot.center().y)], Stroke::new(1.0, GRID));
    let points: Vec<Pos2> = (0..=120).map(|i| {
        let t = i as f32 / 120.0;
        Pos2::new(plot.left() + t * plot.width(), y_of(t))
    }).collect();
    painter.add(Path::line(points, Stroke::new(2.0, color.gamma_multiply(0.7))));
    let phase = if on { (ui.input(|i| i.time) as f32 * rate).fract() } else { 0.0 };
    painter.circle_filled(Pos2::new(plot.left() + phase * plot.width(), y_of(phase)), 4.5, color);
}

/// Two cycles of the tremolo's volume, with a dot where it is.
fn tremolo_display(ui: &egui::Ui, rect: Rect, p: &BassPedalboardParams) {
    let on = p.tremolo.on.value();
    let (painter, color) = screen(ui, rect, TREMOLO, on);
    caption(&painter, rect, "VOLUME");
    let synced = !matches!(p.tremolo.sync.value(), crate::TremoloSyncParam::Free);
    value_text(&painter, rect, if synced { p.tremolo.sync.to_string() } else { p.tremolo.rate.to_string() }, color);
    let plot = Rect::from_min_max(rect.min + Vec2::new(8.0, 22.0), rect.max - Vec2::new(8.0, 8.0));
    let depth = p.tremolo.depth.value();
    let shape = match p.tremolo.shape.value() {
        crate::TremoloShapeParam::Sine => crate::effects::TremoloShape::Sine,
        crate::TremoloShapeParam::Square => crate::effects::TremoloShape::Square,
        crate::TremoloShapeParam::Optical => crate::effects::TremoloShape::Optical,
    };
    let y_of = |gain: f32| plot.bottom() - gain * plot.height();
    let points: Vec<Pos2> = (0..=160).map(|i| {
        let t = i as f32 / 160.0;
        Pos2::new(plot.left() + t * plot.width(), y_of(tremolo_gain((2.0 * t).fract(), depth, shape)))
    }).collect();
    painter.add(Path::line(points, Stroke::new(2.0, color.gamma_multiply(0.7))));
    // The dot runs at the knob's rate; when synced the real rate follows the host's tempo.
    let phase = if on { (ui.input(|i| i.time) as f32 * p.tremolo.rate.value() * 0.5).fract() } else { 0.0 };
    let x = plot.left() + phase * plot.width();
    painter.circle_filled(Pos2::new(x, y_of(tremolo_gain((2.0 * phase).fract(), depth, shape))), 4.5, color);
}

/// The reverb's tail as it dies away, and where its low cut is.
fn reverb_display(ui: &egui::Ui, rect: Rect, p: &BassPedalboardParams) {
    let (painter, color) = screen(ui, rect, REVERB, p.reverb.on.value());
    caption(&painter, rect, "TAIL");
    let seconds = crate::effects::dense_t60(p.reverb.decay.value());
    value_text(&painter, rect, format!("{seconds:.1} s"), color);
    let plot = Rect::from_min_max(rect.min + Vec2::new(8.0, 22.0), rect.max - Vec2::new(8.0, 16.0));
    let shown = (seconds * 1.2).max(0.5);
    let level = p.reverb.mix.value().max(0.05);
    let mut points = vec![plot.left_bottom()];
    for i in 0..=80 {
        let t = i as f32 / 80.0;
        let db = -60.0 * t * shown / seconds;
        let y = plot.bottom() - (1.0 + db / 60.0).max(0.0) * plot.height() * level.sqrt();
        points.push(Pos2::new(plot.left() + t * plot.width(), y));
    }
    painter.add(Path::line(points, Stroke::new(2.0, color)));
    painter.text(rect.left_bottom() + Vec2::new(6.0, -3.0), Align2::LEFT_BOTTOM, format!("low cut {}", p.reverb.low_cut), FontId::proportional(9.0), DIM);
}

/// The wah's peak at its Position. Dragging across the screen rocks it.
fn wah_display(ui: &mut egui::Ui, setter: &ParamSetter, rect: Rect, p: &BassPedalboardParams) {
    let (painter, color) = screen(ui, rect, WAH, p.wah.on.value());
    let range = p.wah.range.value() as usize;
    let (range_lo, range_hi) = WAH_RANGES[range.min(WAH_RANGES.len() - 1)];
    let position = p.wah.position.value();
    let hz = wah_hz(range, position);
    caption(&painter, rect, "HEEL  ·  TOE");
    value_text(&painter, rect, format!("{hz:.0} Hz"), color);
    let plot = Rect::from_min_max(rect.min + Vec2::new(6.0, 22.0), rect.max - Vec2::new(6.0, 6.0));
    let (lo, hi) = (60f32.ln(), 6_000f32.ln());
    let x_of = |f: f32| plot.left() + (f.ln() - lo) / (hi - lo) * plot.width();
    // The peak's Q at this position, falling as the sweep rises when Q Follow is up.
    let q = wah_q_at(range, p.wah.q.value(), p.wah.q_follow.value(), hz);
    let curve: Vec<Pos2> = (0..=120).map(|i| {
        let f = (lo + (hi - lo) * i as f32 / 120.0).exp();
        // A band-pass's gain around its centre.
        let r = f / hz;
        let gain = 1.0 / (1.0 + q * q * (r - 1.0 / r).powi(2)).sqrt();
        Pos2::new(plot.left() + i as f32 / 120.0 * plot.width(), plot.bottom() - gain * plot.height() * 0.9)
    }).collect();
    painter.rect_filled(Rect::from_x_y_ranges(x_of(range_lo)..=x_of(range_hi), plot.y_range()), 0.0, color.gamma_multiply(0.08));
    painter.add(Path::line(curve, Stroke::new(2.0, color)));
    let response = ui.interact(plot, ui.scope_id().with("wah_rock"), Sense::click_and_drag()).on_hover_text("Drag across to rock the wah");
    if response.drag_started() {
        setter.begin_set_parameter(&p.wah.position);
    }
    if response.dragged() || response.clicked() {
        if let Some(pos) = response.interact_pointer_pos() {
            let f = ((pos.x - plot.left()) / plot.width() * (hi - lo) + lo).exp();
            let position = ((f / range_lo).ln() / (range_hi / range_lo).ln()).clamp(0.0, 1.0);
            if response.clicked() {
                set(setter, &p.wah.position, position);
            } else {
                setter.set_parameter(&p.wah.position, position);
            }
        }
    }
    if response.drag_stopped() {
        setter.end_set_parameter(&p.wah.position);
    }
}

/// Whether the freeze is holding a note, with a loop drawn round when it is.
fn freeze_display(ui: &egui::Ui, rect: Rect, p: &BassPedalboardParams, shared: &Shared) {
    let on = p.freeze.on.value();
    let (painter, color) = screen(ui, rect, FREEZE, on);
    let holding = on && shared.freeze_holding.load(Ordering::Relaxed);
    caption(&painter, rect, if holding { "HOLDING" } else { "READY: SWITCH ON TO HOLD" });
    let centre = rect.center() + Vec2::new(0.0, 8.0);
    let radius = ((rect.height() - 30.0) / 2.0).clamp(6.0, 26.0);
    painter.circle_stroke(centre, radius, Stroke::new(2.0, if holding { color } else { GRID }));
    if holding {
        let angle = (ui.input(|i| i.time) as f32 * TAU / FREEZE_SECONDS).rem_euclid(TAU);
        painter.circle_filled(centre + Vec2::angled(angle) * radius, 4.0, color);
        painter.text(centre, Align2::CENTER_CENTER, format!("{:.2} s", FREEZE_SECONDS), FontId::proportional(10.0), LABEL);
    }
}

/// The file a NAM or Cab pedal plays, with arrows to step through its folder and a LOAD
/// button. Returns the rect left for the pedal's own drawing.
fn file_row(ui: &mut egui::Ui, painter: &egui::Painter, rect: Rect, color: Color32, files: &Files, kind: FileKind, name: &str, error: Option<&str>) -> Rect {
    let row = Rect::from_min_max(rect.min + Vec2::new(4.0, 4.0), Pos2::new(rect.right() - 4.0, rect.top() + 22.0));
    let load = Rect::from_min_max(Pos2::new(row.right() - 44.0, row.top()), row.max);
    let text = egui::RichText::new("LOAD").size(10.0).color(TEXT);
    let hover = match kind {
        FileKind::Model => "Choose a .nam capture",
        FileKind::Ir => "Choose a cabinet impulse response (.wav)",
    };
    if ui.put(load, egui::Button::new(text).fill(Color32::from_gray(40))).on_hover_text(hover).clicked() {
        files.open_dialog(kind);
    }
    let has_file = !name.is_empty();
    let name_rect = Rect::from_min_max(Pos2::new(row.left() + (if has_file { 16.0 } else { 2.0 }), row.top()), Pos2::new(load.left() - (if has_file { 18.0 } else { 4.0 }), row.bottom()));
    let shown = if has_file { name.trim_end_matches(".nam").trim_end_matches(".wav").to_owned() } else { "no file".to_owned() };
    let font = FontId::proportional(11.0);
    let fits = |t: &str| painter.layout_no_wrap(t.to_owned(), font.clone(), TEXT).size().x <= name_rect.width();
    // Too long for the room: keep the start and the end, with an ellipsis between.
    let mut text = shown.clone();
    let chars: Vec<char> = shown.chars().collect();
    let mut keep = chars.len();
    while !fits(&text) && keep > 2 {
        keep -= 1;
        let (head, tail) = (keep.div_ceil(2), keep / 2);
        text = chars[..head].iter().collect::<String>() + "…" + &chars[chars.len() - tail..].iter().collect::<String>();
    }
    let galley = painter.layout_no_wrap(text, font, if has_file { TEXT } else { DIM });
    painter.galley(Pos2::new(name_rect.left(), name_rect.center().y - galley.size().y / 2.0), galley, TEXT);
    if has_file {
        // Arrows step through the other files in the same folder.
        for (dir, x) in [(-1isize, row.left() + 7.0), (1, load.left() - 9.0)] {
            let centre = Pos2::new(x, row.center().y);
            let hit = Rect::from_center_size(centre, Vec2::new(16.0, 20.0));
            let response = ui.interact(hit, ui.scope_id().with(("file_step", kind as u8, dir)), Sense::click()).on_hover_text(if dir < 0 { "The previous file in this folder" } else { "The next file in this folder" });
            let d = dir as f32;
            painter.add(Path::convex_polygon(
                vec![centre + Vec2::new(4.0 * d, 0.0), centre + Vec2::new(-3.0 * d, -5.0), centre + Vec2::new(-3.0 * d, 5.0)],
                if response.hovered() { TEXT } else { color },
                Stroke::NONE,
            ));
            if response.clicked() {
                files.step(kind, dir);
            }
        }
    }
    if let Some(error) = error {
        painter.text(Pos2::new(rect.left() + 6.0, row.bottom() + 4.0), Align2::LEFT_TOP, format!("Couldn't load: {error}"), FontId::proportional(9.0), HOT);
    }
    Rect::from_min_max(Pos2::new(rect.left(), row.bottom() + 2.0), rect.max)
}

/// The loaded capture: its name, what it models and its rate.
fn nam_display(ui: &mut egui::Ui, rect: Rect, p: &BassPedalboardParams, files: &Files) {
    let on = p.nam.on.value();
    let (painter, color) = screen(ui, rect, NAM, on);
    let status = files.loader.model_status.lock().map(|s| s.clone()).unwrap_or_default();
    let rest = file_row(ui, &painter, rect, color, files, FileKind::Model, &status.name, status.error.as_deref());
    if status.name.is_empty() {
        painter.text(rest.center(), Align2::CENTER_CENTER, "Load a .nam capture of a bass amp", FontId::proportional(10.0), DIM);
        return;
    }
    let m = &status.metadata;
    let gear = [m.gear_make.as_deref(), m.gear_model.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(" ");
    let mut lines = vec![];
    if !gear.is_empty() {
        lines.push((gear, TEXT));
    }
    let rate = status.sample_rate.map_or("rate not given".to_owned(), |r| format!("{:.1} kHz", r / 1000.0));
    lines.push((format!("{}  ·  {rate}", status.architecture), LABEL));
    if let Some(by) = m.modeled_by.as_deref() {
        lines.push((format!("by {by}"), DIM));
    }
    if let Some(dbu) = m.input_level_dbu {
        lines.push((format!("0 dBFS = {dbu:.1} dBu in"), DIM));
    }
    if status.latency > 0 {
        lines.push((format!("resampled: {} samples of latency", status.latency), DIM));
    }
    if let Some(warning) = status.warning.as_deref() {
        lines.push((warning.to_owned(), HOT));
    }
    let mut y = rest.top() + 6.0;
    for (text, c) in lines {
        painter.text(Pos2::new(rest.left() + 6.0, y), Align2::LEFT_TOP, text, FontId::proportional(10.0), c);
        y += 14.0;
    }
}

/// The loaded IR's frequency response, with the low and high cuts marked.
fn cab_display(ui: &mut egui::Ui, rect: Rect, p: &BassPedalboardParams, files: &Files) {
    let on = p.cab.on.value();
    let (painter, color) = screen(ui, rect, CAB, on);
    let status = files.loader.cab_status.lock().map(|s| s.clone()).unwrap_or_default();
    let rest = file_row(ui, &painter, rect, color, files, FileKind::Ir, &status.name, status.error.as_deref());
    let plot = rest.shrink2(Vec2::new(6.0, 6.0));
    // With no IR response, the pedal plays the built-in cabinet (ADR 0040): its curve is drawn instead.
    let built_in = status.response.is_empty();
    if plot.height() < 12.0 {
        return;
    }
    let (lo, hi) = (20f32.ln(), 20_000f32.ln());
    let x_of = |f: f32| plot.left() + (f.ln() - lo) / (hi - lo) * plot.width();
    let y_of = |db: f32| plot.top() + (1.0 - (db + 36.0) / 48.0).clamp(0.0, 1.0) * plot.height();
    let (low, high) = (cab_low_cut_hz(p.cab.low_cut.value()), cab_high_cut_hz(p.cab.high_cut.value()));
    painter.rect_filled(Rect::from_x_y_ranges(plot.left()..=x_of(low), plot.y_range()), 0.0, Color32::from_black_alpha(90));
    painter.rect_filled(Rect::from_x_y_ranges(x_of(high)..=plot.right(), plot.y_range()), 0.0, Color32::from_black_alpha(90));
    let points: Vec<Pos2> = if built_in {
        let (cab_type, enclosure, mic) = (p.cab.cab_type.value() as usize, p.cab.enclosure.value() as usize, p.cab.mic.value() as usize);
        (0..RESPONSE_POINTS)
            .map(|i| {
                let f = response_frequency(i, RESPONSE_POINTS);
                Pos2::new(x_of(f), y_of(cabinet::response_db(cab_type, enclosure, mic, f)))
            })
            .collect()
    } else {
        status.response.iter().enumerate().map(|(i, &db)| Pos2::new(x_of(response_frequency(i, RESPONSE_POINTS)), y_of(db))).collect()
    };
    painter.add(Path::line(points, Stroke::new(2.0, color)));
    if built_in {
        display_tag(&painter, plot, "BUILT-IN");
    } else {
        display_tag(&painter, plot, &format!("{:.0} ms", status.seconds * 1000.0));
    }
}

/// A small label at the top of a display, on a dark pill so the cut-off shading's edges and the
/// curve don't run through it.
fn display_tag(painter: &egui::Painter, plot: Rect, text: &str) {
    let size = painter.layout_no_wrap(text.to_owned(), FontId::proportional(9.0), DIM).size();
    let pill = Rect::from_center_size(Pos2::new(plot.center().x, plot.top() + 3.0 + size.y / 2.0 + 1.0), size + Vec2::new(8.0, 2.0));
    painter.rect_filled(pill, 3.0, Color32::from_black_alpha(170));
    painter.text(pill.center(), Align2::CENTER_CENTER, text, FontId::proportional(9.0), DIM);
}

/// The built-in cabinet's speaker, enclosure and mic (ADR 0040), each clicked to the next one.
/// They sit in the pedal's footer, as the other pedals' footer switches do.
fn cab_selectors(ui: &mut egui::Ui, setter: &ParamSetter, display: Rect, p: &BassPedalboardParams) {
    const SPEAKERS: [&str; cabinet::TYPES] = ["8x10", "4x10", "1x15", "2x12"];
    const ENCLOSURES: [&str; cabinet::ENCLOSURES] = ["PORTED", "SEALED"];
    const MICS: [&str; cabinet::MICS] = ["ON NEAR", "ON FAR", "OFF NEAR", "OFF FAR"];
    let on = p.cab.on.value();
    let speaker = p.cab.cab_type.value() as usize;
    let enclosure = p.cab.enclosure.value() as usize;
    let mic = p.cab.mic.value() as usize;
    let items = [
        (SPEAKERS[speaker], true, "The built-in cabinet's speaker: a small one is brighter, a big one darker. Click for the next one"),
        (ENCLOSURES[enclosure], true, "Ported: a vented box, tighter at the tuning with a bass bump. Sealed: a softer, tighter bottom. Click to switch"),
        (MICS[mic], true, "The mic: on the cone's axis or off it, and near the grille (a bass lift) or far. Click for the next one"),
    ];
    match footer_row(ui, display, &items, on) {
        Some(0) => set(setter, &p.cab.cab_type, CabTypeParam::from_index((speaker + 1) % cabinet::TYPES)),
        Some(1) => set(setter, &p.cab.enclosure, CabEnclosureParam::from_index((enclosure + 1) % cabinet::ENCLOSURES)),
        Some(_) => set(setter, &p.cab.mic, CabMicParam::from_index((mic + 1) % cabinet::MICS)),
        None => {}
    }
}

/// A knob with its name and value under it. Drag up and down to turn it (hold Shift for fine
/// steps), double-click to reset it. The arc fills from `origin`, a normalized value.
#[allow(clippy::too_many_arguments)]
/// The outline a focused control draws, so a keyboard user can see where focus is (ADR 0068).
fn focus_ring(painter: &egui::Painter, centre: Pos2, radius: f32) {
    painter.circle_stroke(centre, radius + 2.0, Stroke::new(2.0, LABEL));
}

fn knob<P: Param>(ui: &mut egui::Ui, setter: &ParamSetter, param: &P, label: &str, hover: &str, color: Color32, origin: f32, size: f32, area: Rect) {
    let knob_rect = Rect::from_center_size(Pos2::new(area.center().x, area.top() + size / 2.0 + 2.0), Vec2::splat(size));
    let id = ui.scope_id().with(param.name());
    let response = ui.interact(knob_rect, id, Sense::click_and_drag()).on_hover_text(hover);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, format!("{hover}: {label}")));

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
    // With focus, the arrow keys and Page Up and Down turn the knob (ADR 0068).
    if response.has_focus() {
        let step = key_step(ui);
        if step != 0.0 {
            setter.begin_set_parameter(param);
            setter.set_parameter_normalized(param, (param.unmodulated_normalized_value() + step).clamp(0.0, 1.0));
            setter.end_set_parameter(param);
        }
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
    if response.has_focus() {
        focus_ring(painter, centre, radius);
    }
    let angle = start + sweep * value;
    painter.line_segment([centre + Vec2::angled(angle) * (cap * 0.25), centre + Vec2::angled(angle) * (cap - 2.0)], Stroke::new(2.5, Color32::WHITE));
    // Smaller text where four knobs share a narrow pedal.
    let (label_size, value_size) = if area.width() < 46.0 { (9.5, 9.0) } else { (11.0, 10.0) };
    painter.text(Pos2::new(area.center().x, knob_rect.bottom() + 5.0), Align2::CENTER_TOP, label, FontId::proportional(label_size), TEXT);
    painter.text(Pos2::new(area.center().x, knob_rect.bottom() + 18.0), Align2::CENTER_TOP, param.to_string(), FontId::proportional(value_size), LABEL);
}

#[cfg(test)]
mod tests {
    //! The palette's contrast (ADR 0068), checked on the real constants.
    use super::*;
    use crate::accessibility::{contrast, delta_e, linear, simulate, smallest_grey_for};

    fn rgb(c: Color32) -> [u8; 3] {
        [c.r(), c.g(), c.b()]
    }

    fn panels() -> [[u8; 3]; 4] {
        [rgb(BOARD), rgb(BODY), rgb(SCREEN), rgb(BACKGROUND)]
    }

    #[test]
    fn dim_text_passes_aa_on_every_panel() {
        for bg in panels() {
            assert!(contrast(rgb(DIM), bg) >= 4.5, "DIM on {bg:?} is {:.2}", contrast(rgb(DIM), bg));
        }
    }

    #[test]
    fn label_text_passes_aa_on_the_main_panels() {
        for bg in [rgb(BOARD), rgb(BODY), rgb(SCREEN)] {
            assert!(contrast(rgb(LABEL), bg) >= 4.5);
        }
    }

    #[test]
    fn dim_is_the_smallest_grey_that_passes_aa() {
        assert_eq!(smallest_grey_for(4.5, &panels()), Some(141));
    }

    #[test]
    fn off_marks_reach_3_to_1_against_their_panel() {
        assert!(contrast(rgb(OFF_LIGHT), rgb(BODY)) >= 3.0);
        assert!(contrast(rgb(OFF_BADGE), rgb(BOARD)) >= 3.0);
    }

    #[test]
    fn black_text_on_every_lit_pedal_colour_passes() {
        for kind in Kind::ALL.iter().copied().filter(|&k| k != Kind::Tuner) {
            let c = rgb(pedal_color(kind));
            assert!(contrast([0, 0, 0], c) >= 4.5, "{kind:?} {c:?}");
        }
    }

    #[test]
    fn no_two_pedals_share_a_colour() {
        // The picker, the overview and the header lights tell pedals apart by colour.
        let kinds: Vec<Kind> = Kind::ALL.iter().copied().filter(|&k| k != Kind::Tuner).collect();
        for (i, &a) in kinds.iter().enumerate() {
            for &b in &kinds[i + 1..] {
                let d = delta_e(linear(rgb(pedal_color(a))), linear(rgb(pedal_color(b))));
                // Fuzz and NAM are the one close pair, recorded in ADR 0068.
                let recorded = matches!((a, b), (Kind::Fuzz, Kind::Nam) | (Kind::Nam, Kind::Fuzz));
                assert!(recorded || d > 14.0, "{a:?} and {b:?} are {d:.1} apart");
            }
        }
    }

    #[test]
    fn fuzz_and_nam_stay_close_under_deuteranopia() {
        // The one pair a deuteranope cannot tell apart; recorded, not yet fixed (ADR 0068).
        let normal = delta_e(linear(rgb(FUZZ)), linear(rgb(NAM)));
        let deutan = delta_e(simulate(rgb(FUZZ), "deutan"), simulate(rgb(NAM), "deutan"));
        assert!(normal > 6.0 && deutan < 2.0, "normal {normal:.1}, deutan {deutan:.1}");
    }
}
