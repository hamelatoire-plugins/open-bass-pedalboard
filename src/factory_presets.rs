//! Factory presets (ADR 0063): the presets the plugin ships, beside the user's own (ADR 0020).
//!
//! Each one is a JSON file under `presets/factory/`, embedded in the binary with `include_str!`
//! and read as a user preset file is: the same format, and the board in its values as a user
//! preset holds it. A factory file gives every parameter of each pedal it turns on, so a later
//! change to a default in that pedal can't move the sound; a pedal that is off has no keys, since
//! off is a bit-exact bypass (ADR 0003) and a missing key goes back to its default.
//!
//! The menu lists them under FACTORY, above the user's presets. A selected factory preset is
//! kept in `user-preset` as `factory:<name>`: `:` isn't a character a file name can hold, so no
//! user preset can have that name.

use crate::user_presets::{UserPreset, FORMAT};
use nice_plug::prelude::ClapPlugin;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// The factory preset files, in menu order.
const FILES: [&str; 13] = [
    include_str!("../presets/factory/tape-dub.json"),
    include_str!("../presets/factory/heavy-dub.json"),
    include_str!("../presets/factory/slap-clean.json"),
    include_str!("../presets/factory/funk-wah.json"),
    include_str!("../presets/factory/pick-rock.json"),
    include_str!("../presets/factory/pick-fuzz.json"),
    include_str!("../presets/factory/tight-metal.json"),
    include_str!("../presets/factory/sub-synth.json"),
    include_str!("../presets/factory/squelch-synth.json"),
    include_str!("../presets/factory/freeze-pad.json"),
    include_str!("../presets/factory/ambient-wash.json"),
    include_str!("../presets/factory/jazz-clean.json"),
    include_str!("../presets/factory/practice-drive.json"),
];

/// The prefix a factory preset's name has in `user-preset`.
pub const PREFIX: &str = "factory:";

/// A factory file as it is stored: the same shape as a user preset file.
#[derive(Deserialize)]
struct File {
    format: u32,
    #[serde(default)]
    plugin: String,
    name: String,
    values: BTreeMap<String, f32>,
}

/// The factory presets, in menu order.
pub fn presets() -> &'static [UserPreset] {
    static PRESETS: OnceLock<Vec<UserPreset>> = OnceLock::new();
    PRESETS.get_or_init(|| FILES.iter().filter_map(|text| parse(text)).collect())
}

/// One file's preset, if it is one this plugin can load.
fn parse(text: &str) -> Option<UserPreset> {
    let file: File = serde_json::from_str(text).ok()?;
    (file.format == FORMAT && file.plugin == crate::OpenBassPedalboard::CLAP_ID).then(|| UserPreset {
        name: file.name,
        values: file.values.into_iter().filter(|(_, v)| v.is_finite()).collect(),
        path: None,
    })
}

/// The factory preset a selection names (`factory:<name>`), if it is one.
pub fn selected(selection: &str) -> Option<&'static UserPreset> {
    let name = selection.strip_prefix(PREFIX)?;
    presets().iter().find(|p| p.name == name)
}

/// The selection a factory preset is kept under.
pub fn selection(name: &str) -> String {
    format!("{PREFIX}{name}")
}

/// Whether a name is a factory preset's, ignoring case: a user preset can't take it.
pub fn named(name: &str) -> bool {
    presets().iter().any(|p| p.name.eq_ignore_ascii_case(name.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chain::{Layout, Pedal, KINDS};
    use crate::preset_menu::{apply_board, board_from_values, board_matches, KEPT};
    use crate::user_presets::sanitize;
    use crate::{BassPedalboardParams, OpenBassPedalboard};
    use nice_plug::prelude::*;
    use std::collections::BTreeSet;

    /// Parameters a factory preset may not hold: the removed modes, hidden since v0.6.0 (ADR 0063).
    /// Loading ignores them, so a preset that set one would silently get the new default.
    const RETIRED: &[&str] = &[
        "comp_sustain", "comp_detect", "comp_release_mode", "oct_track", "filter_mode", "filter_range",
        "filter_mix", "drive_tone", "eq_b50", "eq_b120", "eq_b400", "eq_b500", "eq_b800", "eq_b4k5", "eq_b10k",
        "eq_low", "eq_mid", "eq_high", "phaser_character", "reverb_engine",
    ];

    /// Sets a parameter the way a host does, without a host.
    fn set<P: Param>(param: &P, value: P::Plain) {
        // SAFETY: the parameter outlives the call, and nothing else reads it meanwhile.
        unsafe { param.as_ptr()._internal_set_normalized_value(param.preview_normalized(value)) };
    }

    /// What `UserPreset::apply` does, without a host.
    fn apply_parameters(preset: &UserPreset, params: &BassPedalboardParams) {
        for (ptr, target) in preset.targets(params, &KEPT) {
            // SAFETY: the pointers come from `params`, which is alive for the call.
            unsafe { ptr._internal_set_normalized_value(target) };
        }
    }

    fn board(preset: &UserPreset) -> Layout {
        board_from_values(&preset.values).expect("a factory preset holds a valid board").0
    }

    #[test]
    fn every_factory_file_loads_for_this_plugin_and_is_finite() {
        assert_eq!(presets().len(), FILES.len(), "a factory file doesn't load");
        for text in FILES {
            let file: File = serde_json::from_str(text).expect("valid JSON");
            assert_eq!(file.plugin, OpenBassPedalboard::CLAP_ID, "{}", file.name);
            assert_eq!(file.format, FORMAT, "{}", file.name);
        }
        for p in presets() {
            assert!(p.values.values().all(|v| v.is_finite()), "{}: a value is not finite", p.name);
            assert!(!p.values.is_empty(), "{}: no values", p.name);
        }
    }

    #[test]
    fn every_factory_board_is_a_valid_one_path_board_in_its_order() {
        for p in presets() {
            let (layout, widths) = board_from_values(&p.values).unwrap_or_else(|| panic!("{}: not a valid board", p.name));
            assert!(layout.path_b.iter().all(|&b| !b), "{}: factory presets are one path", p.name);
            let mut seen = BTreeSet::new();
            assert!(layout.order.iter().all(|&pedal| seen.insert(pedal as u8)), "{}: an effect is twice", p.name);
            assert!(widths.iter().all(|&w| (w - 1.0).abs() < 1e-6), "{}: widths are the defaults", p.name);
        }
    }

    #[test]
    fn every_key_is_a_live_parameter_and_none_is_retired_kept_or_unknown() {
        let ids: BTreeSet<String> = BassPedalboardParams::default().param_map().into_iter().map(|(id, _, _)| id).collect();
        for p in presets() {
            for key in p.values.keys() {
                let board_key = key.starts_with("board_slot_") || key.starts_with("board_path_") || key.starts_with("board_width_");
                if board_key {
                    continue;
                }
                assert!(ids.contains(key), "{}: {key} is not a parameter", p.name);
                assert!(!RETIRED.contains(&key.as_str()), "{}: {key} is retired", p.name);
                assert!(!KEPT.contains(&key.as_str()), "{}: {key} is left alone by loading", p.name);
            }
        }
    }

    #[test]
    fn every_pedal_a_factory_preset_turns_on_has_its_whole_state() {
        // Each pedal's switch and its other keys; a key missing from a preset would take the
        // default, so a later default change could move the sound.
        let ids: Vec<String> = BassPedalboardParams::default().param_map().into_iter().map(|(id, _, _)| id).collect();
        for p in presets() {
            for pedal in board(p).order {
                let Some(switch) = switch_of(pedal) else { continue };
                if p.values.get(switch) != Some(&1.0) {
                    continue;
                }
                let stem = format!("{}_", switch.trim_end_matches("_on"));
                for id in ids.iter().filter(|id| id.starts_with(&stem) && !RETIRED.contains(&id.as_str())) {
                    assert!(p.values.contains_key(id), "{}: {id} is missing for an on pedal", p.name);
                }
            }
        }
    }

    /// The switch parameter a pedal's keys start with, for the pedals a factory preset can turn on.
    fn switch_of(pedal: Pedal) -> Option<&'static str> {
        Some(match pedal {
            Pedal::Comp => "comp_on",
            Pedal::Oct => "oct_on",
            Pedal::Drive => "drive_on",
            Pedal::Filter => "filter_on",
            Pedal::Chorus => "chorus_on",
            Pedal::Delay => "delay_on",
            Pedal::Eq => "eq_on",
            Pedal::Synth => "synth_on",
            Pedal::Fuzz => "fuzz_on",
            Pedal::Gate => "gate_on",
            Pedal::Phaser => "phaser_on",
            Pedal::Flanger => "flanger_on",
            Pedal::Tremolo => "trem_on",
            Pedal::Reverb => "reverb_on",
            Pedal::Wah => "wah_on",
            Pedal::Freeze => "freeze_on",
            Pedal::Nam => "nam_on",
            Pedal::Cab => "cab_on",
            Pedal::Di => "di_on",
            Pedal::Crush => "crush_on",
            Pedal::Di => "di_on",
            Pedal::Overdrive => "bod_on",
            Pedal::Pitch => "pitch_on",
            Pedal::Multiband => "multiband_on",
            Pedal::Tuner | Pedal::Split | Pedal::Merge => return None,
        })
    }

    #[test]
    fn applying_a_factory_preset_sets_its_board_and_its_values() {
        for p in presets() {
            let params = BassPedalboardParams::default();
            apply_parameters(p, &params);
            apply_board(p, &params);
            assert!(p.matches(&params, &KEPT), "{}: its values don't stick", p.name);
            assert!(board_matches(p, &params), "{}: its board doesn't stick", p.name);
            assert_eq!(params.order.layout(), board(p), "{}", p.name);
        }
    }

    #[test]
    fn a_factory_preset_leaves_the_tuner_input_output_and_auto_gain_alone() {
        for p in presets() {
            for kept in KEPT {
                assert!(!p.values.contains_key(kept), "{}: {kept} is in the preset", p.name);
            }
        }
    }

    #[test]
    fn names_are_unique_save_as_files_and_are_not_user_preset_names() {
        let mut seen = BTreeSet::new();
        for p in presets() {
            assert!(seen.insert(p.name.to_lowercase()), "{} is named twice", p.name);
            assert!(sanitize(&p.name).as_deref() == Some(p.name.as_str()), "{} doesn't save as its own file name", p.name);
            assert!(named(&p.name) && named(&p.name.to_uppercase()), "{}", p.name);
        }
        assert!(!named("Not a factory preset"));
    }

    #[test]
    fn a_factory_selection_is_found_by_its_prefix_and_no_file_name_can_hold_it() {
        let first = &presets()[0];
        assert_eq!(selected(&selection(&first.name)).map(|p| p.name.as_str()), Some(first.name.as_str()));
        assert!(selected(&first.name).is_none(), "a bare name is not a factory selection");
        assert!(selected("factory:No such preset").is_none());
        assert!(sanitize(&selection("x")).unwrap().contains('_'), "a colon is not a file name character");
    }

    #[test]
    fn a_factory_selection_is_shown_by_name_while_the_sound_matches() {
        use crate::preset_menu::BoardPresets;
        use std::sync::{Arc, RwLock};
        let p = &presets()[0];
        let selected = Arc::new(RwLock::new(selection(&p.name)));
        let menu = BoardPresets::with_store(None, selected);
        let params = BassPedalboardParams::default();
        assert_eq!(menu.current_name(&params), None, "not applied yet");
        apply_parameters(p, &params);
        apply_board(p, &params);
        assert_eq!(menu.current_name(&params).as_deref(), Some(p.name.as_str()));
        set(&params.drive.drive, 0.1);
        assert_eq!(menu.current_name(&params), None, "changing a knob makes it Custom");
    }

    #[test]
    fn the_board_uses_only_the_effect_range_that_exists() {
        for p in presets() {
            for pedal in board(p).order {
                assert!((pedal as usize) < KINDS, "{}: effect {} is out of range", p.name, pedal as usize);
            }
        }
    }
}
