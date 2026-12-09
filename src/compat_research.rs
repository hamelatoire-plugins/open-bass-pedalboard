//! Test-only research prototype for ADR 0070 (sessions and presets across versions).
//! It doesn't ship: `lib.rs` registers it under `#[cfg(test)]`. It pins the saved keys,
//! decodes the `order` forms by hand and checks what a missing or unknown key does.

use crate::chain::{self, Pedal, KINDS};
use crate::BassPedalboardParams;
use nice_plug::prelude::*;

/// Every key a session holds outside the parameters, as v0.6.0 saves them. A key renamed or
/// dropped by a later change fails here before it silently loses a user's board.
const SESSION_KEYS: [&str; 6] = ["board-page", "ir-path", "nam-path", "order", "user-preset", "widths"];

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
/// version 2 (`2`, then seven numbers with 32 added on path B, v0.4.0 on) and a damaged one.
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

    // Version 2 with a repeated effect, a short list or a number no effect has: the default board.
    for bad in [vec![2, 6, 6, 1, 2, 3, 4, 5], vec![6, 0, 1], vec![6, 0, 1, 2, 3, 4, 99], vec![]] {
        assert!(chain::from_indices(&bad).is_none(), "{bad:?}");
    }
}

/// A session that holds an old `order` (version 1) and nothing else must load its board and
/// give every other key its default, without a panic or a warning the user sees.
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
/// newest effects) loads the rest even; a list longer (a session from a future version) loads
/// every width even, which loses the user's widths. This test documents the second case.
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

/// Measurements for the ADR: how many parameters a session can name, and how many are hidden.
#[test]
fn print_the_parameter_inventory_for_the_adr() {
    let params = BassPedalboardParams::default();
    let map = params.param_map();
    let hidden = map.iter().filter(|(_, ptr, _)| unsafe { ptr.flags() }.contains(ParamFlags::HIDDEN)).count();
    let saved_bytes: usize = params.serialize_fields().values().map(String::len).sum();
    eprintln!("compat: params={} hidden={} visible={} session_keys={} session_bytes={}", map.len(), hidden, map.len() - hidden, SESSION_KEYS.len(), saved_bytes);
    assert!(hidden >= 19, "the v0.6.0 hidden set is 19 at least");
}
