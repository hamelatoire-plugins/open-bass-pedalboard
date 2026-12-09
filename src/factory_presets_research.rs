//! Factory presets: a research prototype for ADR 0063. Test-only: nothing here ships, and the
//! plugin's sound and code are unchanged.
//!
//! The proposed set is data: each preset is a board (seven different effects, in order) and the
//! parameter values it sets. Everything it doesn't set stays at its default when it loads, as a
//! user preset's missing keys do. The tests check the proposal against the code as it is: each
//! board is a valid board (`preset_menu::board_from_values`), every key is a live parameter, no
//! key is a retired one, and Input, Output and Auto gain are left alone.

use crate::chain::Pedal;
use crate::preset_menu::{board_from_values, KEPT};
use crate::user_presets::sanitize;
use crate::BassPedalboardParams;
use nice_plug::prelude::Params;
use std::collections::{BTreeMap, BTreeSet};

/// A proposed factory preset. `set` holds plain values as a preset file does: switches 0 or 1,
/// choices by their index in the parameter's order, everything else in the units the knob shows.
struct Proposed {
    name: &'static str,
    board: [Pedal; 7],
    set: &'static [(&'static str, f32)],
}

/// Parameter IDs that are hidden and unused since v0.6.0 (the removed modes). A preset must not
/// set them: loading ignores them, so the sound would silently be the new default.
const RETIRED: &[&str] = &[
    "comp_sustain", "comp_detect", "comp_release_mode", "oct_track", "filter_mode", "filter_range",
    "filter_mix", "drive_tone", "eq_b50", "eq_b120", "eq_b400", "eq_b500", "eq_b800", "eq_b4k5", "eq_b10k",
    "eq_low", "eq_mid", "eq_high", "phaser_character", "reverb_engine",
];

/// The fourteen-ish genre presets, each with a seven-effect board. Unset effects are off.
const PROPOSED: &[Proposed] = &[
    Proposed {
        name: "Tape Dub",
        board: [Pedal::Comp, Pedal::Eq, Pedal::Drive, Pedal::Delay, Pedal::Reverb, Pedal::Chorus, Pedal::Filter],
        set: &[
            ("comp_on", 1.0), ("comp_ratio", 0.0),
            ("eq_on", 1.0), ("eq_b40", 2.0), ("eq_b100", 2.0), ("eq_b250", 0.0), ("eq_b630", -1.0),
            ("eq_b1k6", -2.0), ("eq_b4k", -4.0), ("eq_b10k2", -6.0),
            ("delay_on", 1.0), ("delay_mode", 1.0), ("delay_time", 380.0), ("delay_feedback", 0.55),
            ("delay_mix", 0.4), ("delay_low_cut", 40.0), ("delay_wobble", 1.0), ("delay_duck", 1.0),
            ("delay_duck_depth", 0.6), ("delay_duck_release", 0.3),
            ("reverb_on", 1.0), ("reverb_decay", 0.6), ("reverb_tone", 0.4), ("reverb_low_cut", 0.7),
            ("reverb_mix", 0.3), ("reverb_duck", 0.4),
        ],
    },
    Proposed {
        name: "Heavy Dub",
        board: [Pedal::Comp, Pedal::Eq, Pedal::Filter, Pedal::Delay, Pedal::Reverb, Pedal::Chorus, Pedal::Drive],
        set: &[
            ("comp_on", 1.0), ("comp_ratio", 0.0),
            ("eq_on", 1.0), ("eq_b40", 2.0), ("eq_b100", 2.0), ("eq_b630", -1.0), ("eq_b1k6", -2.0),
            ("eq_b4k", -4.0), ("eq_b10k2", -6.0),
            ("filter_on", 1.0), ("filter_sens", 0.5), ("filter_res", 0.6), ("filter_fx", 0.8),
            ("filter_decay", 200.0), ("filter_dry", 0.2),
            ("delay_on", 1.0), ("delay_mode", 1.0), ("delay_time", 470.0), ("delay_feedback", 0.7),
            ("delay_mix", 0.5), ("delay_low_cut", 40.0), ("delay_wobble", 1.0), ("delay_duck", 1.0),
            ("delay_duck_depth", 0.6), ("delay_duck_release", 0.3),
            ("reverb_on", 1.0), ("reverb_decay", 0.7), ("reverb_tone", 0.4), ("reverb_low_cut", 0.7),
            ("reverb_mix", 0.4), ("reverb_duck", 0.4),
        ],
    },
    Proposed {
        name: "Slap Clean",
        board: [Pedal::Comp, Pedal::Eq, Pedal::Drive, Pedal::Filter, Pedal::Chorus, Pedal::Delay, Pedal::Oct],
        set: &[
            ("comp_on", 1.0), ("comp_ratio", 0.0),
            ("eq_on", 1.0), ("eq_b100", 2.0), ("eq_b250", -2.0), ("eq_b630", -1.0), ("eq_b1k6", 2.0),
            ("eq_b4k", 3.0), ("eq_b10k2", 2.0),
        ],
    },
    Proposed {
        name: "Funk Wah",
        board: [Pedal::Comp, Pedal::Wah, Pedal::Drive, Pedal::Eq, Pedal::Filter, Pedal::Chorus, Pedal::Delay],
        set: &[
            ("comp_on", 1.0), ("comp_ratio", 0.0),
            ("wah_on", 1.0), ("wah_position", 0.5), ("wah_q", 0.4), ("wah_range", 0.0), ("wah_lows", 0.5),
            ("wah_q_follow", 1.0),
            ("drive_on", 1.0), ("drive_drive", 0.3), ("drive_tight", 1.0),
        ],
    },
    Proposed {
        name: "Pick Rock",
        board: [Pedal::Drive, Pedal::Eq, Pedal::Comp, Pedal::Oct, Pedal::Chorus, Pedal::Delay, Pedal::Wah],
        set: &[
            ("drive_on", 1.0), ("drive_drive", 0.55), ("drive_tight", 1.0), ("drive_blend", 0.35),
            ("eq_on", 1.0), ("eq_b100", 1.0), ("eq_b250", -1.0), ("eq_b1k6", 2.0), ("eq_b4k", 2.0),
            ("delay_on", 1.0), ("delay_mode", 0.0), ("delay_time", 120.0), ("delay_feedback", 0.1),
            ("delay_mix", 0.15), ("delay_low_cut", 40.0),
        ],
    },
    Proposed {
        name: "Pick Fuzz",
        board: [Pedal::Gate, Pedal::Comp, Pedal::Fuzz, Pedal::Eq, Pedal::Drive, Pedal::Delay, Pedal::Chorus],
        set: &[
            ("gate_on", 1.0),
            ("fuzz_on", 1.0), ("fuzz_fuzz", 0.5), ("fuzz_tone", 0.5), ("fuzz_blend", 0.5), ("fuzz_level", 0.0),
            ("fuzz_bias", 1.0),
            ("eq_on", 1.0), ("eq_b100", 2.0), ("eq_b250", -1.0), ("eq_b630", -2.0), ("eq_b1k6", 1.0), ("eq_b4k", 2.0),
        ],
    },
    Proposed {
        name: "Tight Metal",
        board: [Pedal::Gate, Pedal::Drive, Pedal::Eq, Pedal::Cab, Pedal::Comp, Pedal::Chorus, Pedal::Delay],
        set: &[
            ("gate_on", 1.0), ("gate_threshold", -48.0), ("gate_release", 60.0),
            ("drive_on", 1.0), ("drive_drive", 0.8), ("drive_blend", 0.35), ("drive_tight", 1.0),
            ("eq_on", 1.0), ("eq_b100", 2.0), ("eq_b250", -3.0), ("eq_b630", -3.0), ("eq_b4k", 2.0), ("eq_b10k2", 1.0),
            ("cab_on", 1.0), ("cab_mix", 1.0), ("cab_type", 0.0), ("cab_enclosure", 0.0), ("cab_mic", 0.0),
        ],
    },
    Proposed {
        name: "Sub Synth",
        board: [Pedal::Synth, Pedal::Comp, Pedal::Eq, Pedal::Chorus, Pedal::Drive, Pedal::Delay, Pedal::Filter],
        set: &[
            ("synth_on", 1.0), ("synth_dry", 0.5), ("synth_synth", 0.8), ("synth_sens", 0.5), ("synth_ctrl", 0.5),
            ("synth_voice", 2.0),
            ("comp_on", 1.0), ("comp_ratio", 0.0),
            ("eq_on", 1.0), ("eq_b40", 3.0), ("eq_b100", 2.0), ("eq_b630", -2.0), ("eq_b1k6", -1.0), ("eq_b4k", -3.0),
        ],
    },
    Proposed {
        name: "Squelch Synth",
        board: [Pedal::Synth, Pedal::Drive, Pedal::Filter, Pedal::Comp, Pedal::Delay, Pedal::Eq, Pedal::Chorus],
        set: &[
            ("synth_on", 1.0), ("synth_dry", 0.2), ("synth_synth", 0.9), ("synth_sens", 0.6), ("synth_ctrl", 0.5),
            ("synth_voice", 5.0),
            ("drive_on", 1.0), ("drive_drive", 0.3), ("drive_tight", 1.0),
            ("filter_on", 1.0), ("filter_sens", 0.5), ("filter_res", 0.4), ("filter_fx", 0.8),
        ],
    },
    Proposed {
        name: "Freeze Pad",
        board: [Pedal::Comp, Pedal::Chorus, Pedal::Freeze, Pedal::Delay, Pedal::Reverb, Pedal::Eq, Pedal::Flanger],
        set: &[
            ("freeze_on", 1.0), ("freeze_level", 0.8), ("freeze_dry", 0.3), ("freeze_swell", 300.0),
            ("freeze_octave", 0.4), ("freeze_octave_up", 1.0),
            ("delay_on", 1.0), ("delay_mode", 1.0), ("delay_time", 500.0), ("delay_feedback", 0.4),
            ("delay_mix", 0.3), ("delay_low_cut", 40.0), ("delay_wobble", 1.0),
            ("reverb_on", 1.0), ("reverb_decay", 0.8), ("reverb_tone", 0.4), ("reverb_low_cut", 0.7),
            ("reverb_mix", 0.4), ("reverb_duck", 0.3),
        ],
    },
    Proposed {
        name: "Ambient Wash",
        board: [Pedal::Chorus, Pedal::Phaser, Pedal::Delay, Pedal::Reverb, Pedal::Eq, Pedal::Comp, Pedal::Tremolo],
        set: &[
            ("chorus_on", 1.0), ("chorus_rate", 0.3), ("chorus_depth", 0.6), ("chorus_mix", 0.4),
            ("delay_on", 1.0), ("delay_mode", 1.0), ("delay_time", 380.0), ("delay_feedback", 0.35),
            ("delay_mix", 0.3), ("delay_low_cut", 40.0),
            ("reverb_on", 1.0), ("reverb_decay", 0.7), ("reverb_mix", 0.35), ("reverb_low_cut", 0.7),
        ],
    },
    Proposed {
        name: "Jazz Clean",
        board: [Pedal::Comp, Pedal::Eq, Pedal::Drive, Pedal::Chorus, Pedal::Filter, Pedal::Delay, Pedal::Reverb],
        set: &[
            ("comp_on", 1.0), ("comp_ratio", 0.0), ("comp_blend", 0.6),
            ("eq_on", 1.0), ("eq_b100", 2.0), ("eq_b250", 1.0), ("eq_b630", 0.0), ("eq_b1k6", -1.0),
            ("eq_b4k", -2.0), ("eq_b10k2", -3.0),
            ("reverb_on", 1.0), ("reverb_decay", 0.3), ("reverb_mix", 0.15), ("reverb_low_cut", 0.7),
        ],
    },
    Proposed {
        name: "Practice Drive",
        board: [Pedal::Gate, Pedal::Drive, Pedal::Comp, Pedal::Eq, Pedal::Cab, Pedal::Delay, Pedal::Chorus],
        set: &[
            ("gate_on", 1.0),
            ("drive_on", 1.0), ("drive_drive", 0.4), ("drive_tight", 1.0), ("drive_blend", 0.35),
            ("comp_on", 1.0), ("comp_ratio", 0.0),
            ("cab_on", 1.0), ("cab_mix", 1.0), ("cab_level", 0.0), ("cab_type", 1.0), ("cab_enclosure", 0.0),
            ("cab_mic", 0.0),
        ],
    },
];

/// A preset's values as a preset file holds them: its board's slots, then the parameters it sets.
fn values(p: &Proposed) -> BTreeMap<String, f32> {
    let slots = p.board.iter().enumerate().map(|(slot, pedal)| (format!("board_slot_{slot}"), *pedal as u8 as f32));
    slots.chain(p.set.iter().map(|&(key, value)| (key.to_owned(), value))).collect()
}

#[test]
fn every_proposed_board_is_a_valid_board_in_the_proposed_order() {
    for p in PROPOSED {
        let (layout, _) = board_from_values(&values(p)).unwrap_or_else(|| panic!("{}: not a valid board", p.name));
        assert_eq!(layout.order.map(|pedal| pedal as u8), p.board.map(|pedal| pedal as u8), "{}", p.name);
        assert!(layout.path_b.iter().all(|&b| !b), "{}: factory presets are one path", p.name);
    }
}

#[test]
fn every_key_is_a_live_parameter_and_none_is_retired_kept_or_a_board_key() {
    let ids: BTreeSet<String> = BassPedalboardParams::default().param_map().into_iter().map(|(id, _, _)| id).collect();
    for p in PROPOSED {
        for &(key, value) in p.set {
            assert!(ids.contains(key), "{}: {key} is not a parameter", p.name);
            assert!(!RETIRED.contains(&key), "{}: {key} is retired", p.name);
            assert!(!KEPT.contains(&key), "{}: {key} is left alone by loading", p.name);
            assert!(!key.starts_with("board_"), "{}: {key} is a board key", p.name);
            assert!(value.is_finite(), "{}: {key} is not finite", p.name);
        }
    }
}

#[test]
fn names_are_unique_and_save_as_files() {
    let mut seen = BTreeSet::new();
    for p in PROPOSED {
        assert!(seen.insert(p.name), "{} is named twice", p.name);
        assert!(sanitize(p.name).is_some(), "{} is not a file name", p.name);
    }
}
