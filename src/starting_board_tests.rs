//! The starting board (ADR 0054). Test-only: pins the order new sessions start with.

use crate::chain::{Layout, Pedal, DEFAULT_ORDER};

/// ADR 0054 keeps the starting board as it is: dynamics, octave, distortion, filter,
/// modulation, time, EQ. Changing it changes every new session, so it fails here first.
#[test]
fn the_starting_board_is_dynamics_octave_drive_filter_chorus_delay_eq() {
    assert_eq!(DEFAULT_ORDER, [Pedal::Comp, Pedal::Oct, Pedal::Drive, Pedal::Filter, Pedal::Chorus, Pedal::Delay, Pedal::Eq]);
    let layout: Layout = DEFAULT_ORDER.into();
    assert!(layout.path_b.iter().all(|b| !b), "the starting board is all on path A");
}
