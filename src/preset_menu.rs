//! The header's preset menu: user presets that also hold the board (ADR 0020).
//!
//! The files and the folder come from `user_presets.rs`, which is copied unchanged from the rest
//! of the family. Its `PresetMenu` can't be used here: Save and load both happen inside it, so the
//! pedalboard would never get the board to write on save or to set on load. So this menu uses the
//! same `Store` and `UserPreset` and does the rest itself. The board goes into the file's
//! `values` as plain numbers under keys no parameter has, which the shared code carries through
//! and ignores.

use crate::chain::{self, Layout, KINDS, SLOTS};
use crate::factory_presets as factory;
use crate::user_presets::{default_dir, Store, UserPreset};
use crate::{BassPedalboardParams, OpenBassPedalboard};
use egui::RichText;
use nice_plug::context::gui::GuiContext;
use nice_plug::prelude::*;
use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

/// The parameters a preset leaves alone: the input and output levels stay what they are, so a
/// preset sounds right with any bass and any level into the host (ADR 0020). The tuner's switch
/// and mute are left alone too (ADR 0063): a preset must not turn the tuner on or mute the output.
/// The listening tools (ADR 0064, ADR 0065) are the listener's, so presets leave them out too.
pub const KEPT: [&str; 9] = [
    "input",
    "output",
    "auto_gain",
    "tuner_on",
    "tuner_mute",
    "rumble",
    "mono_low",
    "small_speaker",
    "headphones",
];

/// Keys for the board in a preset's values: `board_slot_<slot>` holds the effect's index,
/// `board_path_<slot>` 1 when that effect is on path B (ADR 0019), and `board_width_<effect index>`
/// its relative width. A preset saved before paths has no path keys and loads as one path.
const SLOT_KEY: &str = "board_slot_";
const PATH_KEY: &str = "board_path_";
const WIDTH_KEY: &str = "board_width_";

/// The width a preset gives an effect it doesn't name, the same as a new board's.
const DEFAULT_WIDTH: f32 = 1.0;
/// Two widths closer than this count as the same.
const TOLERANCE: f32 = 1e-4;

/// A plain value as a whole number, if it is one.
fn whole(value: f32) -> Option<u8> {
    (value.is_finite() && value.fract() == 0.0 && (0.0..=255.0).contains(&value)).then_some(value as u8)
}

/// The board as a preset holds it: each slot's effect, then each effect's relative width.
pub fn board_values(layout: &Layout, widths: &[f32; KINDS]) -> BTreeMap<String, f32> {
    let slots = layout.order.iter().enumerate().map(|(slot, &pedal)| (format!("{SLOT_KEY}{slot}"), pedal as u8 as f32));
    let paths = layout.path_b.iter().enumerate().map(|(slot, &b)| (format!("{PATH_KEY}{slot}"), if b { 1.0 } else { 0.0 }));
    let widths = widths.iter().enumerate().map(|(i, &w)| (format!("{WIDTH_KEY}{i}"), w));
    slots.chain(paths).chain(widths).collect()
}

/// The board a preset holds: `None` if it holds no board, or one that isn't seven different
/// effects. Missing widths are even, as a new board's are.
pub fn board_from_values(values: &BTreeMap<String, f32>) -> Option<(Layout, [f32; KINDS])> {
    let indices = (0..SLOTS)
        .map(|slot| values.get(&format!("{SLOT_KEY}{slot}")).copied().and_then(whole))
        .collect::<Option<Vec<u8>>>()?;
    // A missing path key is path A; anything but 0 or 1 is a damaged board.
    let paths = (0..SLOTS)
        .map(|slot| match values.get(&format!("{PATH_KEY}{slot}")) {
            None => Some(false),
            Some(&v) => whole(v).filter(|&b| b <= 1).map(|b| b == 1),
        })
        .collect::<Option<Vec<bool>>>()?;
    // In the board's own saved form, so the same rules check it as a session's board.
    let mut saved = vec![2u8];
    for (&i, &b) in indices.iter().zip(&paths) {
        if i as usize >= KINDS {
            return None;
        }
        saved.push(if b { i + 32 } else { i });
    }
    let order = chain::from_indices(&saved)?;
    let widths = std::array::from_fn(|i| values.get(&format!("{WIDTH_KEY}{i}")).copied().unwrap_or(DEFAULT_WIDTH));
    Some((order, widths))
}

/// A preset as it is now: every parameter but the kept ones, and the board.
pub fn capture(name: &str, params: &BassPedalboardParams) -> UserPreset {
    let mut preset = UserPreset::capture(name, params);
    preset.values.retain(|id, _| !KEPT.contains(&id.as_str()));
    preset.values.extend(board_values(&params.order.layout(), &params.widths.get()));
    preset
}

/// Puts the preset's board on the board, through the same path as a reorder: the engine fades
/// to it. A preset with no board, or a damaged one, leaves the board as it is.
pub fn apply_board(preset: &UserPreset, params: &BassPedalboardParams) {
    if let Some((layout, widths)) = board_from_values(&preset.values) {
        params.order.set_layout(&layout);
        params.widths.set(&widths);
    }
}

/// Whether the board is the preset's board, so the menu can still show the preset's name.
pub fn board_matches(preset: &UserPreset, params: &BassPedalboardParams) -> bool {
    match board_from_values(&preset.values) {
        Some((layout, widths)) => {
            params.order.layout() == layout && params.widths.get().iter().zip(&widths).all(|(a, b)| (a - b).abs() < TOLERANCE)
        }
        None => true,
    }
}

enum Dialog {
    None,
    /// Asking for a name. `overwrite` once the user was warned the name is taken.
    Save { name: String, overwrite: bool },
    Delete(UserPreset),
}

/// The preset menu, with Save, Delete and the folder button. Keep one in the editor, call
/// `refresh` when the window opens and `ui` in the header.
pub struct BoardPresets {
    store: Option<Store>,
    /// The user preset last loaded or saved, by name, or empty. Shared with the `#[persist]`
    /// field `user-preset`, so it's saved with the session.
    selected: Arc<RwLock<String>>,
    presets: Vec<UserPreset>,
    skipped: usize,
    dialog: Dialog,
    error: Option<String>,
    menu_was_open: bool,
}

impl BoardPresets {
    pub fn new(selected: Arc<RwLock<String>>) -> Self {
        let store = default_dir(OpenBassPedalboard::NAME).map(|dir| Store::new(dir, OpenBassPedalboard::CLAP_ID));
        Self::with_store(store, selected)
    }

    pub fn with_store(store: Option<Store>, selected: Arc<RwLock<String>>) -> Self {
        Self { store, selected, presets: Vec::new(), skipped: 0, dialog: Dialog::None, error: None, menu_was_open: false }
    }

    /// Reads the folder again.
    pub fn refresh(&mut self) {
        (self.presets, self.skipped) = self.store.as_ref().map(Store::load_all).unwrap_or_default();
    }

    pub fn presets(&self) -> &[UserPreset] {
        &self.presets
    }

    fn selected_name(&self) -> String {
        self.selected.read().map(|s| s.clone()).unwrap_or_default()
    }

    fn select(&self, name: &str) {
        if let Ok(mut s) = self.selected.write() {
            name.clone_into(&mut s);
        }
    }

    /// The selected user preset, if it still exists.
    fn selected_preset(&self) -> Option<&UserPreset> {
        let name = self.selected_name();
        (!name.is_empty()).then(|| self.presets.iter().find(|p| p.name == name)).flatten()
    }

    /// The name of the selected preset while the parameters and the board still match it, or
    /// `None` (shown as "Custom").
    pub fn current_name(&self, params: &BassPedalboardParams) -> Option<String> {
        let selected = self.selected_name();
        if let Some(p) = factory::selected(&selected) {
            return (p.matches(params, &KEPT) && board_matches(p, params)).then(|| p.name.clone());
        }
        self.selected_preset().filter(|p| p.matches(params, &KEPT) && board_matches(p, params)).map(|p| p.name.clone())
    }

    /// Loads the preset at `index` in the menu's list, for a MIDI program change (ADR 0059). An
    /// index past the end does nothing.
    pub fn load_index(&mut self, index: usize, gui: &GuiContext, params: &BassPedalboardParams) {
        self.refresh();
        if let Some(p) = self.presets.get(index).cloned() {
            p.apply(params, gui, &KEPT);
            apply_board(&p, params);
            self.select(&p.name);
            self.error = None;
        }
    }

    /// The name Save starts with: the selected user preset's, but never a factory preset's
    /// selection, which isn't a name a file can have.
    fn save_name(&self) -> String {
        let selected = self.selected_name();
        if selected.starts_with(factory::PREFIX) {
            String::new()
        } else {
            selected
        }
    }

    /// The menu and its buttons, laid out left to right.
    pub fn ui(&mut self, ui: &mut egui::Ui, gui: &GuiContext, params: &BassPedalboardParams) {
        let current = self.current_name(params);
        let selected = self.selected_name();
        let menu = egui::ComboBox::from_id_salt("board-preset").width(120.0).selected_text(current.as_deref().unwrap_or("Custom")).show_ui(ui, |ui| {
            if !self.menu_was_open {
                self.refresh();
            }
            let weak = ui.visuals().weak_text_color();
            // The picked preset and the selection it is kept under (ADR 0063).
            let mut picked: Option<(UserPreset, String)> = None;
            ui.label(RichText::new("FACTORY").size(10.0).color(weak));
            for p in factory::presets() {
                let key = factory::selection(&p.name);
                if ui.selectable_label(selected == key, p.name.as_str()).clicked() {
                    picked = Some((p.clone(), key));
                }
            }
            ui.separator();
            ui.label(RichText::new("USER").size(10.0).color(weak));
            if self.store.is_none() {
                ui.label(RichText::new("No presets folder on this system").color(weak));
            } else if self.presets.is_empty() {
                ui.label(RichText::new("None yet: use Save").color(weak));
            }
            for p in &self.presets {
                if ui.selectable_label(selected == p.name, p.name.as_str()).clicked() {
                    picked = Some((p.clone(), p.name.clone()));
                }
            }
            if self.skipped > 0 {
                ui.label(RichText::new(format!("{} file(s) couldn't be read", self.skipped)).size(10.0).color(weak))
                    .on_hover_text("Files that aren't valid presets for this plugin, or are from a newer version");
            }
            picked
        });
        self.menu_was_open = menu.inner.is_some();
        if let Some((p, key)) = menu.inner.flatten() {
            p.apply(params, gui, &KEPT);
            apply_board(&p, params);
            self.select(&key);
            self.error = None;
        }

        let has_store = self.store.is_some();
        if ui.add_enabled(has_store, egui::Button::new("Save")).on_hover_text("Save the current settings and board as a user preset").clicked() {
            self.dialog = Dialog::Save { name: self.save_name(), overwrite: false };
            self.error = None;
        }
        let deletable = self.selected_preset().cloned();
        let hover = deletable.as_ref().map_or("Select a user preset to delete it".to_owned(), |p| format!("Delete the user preset \"{}\"", p.name));
        if ui.add_enabled(deletable.is_some(), egui::Button::new("Delete")).on_hover_text(hover).clicked() {
            if let Some(p) = deletable {
                self.dialog = Dialog::Delete(p);
            }
        }
        let folder_hover = self.store.as_ref().map_or("No presets folder on this system".to_owned(), |s| s.dir().display().to_string());
        if ui.add_enabled(has_store, egui::Button::new("Folder")).on_hover_text(format!("Open the presets folder: {folder_hover}")).clicked() {
            if let Some(Err(e)) = self.store.as_ref().map(Store::open_folder) {
                self.error = Some(format!("Couldn't open the folder: {e}"));
            }
        }
        if let Some(e) = &self.error {
            ui.label(RichText::new(e).color(ui.visuals().error_fg_color));
        }

        self.dialogs(ui.ctx(), params);
    }

    fn dialogs(&mut self, ctx: &egui::Context, params: &BassPedalboardParams) {
        match std::mem::replace(&mut self.dialog, Dialog::None) {
            Dialog::None => {}
            Dialog::Save { mut name, mut overwrite } => {
                let mut save = false;
                let mut cancel = false;
                let response = egui::Modal::new(egui::Id::unique("board-preset-save")).show(ctx, |ui| {
                    ui.set_width(300.0);
                    ui.heading("Save preset");
                    let edit = ui.add(egui::TextEdit::singleline(&mut name).hint_text("Preset name").desired_width(f32::INFINITY));
                    if !edit.has_focus() && !overwrite {
                        edit.request_focus();
                    }
                    if edit.changed() {
                        overwrite = false;
                    }
                    let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if overwrite {
                        ui.label(format!("\"{}\" already exists. Replace it?", name.trim()));
                    }
                    if let Some(e) = &self.error {
                        ui.label(RichText::new(e).color(ui.visuals().error_fg_color));
                    }
                    ui.horizontal(|ui| {
                        let valid = crate::user_presets::sanitize(&name).is_some();
                        save = ui.add_enabled(valid, egui::Button::new(if overwrite { "Replace" } else { "Save" })).clicked() || (enter && valid);
                        cancel = ui.button("Cancel").clicked();
                    });
                });
                if cancel || response.should_close() {
                    self.error = None;
                    return;
                }
                if save && factory::named(&name) {
                    self.error = Some(format!("\"{}\" is a factory preset's name. Pick another.", name.trim()));
                } else if save {
                    if !overwrite && self.store.as_ref().is_some_and(|s| s.exists(&name)) {
                        overwrite = true;
                    } else if let Some(store) = &self.store {
                        let preset = capture(&name, params);
                        match store.save(&preset) {
                            Ok(_) => {
                                self.select(&preset.name);
                                self.refresh();
                                self.error = None;
                                return;
                            }
                            Err(e) => self.error = Some(format!("Couldn't save: {e}")),
                        }
                    }
                }
                self.dialog = Dialog::Save { name, overwrite };
            }
            Dialog::Delete(preset) => {
                let mut delete = false;
                let mut cancel = false;
                let response = egui::Modal::new(egui::Id::unique("board-preset-delete")).show(ctx, |ui| {
                    ui.set_width(300.0);
                    ui.heading("Delete preset");
                    ui.label(format!("Delete the user preset \"{}\"? Its file goes too.", preset.name));
                    ui.horizontal(|ui| {
                        delete = ui.button("Delete").clicked();
                        cancel = ui.button("Cancel").clicked();
                    });
                });
                if cancel || response.should_close() {
                    return;
                }
                if delete {
                    if let Some(store) = &self.store {
                        match store.delete(&preset) {
                            Ok(()) => self.select(""),
                            Err(e) => self.error = Some(format!("Couldn't delete: {e}")),
                        }
                    }
                    self.refresh();
                    return;
                }
                self.dialog = Dialog::Delete(preset);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chain::{moved, Pedal};
    use std::fs;

    /// Sets a parameter the way a host does, without a host.
    fn set<P: Param>(param: &P, value: P::Plain) {
        // SAFETY: the parameter outlives the call, and nothing else reads it meanwhile.
        unsafe { param.as_ptr()._internal_set_normalized_value(param.preview_normalized(value)) };
    }

    /// What `UserPreset::apply` does, without a host (the module's own tests do the same).
    fn apply_parameters(preset: &UserPreset, params: &BassPedalboardParams) {
        for (ptr, target) in preset.targets(params, &KEPT) {
            // SAFETY: the pointers come from `params`, which is alive for the call.
            unsafe { ptr._internal_set_normalized_value(target) };
        }
    }

    /// A fresh, empty folder under the system's temp folder.
    fn temp_store(test: &str) -> Store {
        let dir = std::env::temp_dir().join(format!("hamelatoire-board-presets-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        Store::new(dir, OpenBassPedalboard::CLAP_ID)
    }

    /// A board with a different order, some knobs turned and some widths changed.
    fn changed() -> BassPedalboardParams {
        let params = BassPedalboardParams::default();
        params.order.set_layout(&moved(&Layout::default(), 6, 0));
        let mut widths = [1.0; KINDS];
        widths[Pedal::Eq as usize] = 2.5;
        widths[Pedal::Tuner as usize] = 0.5;
        params.widths.set(&widths);
        set(&params.drive.on, true);
        set(&params.drive.drive, 0.61);
        set(&params.delay.time, 420.0);
        set(&params.input, -9.0);
        set(&params.output, 4.0);
        params
    }

    #[test]
    fn no_parameter_id_is_a_board_key() {
        let ids: Vec<String> = BassPedalboardParams::default().param_map().into_iter().map(|(id, _, _)| id).collect();
        assert!(ids.iter().all(|id| !id.starts_with("board_")), "{ids:?}");
    }

    #[test]
    fn save_then_load_restores_the_parameters_and_the_board() {
        let store = temp_store("round-trip");
        let source = changed();
        store.save(&capture("  Slap  ", &source)).unwrap();

        let (loaded, skipped) = store.load_all();
        assert_eq!((loaded.len(), skipped), (1, 0));
        assert_eq!(loaded[0].name, "Slap");

        let target = BassPedalboardParams::default();
        apply_parameters(&loaded[0], &target);
        apply_board(&loaded[0], &target);
        assert!(loaded[0].matches(&target, &KEPT));
        assert_eq!(target.order.layout(), source.order.layout());
        assert_eq!(target.widths.get(), source.widths.get());
        assert!((target.drive.drive.value() - 0.61).abs() < 1e-3);
        assert!((target.delay.time.value() - 420.0).abs() < 1e-2);
        assert!(board_matches(&loaded[0], &target));
        let _ = fs::remove_dir_all(store.dir());
    }

    #[test]
    fn input_and_output_are_left_out_of_a_preset_and_never_loaded() {
        let store = temp_store("kept");
        let source = changed();
        let preset = capture("Dub", &source);
        assert!(!preset.values.contains_key("input") && !preset.values.contains_key("output"));
        store.save(&preset).unwrap();

        let target = BassPedalboardParams::default();
        set(&target.input, 2.0);
        set(&target.output, -6.0);
        let (loaded, _) = store.load_all();
        apply_parameters(&loaded[0], &target);
        apply_board(&loaded[0], &target);
        assert!((target.input.value() - 2.0).abs() < 1e-4, "input moved to {}", target.input.value());
        assert!((target.output.value() - -6.0).abs() < 1e-4, "output moved to {}", target.output.value());
        assert_eq!(target.order.layout(), source.order.layout(), "the board still loads");
        let _ = fs::remove_dir_all(store.dir());
    }

    #[test]
    fn a_board_is_saved_as_plain_numbers_and_comes_back_whole() {
        let board = (moved(&Layout::default(), 3, 0), {
            let mut w = [1.0; KINDS];
            w[Pedal::Freeze as usize] = 0.3;
            w
        });
        let values = board_values(&board.0, &board.1);
        assert_eq!(values.get("board_slot_0"), Some(&(Pedal::Filter as u8 as f32)));
        assert_eq!(board_from_values(&values), Some(board));
    }

    #[test]
    fn a_split_board_comes_back_with_its_paths() {
        use Pedal as P;
        let mut layout: Layout = [P::Comp, P::Split, P::Drive, P::Oct, P::Merge, P::Eq, P::Delay].into();
        layout.path_b[2] = true;
        let values = board_values(&layout, &[1.0; KINDS]);
        assert_eq!(values.get("board_path_2"), Some(&1.0));
        assert_eq!(board_from_values(&values).map(|b| b.0), Some(layout));
    }

    #[test]
    fn a_preset_from_before_paths_loads_as_one_path() {
        // The first presets have slots and widths but no path keys.
        let values: BTreeMap<String, f32> =
            board_values(&moved(&Layout::default(), 6, 0), &[1.0; KINDS]).into_iter().filter(|(k, _)| !k.starts_with("board_path_")).collect();
        let (layout, _) = board_from_values(&values).unwrap();
        assert_eq!(layout.order[0], Pedal::Eq);
        assert_eq!(layout.path_b, [false; SLOTS]);
    }

    #[test]
    fn a_damaged_board_leaves_the_board_alone() {
        let params = changed();
        let before = (params.order.layout(), params.widths.get());
        let damaged: Vec<BTreeMap<String, f32>> = vec![
            // Two slots with the same effect.
            [("board_slot_0".to_owned(), 0.0), ("board_slot_1".to_owned(), 0.0)].into(),
            // A slot that isn't a whole number, one past the effects, and one missing.
            BTreeMap::from([("board_slot_0".to_owned(), 1.5)]),
            board_values(&Layout::default(), &[1.0; KINDS]).into_iter().map(|(k, v)| { let v = if k == "board_slot_3" { 99.0 } else { v }; (k, v) }).collect(),
            board_values(&Layout::default(), &[1.0; KINDS]).into_iter().filter(|(k, _)| k != "board_slot_6").collect(),
            // A path that isn't 0 or 1.
            board_values(&Layout::default(), &[1.0; KINDS]).into_iter().map(|(k, v)| { let v = if k == "board_path_2" { 0.5 } else { v }; (k, v) }).collect(),
            // No board at all: the preset is for parameters only.
            BTreeMap::new(),
        ];
        for values in damaged {
            let preset = UserPreset { name: "x".into(), values, path: None };
            apply_board(&preset, &params);
            assert_eq!((params.order.layout(), params.widths.get()), before);
        }
    }

    #[test]
    fn a_damaged_file_is_skipped_and_the_rest_still_load() {
        let store = temp_store("damaged");
        fs::create_dir_all(store.dir()).unwrap();
        let good = changed();
        store.save(&capture("Good", &good)).unwrap();
        fs::write(store.dir().join("Truncated.json"), r#"{ "format": 1, "plugin": "com.hamelatoire.bass-pedalboard", "values": { "board_slot_0": 3"#).unwrap();
        fs::write(store.dir().join("Words.json"), r#"{ "format": 1, "values": { "board_slot_0": "drive" } }"#).unwrap();
        fs::write(store.dir().join("Future.json"), r#"{ "format": 9, "values": {} }"#).unwrap();
        let (loaded, skipped) = store.load_all();
        assert_eq!(loaded.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Good"]);
        assert_eq!(skipped, 3);
        let target = BassPedalboardParams::default();
        apply_board(&loaded[0], &target);
        assert_eq!(target.order.get(), good.order.get());
        let _ = fs::remove_dir_all(store.dir());
    }

    #[test]
    fn moving_the_board_stops_the_preset_matching() {
        let source = changed();
        let preset = capture("Synth", &source);
        assert!(board_matches(&preset, &source));
        source.order.set_layout(&Layout::default());
        assert!(!board_matches(&preset, &source));
        source.order.set_layout(&moved(&Layout::default(), 6, 0));
        source.widths.reset();
        assert!(!board_matches(&preset, &source));
    }

    #[test]
    fn moving_an_effect_to_path_b_stops_the_preset_matching() {
        use Pedal as P;
        let source = BassPedalboardParams::default();
        let layout: Layout = [P::Comp, P::Split, P::Drive, P::Oct, P::Merge, P::Eq, P::Delay].into();
        source.order.set_layout(&layout);
        let preset = capture("Split", &source);
        assert!(board_matches(&preset, &source));
        let mut on_b = layout;
        on_b.path_b[2] = true;
        source.order.set_layout(&on_b);
        assert!(!board_matches(&preset, &source));
    }
}
