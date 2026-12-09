//! MIDI control research (ADR 0059). Test-only prototypes: nothing here is in the plugin.
//!
//! A lock-free CC table the editor writes (MIDI Learn) and the audio thread reads, a router that
//! turns CC and program-change events into knob moves, footswitch toggles and preset loads, and
//! a JSON round trip for the saved mappings. None of it touches `process` beyond reading events.

use nice_plug::prelude::NoteEvent;
use std::sync::atomic::{AtomicU32, Ordering};

/// The CC numbers a mapping can use (0..128).
pub const CCS: usize = 128;
/// The most targets a mapping can hold (a target is one knob or one footswitch).
pub const MAX_TARGETS: usize = 64;

/// Bit 16 of a table entry marks a footswitch; the low bits are the target plus one (0 is empty).
const FOOTSWITCH: u32 = 1 << 16;

/// What a CC does once it's learned.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    /// A knob: the target takes the CC's normalised value (0..1).
    Set { target: usize, value: f32 },
    /// A footswitch: the target toggles on each rising edge across the MIDI half-way point.
    Toggle { target: usize, on: bool },
    /// A preset load (program change), by the user preset's index.
    LoadPreset { index: u8 },
}

/// Lock-free CC table. The editor writes it on Learn; the audio thread only reads.
pub struct CcMap {
    slots: [AtomicU32; CCS],
}

impl Default for CcMap {
    fn default() -> Self {
        Self::new()
    }
}

impl CcMap {
    pub fn new() -> Self {
        Self { slots: std::array::from_fn(|_| AtomicU32::new(0)) }
    }

    /// Learn a CC for a knob or footswitch target. Replaces any earlier mapping of that CC.
    pub fn learn(&self, cc: u8, target: usize, footswitch: bool) {
        assert!(target < MAX_TARGETS);
        let bits = (target as u32 + 1) | if footswitch { FOOTSWITCH } else { 0 };
        self.slots[cc as usize].store(bits, Ordering::Relaxed);
    }

    /// Forget a CC.
    pub fn clear(&self, cc: u8) {
        self.slots[cc as usize].store(0, Ordering::Relaxed);
    }

    /// The target and whether it's a footswitch, or `None` if the CC is unmapped.
    pub fn lookup(&self, cc: u8) -> Option<(usize, bool)> {
        let bits = self.slots[cc as usize].load(Ordering::Relaxed);
        let target = bits & 0xffff;
        if target == 0 {
            None
        } else {
            Some(((target - 1) as usize, bits & FOOTSWITCH != 0))
        }
    }

    /// Every mapped CC, for saving: (cc, target, footswitch). Editor side, so it may allocate.
    pub fn entries(&self) -> Vec<(u8, usize, bool)> {
        (0..CCS as u8)
            .filter_map(|cc| self.lookup(cc).map(|(t, fs)| (cc, t, fs)))
            .collect()
    }
}

/// The audio-thread side: footswitch state is kept here, not in the shared table.
pub struct Router {
    /// Whether each footswitch target is on, as the router last set it.
    on: [bool; MAX_TARGETS],
    /// Whether each CC was at or above the half-way point last time it arrived.
    high: [bool; CCS],
}

impl Default for Router {
    fn default() -> Self {
        Self::new()
    }
}

impl Router {
    pub fn new() -> Self {
        Self { on: [false; MAX_TARGETS], high: [false; CCS] }
    }

    /// Turn one event into an action, if it's one this router handles. Allocation-free.
    pub fn route(&mut self, map: &CcMap, event: &NoteEvent<()>) -> Option<Action> {
        match *event {
            NoteEvent::MidiCC { cc, value, .. } => {
                let (target, footswitch) = map.lookup(cc)?;
                if footswitch {
                    // MIDI says 64 and up is "on". Toggle only on the rising edge, so a held
                    // pedal sending 127 again doesn't flip back.
                    let high = value >= 64.0 / 127.0;
                    let rising = high && !self.high[cc as usize];
                    self.high[cc as usize] = high;
                    if rising {
                        self.on[target] = !self.on[target];
                        Some(Action::Toggle { target, on: self.on[target] })
                    } else {
                        None
                    }
                } else {
                    Some(Action::Set { target, value })
                }
            }
            NoteEvent::MidiProgramChange { program, .. } => {
                Some(Action::LoadPreset { index: program })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn cc(cc: u8, value: f32) -> NoteEvent<()> {
        NoteEvent::MidiCC { timing: 0, channel: 0, cc, value }
    }

    #[test]
    fn learned_cc_sets_its_knob_and_unmapped_cc_does_nothing() {
        let map = CcMap::new();
        let mut router = Router::new();
        map.learn(74, 3, false);
        assert_eq!(
            router.route(&map, &cc(74, 64.0 / 127.0)),
            Some(Action::Set { target: 3, value: 64.0 / 127.0 })
        );
        assert_eq!(router.route(&map, &cc(75, 1.0)), None);
        map.clear(74);
        assert_eq!(router.route(&map, &cc(74, 1.0)), None);
    }

    #[test]
    fn footswitch_toggles_on_rising_edge_only() {
        let map = CcMap::new();
        let mut router = Router::new();
        map.learn(80, 5, true);
        let seq = [127.0, 127.0, 0.0, 127.0, 0.0];
        let got: Vec<Option<Action>> = seq
            .iter()
            .map(|&v| router.route(&map, &cc(80, v / 127.0)))
            .collect();
        assert_eq!(
            got,
            vec![
                Some(Action::Toggle { target: 5, on: true }),
                None,
                None,
                Some(Action::Toggle { target: 5, on: false }),
                None,
            ]
        );
    }

    #[test]
    fn program_change_maps_to_a_preset_index() {
        let map = CcMap::new();
        let mut router = Router::new();
        let event = NoteEvent::MidiProgramChange { timing: 0, channel: 0, program: 7 };
        assert_eq!(router.route(&map, &event), Some(Action::LoadPreset { index: 7 }));
    }

    #[test]
    fn routing_never_allocates() {
        let map = CcMap::new();
        map.learn(1, 0, false);
        map.learn(64, 1, true);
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
                if router.route(&map, event).is_some() {
                    hits += 1;
                }
            }
            assert!(hits > 0);
        });
    }

    #[test]
    fn routing_cost_per_event() {
        // Timing for the write-up. Debug builds are slow, so this only prints; run it with
        // `--release` for the numbers in ADR 0059.
        let map = CcMap::new();
        for cc in 0..32u8 {
            map.learn(cc, cc as usize, cc % 4 == 0);
        }
        let mut router = Router::new();
        let events: Vec<NoteEvent<()>> =
            (0..100_000).map(|i| cc((i % 128) as u8, (i % 127) as f32 / 127.0)).collect();
        let start = Instant::now();
        let mut hits = 0usize;
        for event in &events {
            if router.route(&map, event).is_some() {
                hits += 1;
            }
        }
        let elapsed = start.elapsed();
        println!(
            "midi routing: {} events in {:?} = {:.1} ns/event ({} actions)",
            events.len(),
            elapsed,
            elapsed.as_nanos() as f64 / events.len() as f64,
            hits
        );
        assert!(hits > 0);
    }

    #[test]
    fn saved_mapping_round_trips_through_json() {
        let map = CcMap::new();
        map.learn(7, 0, false); // a knob
        map.learn(64, 1, true); // a footswitch
        map.learn(127, 63, true);
        let saved = serde_json::to_string(&map.entries()).unwrap();
        println!("saved mapping: {} bytes for {} CCs", saved.len(), map.entries().len());
        let loaded: Vec<(u8, usize, bool)> = serde_json::from_str(&saved).unwrap();

        let back = CcMap::new();
        for (cc, target, footswitch) in loaded {
            back.learn(cc, target, footswitch);
        }
        assert_eq!(back.entries(), map.entries());
    }
}
