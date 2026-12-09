//! A/B comparison of two board states, at matched loudness (ADR 0066).
//!
//! The live board is always one of two slots, A or B. Switching stores the live board in the
//! slot being left, recalls the other slot's footswitches and order (the board's own fades cover
//! those, as for scenes), and sets the output trim so the new state comes out as loud as the
//! last one did. The trim is reached over `MATCH_MS` in the board.
//!
//! Knob values aren't part of a state yet, for the same reason as scenes (`scenes.rs`).
//! The slots are held in the editor, not saved with the session.

use crate::scenes::Snapshot;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Slot {
    #[default]
    A,
    B,
}

impl Slot {
    fn index(self) -> usize {
        self as usize
    }

    pub fn other(self) -> Slot {
        match self {
            Slot::A => Slot::B,
            Slot::B => Slot::A,
        }
    }
}

/// The A/B state the editor holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Compare {
    slots: [Option<Snapshot>; 2],
    /// The output level each slot was last heard at, before the trim, in dB.
    raw_db: [Option<f32>; 2],
    active: Slot,
    /// The trim on the live board, in dB.
    trim_db: f32,
    /// Whether the last switch matched the level, or the target hadn't been heard yet.
    matched: bool,
}

impl Compare {
    pub fn active(&self) -> Slot {
        self.active
    }

    pub fn is_filled(&self, slot: Slot) -> bool {
        self.slots[slot.index()].is_some()
    }

    pub fn trim_db(&self) -> f32 {
        self.trim_db
    }

    /// Whether the last switch matched loudness. False when the state had never been heard, so
    /// its trim is 0.
    pub fn matched(&self) -> bool {
        self.matched
    }

    /// Records the live board's level, so the slot it's in stays current.
    pub fn note_level(&mut self, level_db: f32) {
        self.raw_db[self.active.index()] = Some(level_db);
    }

    /// Switches the live board to `to`. Returns the state to recall, or `None` when there is
    /// nothing to recall: `to` is the live slot already, or it was empty and now holds a copy of
    /// the live board, which is still playing.
    pub fn switch(&mut self, to: Slot, live: Snapshot, level_db: f32) -> Option<Snapshot> {
        if to == self.active {
            return None;
        }
        let from = self.active;
        // The level the player was hearing: the board's measure plus the trim it had.
        let heard = level_db + self.trim_db;
        self.slots[from.index()] = Some(live.clone());
        self.raw_db[from.index()] = Some(level_db);
        self.active = to;
        match (self.slots[to.index()].clone(), self.raw_db[to.index()]) {
            (None, _) => {
                self.slots[to.index()] = Some(live);
                self.raw_db[to.index()] = Some(level_db);
                None
            }
            (Some(state), Some(raw)) => {
                self.trim_db = heard - raw;
                self.matched = true;
                Some(state)
            }
            (Some(state), None) => {
                self.trim_db = 0.0;
                self.matched = false;
                Some(state)
            }
        }
    }

    /// Copies the live board into the other slot, overwriting it.
    pub fn copy_to_other(&mut self, live: Snapshot, level_db: f32) {
        let other = self.active.other().index();
        self.slots[other] = Some(live);
        self.raw_db[other] = Some(level_db);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chain::{Layout, Pedal};
    use crate::pedals::{Board, Settings};

    fn state(pedal: Pedal) -> Snapshot {
        Snapshot { on: vec![pedal], layout: Layout::default() }
    }

    #[test]
    fn switching_to_an_unheard_state_copies_the_live_one_and_changes_nothing() {
        let mut c = Compare::default();
        c.note_level(-20.0);
        assert_eq!(c.switch(Slot::B, state(Pedal::Drive), -20.0), None);
        assert_eq!(c.active(), Slot::B);
        assert!(c.is_filled(Slot::A) && c.is_filled(Slot::B));
        assert_eq!(c.trim_db(), 0.0);
    }

    #[test]
    fn switching_to_a_heard_state_trims_it_to_the_level_last_heard() {
        let mut c = Compare::default();
        // A is live at -20 dB; B was heard at -26 dB before.
        c.note_level(-20.0);
        c.copy_to_other(state(Pedal::Fuzz), -26.0);
        let recall = c.switch(Slot::B, state(Pedal::Drive), -20.0);
        assert_eq!(recall, Some(state(Pedal::Fuzz)));
        assert!((c.trim_db() - 6.0).abs() < 1e-5, "trim {}", c.trim_db());
        assert!(c.matched());
    }

    #[test]
    fn switching_back_returns_the_trim_to_zero() {
        let mut c = Compare::default();
        c.note_level(-20.0);
        c.copy_to_other(state(Pedal::Fuzz), -26.0);
        c.switch(Slot::B, state(Pedal::Drive), -20.0);
        // B is live now, measured at -26 before its trim of +6 dB.
        c.note_level(-26.0);
        c.switch(Slot::A, state(Pedal::Fuzz), -26.0);
        assert!(c.trim_db().abs() < 1e-5, "trim {}", c.trim_db());
    }

    #[test]
    fn a_state_never_heard_gets_no_trim_and_is_flagged() {
        let mut c = Compare::default();
        c.note_level(-20.0);
        c.slots[1] = Some(state(Pedal::Wah)); // filled, but its level was never measured
        let recall = c.switch(Slot::B, state(Pedal::Drive), -20.0);
        assert_eq!(recall, Some(state(Pedal::Wah)));
        assert_eq!(c.trim_db(), 0.0);
        assert!(!c.matched());
    }

    #[test]
    fn switching_to_the_live_slot_does_nothing() {
        let mut c = Compare::default();
        assert_eq!(c.switch(Slot::A, state(Pedal::Drive), -20.0), None);
        assert_eq!(c.active(), Slot::A);
    }

    /// The trim scales the output, and the measure stays before it: the readout is the same
    /// with and without a trim, so the A/B match never measures its own change.
    #[test]
    fn the_trim_scales_the_output_and_not_the_measured_level() {
        const SR: f32 = 48_000.0;
        let sine = |i: usize| 0.2 * (std::f32::consts::TAU * 55.0 * i as f32 / SR).sin();
        let run = |trim: f32| {
            let mut board = Board::new(SR);
            board.set_block(&Settings::default());
            board.set_match_db(trim);
            let mut peak = 0.0f32;
            for i in 0..(1.5 * SR) as usize {
                let mut x = [sine(i)];
                board.process(&mut x);
                // Measured after the trim's 250 ms has settled.
                if i > SR as usize {
                    peak = peak.max(x[0].abs());
                }
            }
            (peak, board.readout().level_db)
        };
        let (untrimmed, level_0) = run(0.0);
        let (trimmed, level_6) = run(6.0);
        assert!((trimmed / untrimmed - 2.0).abs() < 0.02, "peak ratio {}", trimmed / untrimmed);
        assert!((level_6 - level_0).abs() < 0.1, "measured {level_0} then {level_6}");
    }
}
