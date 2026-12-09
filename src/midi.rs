//! MIDI control (ADR 0059): footswitch CCs, MIDI Learn and program change.
//!
//! A lock-free CC table the editor writes (MIDI Learn) and the audio thread reads, a router that
//! turns CC and program-change events into footswitch toggles, expression values and preset
//! loads, and the saved mapping. The mapping is saved with the session under `midi-map`, as
//! `(cc, target code)` pairs, through `PersistentField` so loading a session fills the table.
//!
//! `process` only reads the table and the events: no allocation, no lock.

use crate::chain::Pedal;
use crate::pedals::Settings;
use nice_plug::params::persist::PersistentField;
use nice_plug::prelude::NoteEvent;
use std::sync::atomic::{AtomicU32, Ordering};

/// The CC numbers a mapping can use (0..128).
pub const CCS: usize = 128;

/// The target code of the expression source (ADR 0060). Footswitches are `pedal number + 1`,
/// so this sits well above them; both are saved, so the numbers are permanent.
pub const EXPRESSION_CODE: u32 = 0x100;

/// What a learned CC controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// A pedal's footswitch: each rising edge across the half-way point toggles the pedal.
    Footswitch(Pedal),
    /// The expression source: the CC's value replaces the expression parameter (ADR 0060).
    Expression,
}

impl Target {
    /// The number saved in the mapping.
    pub fn code(self) -> u32 {
        match self {
            Target::Footswitch(pedal) => pedal as u32 + 1,
            Target::Expression => EXPRESSION_CODE,
        }
    }

    /// The target a saved number stands for, or `None` for a number this version doesn't know.
    pub fn from_code(code: u32) -> Option<Self> {
        if code == EXPRESSION_CODE {
            return Some(Target::Expression);
        }
        footswitch_pedals().find(|p| *p as u32 + 1 == code).map(Target::Footswitch)
    }
}

/// The pedals that have a footswitch to learn: every pedal but the built-in tuner, which has none.
pub fn footswitch_pedals() -> impl Iterator<Item = Pedal> {
    Pedal::ALL.iter().copied().filter(|p| *p != Pedal::Tuner)
}

/// The footswitch of a pedal in the settings, or `None` for a pedal without one.
pub fn footswitch(settings: &mut Settings, pedal: Pedal) -> Option<&mut bool> {
    Some(match pedal {
        Pedal::Comp => &mut settings.comp.on,
        Pedal::Oct => &mut settings.oct.on,
        Pedal::Drive => &mut settings.drive.on,
        Pedal::Filter => &mut settings.filter.on,
        Pedal::Chorus => &mut settings.chorus.on,
        Pedal::Delay => &mut settings.delay.on,
        Pedal::Eq => &mut settings.eq.on,
        Pedal::Tuner => return None,
        Pedal::Di => &mut settings.di.on,
        Pedal::Multiband => &mut settings.multiband.on,
        Pedal::Synth => &mut settings.synth.on,
        Pedal::Fuzz => &mut settings.fuzz.on,
        Pedal::Gate => &mut settings.gate.on,
        Pedal::Phaser => &mut settings.phaser.on,
        Pedal::Flanger => &mut settings.flanger.on,
        Pedal::Tremolo => &mut settings.tremolo.on,
        Pedal::Reverb => &mut settings.reverb.on,
        Pedal::Wah => &mut settings.wah.on,
        Pedal::Freeze => &mut settings.freeze.on,
        Pedal::Crush => &mut settings.bitcrusher.on,
        Pedal::Split => &mut settings.split.on,
        Pedal::Merge => &mut settings.merge.on,
        Pedal::Nam => &mut settings.nam.on,
        Pedal::Cab => &mut settings.cab.on,
        Pedal::Pitch => &mut settings.pitch.on,
        Pedal::Overdrive => &mut settings.overdrive.on,
    })
}

/// Flips each footswitch whose bit is set in `toggles` (bit = pedal number). The toggle is kept
/// on the audio thread and xor'd with the pedal's own switch, so a press always changes what
/// you hear, whichever side (host, editor or MIDI) it came from last.
pub fn apply_toggles(settings: &mut Settings, toggles: u32) {
    for pedal in footswitch_pedals() {
        if toggles & (1 << pedal as u32) != 0 {
            if let Some(on) = footswitch(settings, pedal) {
                *on = !*on;
            }
        }
    }
}

/// Lock-free CC table. The editor writes it on Learn; the audio thread only reads.
pub struct MidiTable {
    slots: [AtomicU32; CCS],
}

impl Default for MidiTable {
    fn default() -> Self {
        Self::new()
    }
}

impl MidiTable {
    pub fn new() -> Self {
        Self { slots: std::array::from_fn(|_| AtomicU32::new(0)) }
    }

    /// Learn a CC for a target. A target has one CC, so any earlier CC for it is forgotten.
    pub fn learn(&self, cc: u8, target: Target) {
        for slot in &self.slots {
            if slot.load(Ordering::Relaxed) == target.code() {
                slot.store(0, Ordering::Relaxed);
            }
        }
        self.slots[cc as usize].store(target.code(), Ordering::Relaxed);
    }

    /// Forget a CC.
    pub fn clear(&self, cc: u8) {
        self.slots[cc as usize].store(0, Ordering::Relaxed);
    }

    /// The target a CC controls, or `None` if it's unmapped. Allocation-free and lock-free.
    pub fn lookup(&self, cc: u8) -> Option<Target> {
        Target::from_code(self.slots[cc as usize].load(Ordering::Relaxed))
    }

    /// Every mapped CC as `(cc, target code)`, for saving. Editor side, so it may allocate.
    pub fn entries(&self) -> Vec<(u8, u32)> {
        (0..CCS)
            .filter_map(|cc| {
                let code = self.slots[cc].load(Ordering::Relaxed);
                (code != 0).then_some((cc as u8, code))
            })
            .collect()
    }

    /// Replaces the whole table with saved entries. Codes this version doesn't know are dropped,
    /// so a session from a newer version still loads.
    pub fn set_entries(&self, entries: &[(u8, u32)]) {
        for slot in &self.slots {
            slot.store(0, Ordering::Relaxed);
        }
        for &(cc, code) in entries {
            if let (Some(_), true) = (Target::from_code(code), (cc as usize) < CCS) {
                self.slots[cc as usize].store(code, Ordering::Relaxed);
            }
        }
    }
}

/// The table as a saved session field. Loading a session calls `set`, which fills the table
/// the audio thread reads; saving calls `map`, which reads it back out. Derefs to the table.
#[derive(Default)]
pub struct MidiMap(MidiTable);

impl std::ops::Deref for MidiMap {
    type Target = MidiTable;

    fn deref(&self) -> &MidiTable {
        &self.0
    }
}

impl<'a> PersistentField<'a, Vec<(u8, u32)>> for MidiMap {
    fn set(&self, new_value: Vec<(u8, u32)>) {
        self.0.set_entries(&new_value);
    }

    fn map<F, R>(&self, f: F) -> R
    where
        F: Fn(&Vec<(u8, u32)>) -> R,
    {
        f(&self.0.entries())
    }
}

/// What the router asks for. The audio thread acts on the toggles and the expression value;
/// a preset load is handed to the editor, which does the file work (ADR 0059).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    /// A footswitch toggled: the pedal's number, and whether it is now on.
    Toggle { pedal: Pedal, on: bool },
    /// The expression CC moved, 0 to 1.
    Expression(f32),
    /// Program change: the index of the user preset to load.
    LoadPreset(u8),
}

/// The audio-thread side: the footswitch state and each CC's last side of the half-way point.
pub struct Router {
    /// Whether each CC was at or above the half-way point last time it arrived.
    high: [bool; CCS],
    /// The footswitch toggles, one bit per pedal number. Read by `apply_toggles`.
    pub toggles: u32,
}

impl Default for Router {
    fn default() -> Self {
        Self::new()
    }
}

impl Router {
    pub fn new() -> Self {
        Self { high: [false; CCS], toggles: 0 }
    }

    /// Turns one event into an action, if the mapping or the event asks for one. Allocation-free.
    pub fn route<S>(&mut self, table: &MidiTable, event: &NoteEvent<S>) -> Option<Action> {
        match *event {
            NoteEvent::MidiCC { cc, value, .. } => {
                let target = table.lookup(cc)?;
                match target {
                    Target::Footswitch(pedal) => {
                        // MIDI says 64 and up is "on". Toggle only on the rising edge, so a held
                        // pedal sending 127 again doesn't flip back.
                        let high = value >= 64.0 / 127.0;
                        let rising = high && !self.high[cc as usize];
                        self.high[cc as usize] = high;
                        if !rising {
                            return None;
                        }
                        let bit = 1 << pedal as u32;
                        self.toggles ^= bit;
                        Some(Action::Toggle { pedal, on: self.toggles & bit != 0 })
                    }
                    Target::Expression => Some(Action::Expression(value)),
                }
            }
            NoteEvent::MidiProgramChange { program, .. } => Some(Action::LoadPreset(program)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cc<S>(cc: u8, value: f32) -> NoteEvent<S> {
        NoteEvent::MidiCC { timing: 0, channel: 0, cc, value }
    }

    #[test]
    fn learned_cc_is_expression_and_unmapped_cc_does_nothing() {
        let table = MidiTable::new();
        let mut router = Router::new();
        table.learn(11, Target::Expression);
        assert_eq!(router.route::<()>(&table, &cc(11, 0.5)), Some(Action::Expression(0.5)));
        assert_eq!(router.route::<()>(&table, &cc(12, 1.0)), None);
        table.clear(11);
        assert_eq!(router.route::<()>(&table, &cc(11, 1.0)), None);
    }

    #[test]
    fn a_target_has_one_cc_so_learning_again_moves_it() {
        let table = MidiTable::new();
        table.learn(80, Target::Footswitch(Pedal::Wah));
        table.learn(81, Target::Footswitch(Pedal::Wah));
        assert_eq!(table.lookup(80), None);
        assert_eq!(table.lookup(81), Some(Target::Footswitch(Pedal::Wah)));
    }

    #[test]
    fn footswitch_toggles_on_rising_edge_only() {
        let table = MidiTable::new();
        let mut router = Router::new();
        table.learn(80, Target::Footswitch(Pedal::Delay));
        let seq = [127.0, 127.0, 0.0, 127.0, 0.0];
        let got: Vec<Option<Action>> = seq.iter().map(|&v| router.route::<()>(&table, &cc(80, v / 127.0))).collect();
        let delay = Pedal::Delay;
        assert_eq!(
            got,
            vec![
                Some(Action::Toggle { pedal: delay, on: true }),
                None,
                None,
                Some(Action::Toggle { pedal: delay, on: false }),
                None,
            ]
        );
    }

    #[test]
    fn toggles_flip_the_pedal_in_the_settings() {
        // Each block starts from the saved settings, as `process` does, then the toggles apply.
        let mut router = Router::new();
        let table = MidiTable::new();
        table.learn(70, Target::Footswitch(Pedal::Wah));
        router.route::<()>(&table, &cc(70, 1.0));
        let mut settings = Settings::default();
        apply_toggles(&mut settings, router.toggles);
        assert!(settings.wah.on);
        router.route::<()>(&table, &cc(70, 0.0));
        router.route::<()>(&table, &cc(70, 1.0));
        let mut settings = Settings::default();
        apply_toggles(&mut settings, router.toggles);
        assert!(!settings.wah.on, "the second press turns it back off");
        router.route::<()>(&table, &cc(70, 0.0));
        router.route::<()>(&table, &cc(70, 1.0));
        let mut settings = Settings::default();
        apply_toggles(&mut settings, router.toggles);
        assert!(settings.wah.on, "the third press turns it on again");
    }

    #[test]
    fn the_tuner_has_no_footswitch_to_learn() {
        assert!(footswitch_pedals().all(|p| p != Pedal::Tuner));
        assert_eq!(Target::from_code(Pedal::Tuner as u32 + 1), None);
    }

    #[test]
    fn program_change_maps_to_a_preset_index() {
        let table = MidiTable::new();
        let mut router = Router::new();
        let event: NoteEvent<()> = NoteEvent::MidiProgramChange { timing: 0, channel: 0, program: 7 };
        assert_eq!(router.route(&table, &event), Some(Action::LoadPreset(7)));
    }

    #[test]
    fn routing_never_allocates() {
        let table = MidiTable::new();
        table.learn(1, Target::Footswitch(Pedal::Comp));
        table.learn(11, Target::Expression);
        let mut router = Router::new();
        let events: Vec<NoteEvent<()>> = (0..1_000)
            .map(|i| {
                if i % 50 == 0 {
                    NoteEvent::MidiProgramChange { timing: 0, channel: 0, program: 1 }
                } else {
                    cc((i % 128) as u8, (i % 128) as f32 / 127.0)
                }
            })
            .collect();
        nice_assert_no_alloc::assert_no_alloc(|| {
            let mut hits = 0;
            for event in &events {
                if router.route(&table, event).is_some() {
                    hits += 1;
                }
            }
            assert!(hits > 0);
        });
    }

    #[test]
    fn saved_mapping_round_trips_through_the_session() {
        let map = MidiMap::default();
        map.learn(7, Target::Expression);
        map.learn(64, Target::Footswitch(Pedal::Chorus));
        map.learn(127, Target::Footswitch(Pedal::Crush));
        let saved = serde_json::to_string(&map.map(|e: &Vec<(u8, u32)>| e.clone())).unwrap();
        let loaded: Vec<(u8, u32)> = serde_json::from_str(&saved).unwrap();

        let back = MidiMap::default();
        back.set(loaded);
        assert_eq!(back.entries(), map.entries());
    }

    #[test]
    fn an_unknown_code_in_a_saved_session_is_dropped() {
        let table = MidiTable::new();
        table.set_entries(&[(3, 999), (4, Target::Expression.code())]);
        assert_eq!(table.entries(), vec![(4, EXPRESSION_CODE)]);
    }
}
