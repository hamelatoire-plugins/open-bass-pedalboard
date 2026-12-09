//! Scenes: eight saved states, each the footswitches and the board's order, recalled together
//! (ADR 0061).
//!
//! Knob values are not part of a scene yet. The engine reads each knob once per block as a
//! step, and a large knob step clicks (`a_knob_step_is_louder_than_a_scene_of_footswitches`),
//! so a scene uses only the fades the board already has: each footswitch fades over 10 ms, and
//! an order change fades the output (`SWAP_FADE_MS`). A knob ramp is its own decision (ADR 0061).
//!
//! The bank is saved with the session, in the `scenes` persist key, as JSON. The audio thread
//! never reads it.

use crate::chain::{self, Layout, Pedal};
use crate::BassPedalboardParams;
use nice_plug::prelude::ParamSetter;
use serde_json::{json, Value};

/// How many scenes the bank holds, and the header's buttons.
pub const SCENES: usize = 8;

/// The pedals whose footswitch a scene holds. The tuner isn't a sound, and the Split and Merge
/// switch the paths at once without a fade, so they stay as they are.
fn switched(pedal: Pedal) -> bool {
    !matches!(pedal, Pedal::Tuner | Pedal::Split | Pedal::Merge)
}

/// A state of the board: which pedals are on, and the order and paths. Also what A/B holds (ADR 0066).
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    /// The pedals whose footswitch is on, of those a scene holds.
    pub on: Vec<Pedal>,
    pub layout: Layout,
}

impl Snapshot {
    /// The board as it is now.
    pub fn capture(params: &BassPedalboardParams) -> Self {
        let on = Pedal::ALL.iter().copied().filter(|&p| switched(p) && params.on(p).value()).collect();
        Self { on, layout: params.order.layout() }
    }

    /// Whether the board is this state.
    pub fn matches(&self, params: &BassPedalboardParams) -> bool {
        *self == Self::capture(params)
    }

    /// Makes the board this state. The footswitches go through the host, one gesture each, and
    /// the order is one change, which fades the output (`set_order`).
    pub fn recall(&self, params: &BassPedalboardParams, setter: &ParamSetter) {
        for pedal in Pedal::ALL.iter().copied().filter(|&p| switched(p)) {
            let want = self.on.contains(&pedal);
            let param = params.on(pedal);
            if param.value() != want {
                setter.begin_set_parameter(param);
                setter.set_parameter(param, want);
                setter.end_set_parameter(param);
            }
        }
        params.order.set_layout(&self.layout);
    }
}

/// The scene as JSON: the pedals on, by number, and the board's saved form (`chain::to_indices`).
fn scene_json(s: &Snapshot) -> Value {
    json!({ "on": s.on.iter().map(|&p| p as u8).collect::<Vec<u8>>(), "order": chain::to_indices(&s.layout) })
}

/// A scene from its JSON, or `None` if it's damaged, names a pedal a scene doesn't hold, or
/// isn't a board.
fn scene_from(v: &Value) -> Option<Snapshot> {
    let on = v
        .get("on")?
        .as_array()?
        .iter()
        .map(|n| n.as_u64().and_then(|n| u8::try_from(n).ok()).and_then(Pedal::from_index))
        .collect::<Option<Vec<Pedal>>>()?;
    if on.iter().any(|&p| !switched(p)) {
        return None;
    }
    let order = v
        .get("order")?
        .as_array()?
        .iter()
        .map(|n| n.as_u64().and_then(|n| u8::try_from(n).ok()))
        .collect::<Option<Vec<u8>>>()?;
    Some(Snapshot { on, layout: chain::from_indices(&order)? })
}

/// The eight scenes, each empty or holding a state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bank {
    pub scenes: [Option<Snapshot>; SCENES],
}

impl Bank {
    /// The bank from the session's text. Empty or damaged text is an empty bank, and a
    /// damaged scene is an empty scene, so the rest still load.
    pub fn from_json(text: &str) -> Self {
        let mut bank = Self::default();
        if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(text) {
            for (slot, item) in bank.scenes.iter_mut().zip(&items) {
                *slot = scene_from(item);
            }
        }
        bank
    }

    pub fn to_json(&self) -> String {
        Value::Array(self.scenes.iter().map(|s| s.as_ref().map_or(Value::Null, scene_json)).collect()).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chain::{moved, Layout, Pedal};
    use crate::pedals::{Board, Settings};
    use nice_plug::prelude::*;

    /// Sets a parameter the way a host does, without a host.
    fn set<P: Param>(param: &P, value: P::Plain) {
        // SAFETY: the parameter outlives the call, and nothing else reads it meanwhile.
        unsafe { param.as_ptr()._internal_set_normalized_value(param.preview_normalized(value)) };
    }

    /// A board with drive and delay on, the order moved, and the delay's knob turned.
    fn busy() -> BassPedalboardParams {
        let params = BassPedalboardParams::default();
        set(&params.drive.on, true);
        set(&params.delay.on, true);
        set(&params.comp.on, true);
        params.order.set_layout(&moved(&Layout::default(), 6, 0));
        params
    }

    #[test]
    fn a_snapshot_captures_the_footswitches_and_the_order() {
        let params = busy();
        let snap = Snapshot::capture(&params);
        assert_eq!(snap.on, vec![Pedal::Comp, Pedal::Drive, Pedal::Delay]);
        assert_eq!(snap.layout, params.order.layout());
        assert!(snap.matches(&params));
        set(&params.drive.on, false);
        assert!(!snap.matches(&params), "a footswitch changed since the snapshot");
    }

    #[test]
    fn the_tuner_and_the_split_are_not_in_a_scene() {
        let params = BassPedalboardParams::default();
        set(&params.tuner.on, true);
        set(&params.split.on, true);
        assert!(Snapshot::capture(&params).on.is_empty());
    }

    #[test]
    fn a_bank_survives_a_round_trip_through_json() {
        let mut bank = Bank::default();
        bank.scenes[0] = Some(Snapshot::capture(&busy()));
        let mut split: Layout = [Pedal::Comp, Pedal::Split, Pedal::Drive, Pedal::Oct, Pedal::Merge, Pedal::Eq, Pedal::Delay].into();
        split.path_b[2] = true;
        bank.scenes[5] = Some(Snapshot { on: vec![Pedal::Fuzz], layout: split });
        assert_eq!(Bank::from_json(&bank.to_json()), bank);
    }

    #[test]
    fn empty_or_damaged_text_is_an_empty_bank_and_a_damaged_scene_is_empty_alone() {
        assert_eq!(Bank::from_json(""), Bank::default());
        assert_eq!(Bank::from_json("not json"), Bank::default());
        let mut bank = Bank::default();
        bank.scenes[1] = Some(Snapshot::capture(&busy()));
        let mut text: Value = serde_json::from_str(&bank.to_json()).unwrap();
        text[0] = json!({ "on": [7], "order": [2] }); // the tuner isn't a scene pedal
        text[2] = json!({ "on": [0], "order": [1, 2, 3] }); // not seven slots
        let loaded = Bank::from_json(&text.to_string());
        assert!(loaded.scenes[0].is_none() && loaded.scenes[2].is_none());
        assert_eq!(loaded.scenes[1], bank.scenes[1]);
    }

    /// Runs the board for `seconds` in 512-sample blocks, applying `change` at a block start,
    /// as the plugin does (`set_block`, then `set_order`). Returns the output.
    fn run(seconds: f32, base: &Settings, mut change: impl FnMut(usize, &mut Settings, &mut Board) -> bool) -> Vec<f32> {
        const SR: f32 = 48_000.0;
        let mut board = Board::new(SR);
        let mut s = base.clone();
        board.set_block(&s);
        let n = (seconds * SR) as usize;
        let mut out = Vec::with_capacity(n);
        let mut i = 0;
        while i < n {
            if change(i, &mut s, &mut board) {
                board.set_block(&s);
            }
            for _ in 0..512.min(n - i) {
                let mut x = [0.2 * (std::f32::consts::TAU * 55.0 * i as f32 / SR).sin()];
                board.process(&mut x);
                out.push(x[0]);
                i += 1;
            }
        }
        out
    }

    /// The largest sample-to-sample jump in `x[from..to]`.
    fn max_jump(x: &[f32], from: usize, to: usize) -> f32 {
        x[from..to].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max)
    }

    /// The jump just after `event` against the steady note's jump just before it (1 is no louder).
    fn click_ratio(x: &[f32], event: usize) -> f32 {
        let win = (0.05 * 48_000.0) as usize;
        max_jump(x, event, (event + win).min(x.len())) / max_jump(x, event - win, event).max(1e-9)
    }

    fn drive_on_at_0_2() -> Settings {
        let mut s = Settings::default();
        s.drive.on = true;
        s.drive.drive = 0.2;
        s
    }

    /// A scene's footswitches, turned in one block, fade: no louder than the note itself. The
    /// prototype measured 0.90 for drive off with delay on, and 1.02 with a reorder as well.
    #[test]
    fn a_scene_of_footswitches_fades() {
        let event = 48_000 / 512 * 512;
        let x = run(2.0, &drive_on_at_0_2(), |i, s, _| {
            if i == event {
                s.drive.on = false;
                s.delay.on = true;
                s.delay.mix = 0.3;
                true
            } else {
                false
            }
        });
        let r = click_ratio(&x, event);
        assert!(r.is_finite() && r < 2.0, "click ratio {r}");
    }

    /// The same scene with an order change: the output fades out and back (`SWAP_FADE_MS`).
    #[test]
    fn a_scene_with_an_order_change_fades_the_output() {
        let event = 48_000 / 512 * 512;
        let mut layout = Layout::default();
        layout.order.swap(0, 1);
        let x = run(2.0, &drive_on_at_0_2(), |i, s, b| {
            if i == event {
                s.drive.on = false;
                s.delay.on = true;
                s.delay.mix = 0.3;
                b.set_order(&layout);
                true
            } else {
                false
            }
        });
        let r = click_ratio(&x, event);
        assert!(r.is_finite() && r < 2.0, "click ratio {r}");
        assert!(x.iter().all(|v| v.is_finite()));
    }

    /// Why knobs aren't in a scene: moving drive from 0.2 to 0.9 in one block is a step that
    /// clicks far more than a footswitch scene (the prototype measured 78.6 against 0.90).
    #[test]
    fn a_knob_step_is_louder_than_a_scene_of_footswitches() {
        let event = 48_000 / 512 * 512;
        let x = run(2.0, &drive_on_at_0_2(), |i, s, _| {
            if i == event {
                s.drive.drive = 0.9;
                true
            } else {
                false
            }
        });
        let r = click_ratio(&x, event);
        assert!(r > 5.0, "a knob step should click; click ratio {r}");
    }
}
