//! Sessions and presets across versions (ADR 0070). Test-only: nothing here ships.
//!
//! These are the always-on checks: the saved session keys are pinned, every `order` form a
//! release has written decodes, a session holding only an old `order` loads the rest as
//! defaults, and widths load by effect index. The per-release golden fixtures that ADR 0070
//! recommends (a session written by each tag, loaded here) are not generated yet.

use crate::chain::{self, Pedal, KINDS};
use crate::BassPedalboardParams;
use nice_plug::prelude::*;

/// Every key a session holds outside the parameters, as v0.6.0 saves them. A key renamed or
/// dropped by a later change fails here before it silently loses a user's board.
const SESSION_KEYS: [&str; 7] = ["board-page", "ir-path", "midi-map", "nam-path", "order", "user-preset", "widths"];

#[test]
fn the_session_keys_are_pinned() {
    let saved = BassPedalboardParams::default().serialize_fields();
    // New keys may be added (`scenes`, ADR 0061); every pinned key must still be saved.
    let keys: Vec<&str> = saved.keys().map(String::as_str).collect();
    for key in SESSION_KEYS {
        assert!(keys.contains(&key), "{key} is no longer saved: {keys:?}");
    }
}

/// The `order` forms that have been written: version 1 (seven numbers, v0.2.0 to v0.3.0),
/// version 2 (`2`, then seven numbers with 32 added on path B, v0.4.0 on) and damaged ones.
#[test]
fn every_order_form_that_was_ever_written_decodes_as_expected() {
    let v1: Vec<u8> = vec![6, 0, 1, 2, 3, 4, 5];
    let layout = chain::from_indices(&v1).expect("version 1 loads");
    assert_eq!(layout.order[0], Pedal::Eq);
    assert!(chain::paths_of(&layout.order).is_none());
    assert_eq!(chain::to_indices(&layout), v1, "a path-free board is still written as version 1");

    let v2: Vec<u8> = vec![2, 6, 0, 1, 2 + 32, 3, 4, 5];
    let layout = chain::from_indices(&v2).expect("version 2 loads");
    assert!(layout.path_b[3], "entry 2+32 is path B");
    assert_eq!(chain::to_indices(&layout), v2);

    // Version 2 with a repeated effect, a short list or a number no effect has: no board.
    for bad in [vec![2, 6, 6, 1, 2, 3, 4, 5], vec![6, 0, 1], vec![6, 0, 1, 2, 3, 4, 99], vec![]] {
        assert!(chain::from_indices(&bad).is_none(), "{bad:?}");
    }
}

/// A session that holds an old `order` (version 1) and nothing else loads its board and gives
/// every other key its default, with no panic. An unknown key is ignored.
#[test]
fn a_session_with_only_the_old_order_loads_the_rest_as_defaults() {
    let mut saved = BassPedalboardParams::default().serialize_fields();
    saved.retain(|k, _| k == "order");
    saved.insert("order".to_owned(), "[6,0,1,2,3,4,5]".to_owned());
    saved.insert("future-thing".to_owned(), "1.0".to_owned());
    let loaded = BassPedalboardParams::default();
    loaded.deserialize_fields(&saved);
    assert_eq!(loaded.order.get()[0], Pedal::Eq);
    assert!(loaded.widths.is_default());
    assert_eq!(loaded.user_preset.read().unwrap().as_str(), "");
}

/// Widths are saved by effect index. A list shorter than `KINDS` (a session from before the
/// newest effects) loads the rest as defaults. A longer list (a session from a future version)
/// resets every width, which the ADR records as the one loss.
#[test]
fn widths_load_by_effect_index_and_a_longer_list_is_lost() {
    let mut saved = BassPedalboardParams::default().serialize_fields();
    saved.insert("widths".to_owned(), "[3.0,1.0,1.0]".to_owned());
    let short = BassPedalboardParams::default();
    short.deserialize_fields(&saved);
    let w = short.widths.get();
    assert_eq!(w[0], 3.0);
    assert_eq!(w[KINDS - 1], 1.0);

    let mut longer = vec![1.5f32; KINDS + 3];
    longer[0] = 2.0;
    saved.insert("widths".to_owned(), serde_json::to_string(&longer).unwrap());
    let future = BassPedalboardParams::default();
    future.deserialize_fields(&saved);
    assert!(future.widths.is_default(), "a list longer than KINDS resets every width");
}

/// The hidden ids of replaced controls are kept for good (ADR 0070), so there are at least 19.
#[test]
fn replaced_controls_stay_as_hidden_parameters() {
    let params = BassPedalboardParams::default();
    let map = params.param_map();
    let hidden = map.iter().filter(|(_, ptr, _)| unsafe { ptr.flags() }.contains(ParamFlags::HIDDEN)).count();
    assert!(hidden >= 19, "the hidden set is {hidden}, expected at least 19");
}
