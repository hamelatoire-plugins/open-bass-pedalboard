---
status: accepted
---

# Scenes: switch several pedals and knobs at once, without a click

Live rigs change a whole sound in one press: the verse has the compressor, the EQ and a clean delay; the chorus adds the chorus and opens the drive; the solo turns the fuzz on and the delay up. A **scene** is a saved set of footswitch states, and optionally knob values, recalled together. This research asks how many scenes there should be, where they are stored (the session or a preset file, ADR 0020), how a switch avoids a click or a level jump (the board already fades on order changes), how a scene behaves with host automation, and what the header looks like. Nothing in the plugin is changed by this ADR. The measurements come from a test-only prototype, `src/scenes_research.rs`, registered in `src/lib.rs` under `#[cfg(test)]`. Run them with `cargo test --lib scenes_research -- --nocapture`.

## Result in one paragraph

Recall the **footswitches** of a scene together and it's inaudible: the per-pedal 10 ms fade and the 5 ms board fade already cover it. Measured, a scene that turns drive off and delay on in the same block has a click ratio of 0.90, the same as the steady note itself, and a scene that also swaps the first two slots reads 1.02. **Knob values are the problem.** The engine reads every knob once per block and applies it as a step, so moving drive from 0.2 to 0.9 in one block reads a click ratio of 78.6, about 80 times the steady note. So a scene should ramp its knob values over a short time (I propose 30 ms) instead of stepping them. I recommend **eight scenes**, stored in the session as a persisted field of full preset-style value maps (the same keys as ADR 0020, without Input and Output), with a row of scene buttons in the header and a save-to-scene action. Scene recall is driven through a single automatable scene-selector parameter, so a host records one event per scene change instead of one per knob.

## Method

- **Prototype.** `src/scenes_research.rs` runs a fresh `Board` at 48 kHz on a 55 Hz bass note at amplitude 0.2, in 512-sample blocks, the size the host sees. At one second the scene is applied at a block boundary, exactly as the plugin does: `Board::set_block` with new `Settings`, and `Board::set_order` for a reorder.
- **Metric: click ratio.** The largest sample-to-sample jump in the 50 ms after the scene, divided by the largest jump in the 50 ms before it. The steady note sets the baseline, so 1 means the change is no louder than the note itself, and a click shows as a clear rise above it.
- **Cases.** Drive on at 0.2 with delay off. Footswitch scene: drive off, delay on at mix 0.3, together. Reorder scene: the footswitch scene plus a swap of the compressor and octaver. Knob scene: drive from 0.2 to 0.9 in one block.

## Measurements

| Case | Click ratio | Reading |
| --- | --- | --- |
| Footswitch scene (drive off, delay on, one block) | 0.90 | No click: the same as the steady note |
| Footswitch scene plus a reorder (comp and octaver swapped) | 1.02 | No click; the output fade covers the swap |
| Knob step, drive 0.2 to 0.9 in one block | **78.6** | A click: the value is applied as a step |

The test prints these with `cargo test --lib scenes_research -- --nocapture`. The footswitch and reorder cases each run one scene at one block, so the numbers are for that case, not a sweep over every pedal.

## Why the knobs step and the switches don't

- **Footswitches fade.** Each pedal's `Fade` moves over 10 ms (`src/dsp.rs`), and a board change fades the output out and back over `SWAP_FADE_MS` = 5 ms (`src/pedals.rs`, `changing_the_order_fades_instead_of_clicking`). A scene that changes several footswitches at once fades them all together, so the sum is smooth.
- **Knobs don't.** `BassPedalboardParams::settings()` reads each knob with `.value()` once per block ("the footswitches and knobs are read once per block; the engine fades the footswitches itself"). The parameters carry 30 ms smoothers, but the engine doesn't read them, so a knob's new value takes effect at the next block edge. A user turning a knob has the same step, and it's small because a hand moves slowly across a block. A scene moves several knobs at once by a large amount, so the step is large.

The fix belongs in the engine, not the scene: a value that changes should move over a few milliseconds per sample, with the step kept for the first block only. That is a change to the knob path for every knob, not just scenes, so it's a decision for its own ADR and not this one. Until then, scenes should not move knobs by a large amount in one step: the recall ramps the values it sets (below).

## Options

**How many scenes**

- **A. Four.** Fits the header at the minimum width (900 pixels) beside the preset menu and RESET. Enough for verse, chorus, solo and one spare. Short for a bigger rig.
- **B. Eight.** Two rows of four, or one row of eight at the default width. Covers most song structures (verse, pre-chorus, chorus, bridge, solo, outro and a clean and a dirty variant). The header gets busier.
- **C. Sixteen or unlimited.** Needs a scene browser, not a header row. Not worth it for a plugin that also holds a board, presets and the tuner.

I recommend **B, eight**, shown as one row at the default width and wrapping at the minimum.

**Where scenes are stored**

- **A. In the session, as a persisted field.** One `#[persist = "scenes"]` field holding eight value maps. Saved with the session like `order` and `widths` (ADR 0013, ADR 0014), so a song's scenes travel with the project. Cost: about 230 parameter values per scene, so roughly 7 KB for eight scenes in the session, which is small. Hosts can't show them, but they don't need to.
- **B. As preset files.** One file per scene, in the presets folder of ADR 0020. Reusable across projects, but each scene is a file the user must find, and a song's scenes don't travel with its session.
- **C. As a parameter per scene.** Each scene's knobs and footswitches as hidden host parameters, so the host saves and automates them. Rejected: it doubles the parameter count (226 becomes roughly 1,900) and the host has no reason to show them.

I recommend **A**: the session, with the same value-map shape as a preset (`values`, by `#[id]`, minus Input and Output), so the code that captures and applies a preset (`preset_menu.rs`, `capture`, `apply_board`) serves a scene too. A preset stays a file a user shares; a scene is part of the session.

**Which values a scene holds**

- **Footswitches and board only.** The smallest scene, and the one the rig player usually means by "scene". Knobs keep their current values.
- **Footswitches, board and knobs.** The full snapshot, like a preset. Each knob ramps to its scene value (below).

I recommend the full snapshot, with an option to store only footswitches and the board, because a verse-to-chorus change usually also moves a knob, and a snapshot that leaves them out makes scenes less useful.

**How a switch avoids a click**

- **Footswitches and board: as now.** The per-pedal 10 ms fade and the 5 ms board fade already cover a scene (measured: 0.90 and 1.02). No new code.
- **Knobs: ramp over 30 ms.** Recall sets a ramp per knob, and the engine moves the value over 30 ms, the same time as the parameter smoothers the hosts already see (`with_smoother(SmoothingStyle::Linear(30.0))`). This needs the engine to read the ramp, not `.value()`, so it's the change described above. **Not measured:** the prototype tests a step only; a ramp has not been built or measured, so its effect on the click ratio is a prediction to check before building.
- **Knobs: step at a block edge.** Simplest, and what the engine does today. Measured click ratio 78.6 for a large move. Rejected for scenes.

I recommend the 30 ms ramp, applied through the smoothers the parameters already carry.

**How a scene interacts with host automation**

- **Recall is a gesture per parameter.** A scene that moves thirty knobs is thirty parameter changes, and the host records each one. That's what the preset path does now (ADR 0020: "Parameters go through the host, one gesture each"). Automating one scene from a track means a burst of events per change.
- **A scene-selector parameter.** One automatable parameter, `scene` (0 to 7), recalled whenever it changes. A host automates a single lane, a MIDI controller maps one knob or pad, and the host records one event per scene change. Each recall is still a set of gestures, but they all come from one change the user made.
- **Automation wins over a stored scene.** If a knob is automated, a recall sets its value, and the automation overwrites it on the next block. That's the host's behaviour and it's the right one: an automated knob is the host's to move.
- **A scene must not be recalled from the audio thread.** The recall is a GUI-thread action, as the preset load is (`apply_board`), so `process` never reads the scene field.

I recommend the **scene-selector parameter** as the automation handle and the scene data in the session, so automating a scene is one lane and a session's scenes stay with it.

**Header UI**

- **A. Eight buttons in a row, and a Save button beside them.** Click a button to recall, Shift-click (or a right-click menu) to save the current board and knobs into that scene. The active scene is highlighted. Fits at the default width; at the minimum width (900 pixels) it wraps to two rows of four, or shrinks the labels to 1 to 8.
- **B. One dropdown, plus Save.** Smaller, but one click more per change, and the current scene isn't visible at a glance. Rejected for a live rig.
- **C. Scene names.** Each button shows the scene's name (verse, chorus) when set, and the number when not. Names come from the preset menu's name field.

I recommend **A with names**: eight numbered buttons, each taking its name when set, and a **Save to scene** action beside them that saves the current state into the selected scene (with a "replace" check, as the preset menu does).

A scene that has been changed since it was recalled shows as edited (a dot), so a player can tell that a knob has moved away from the stored value.

## What was built

- **Eight scenes in the session.** `src/scenes.rs`: a scene holds which footswitches are on (every effect; not the tuner, the Split or the Merge) and the board's order and paths. It's saved with the session in the `scenes` persist key, as JSON, and the audio thread never reads it.
- **Knobs are not in a scene.** The recommendation was a full snapshot with a 30 ms knob ramp. The ramp is an engine change to every knob, which this ADR says needs its own decision, and the brief said switching uses the board's existing fades. So a scene holds only footswitches and order, which the existing fades cover. Adding knobs to scenes waits on that ramp decision.
- **Scene selector parameter.** `scene` (0 for none, 1 to 8) is automatable. A change recalls that scene while the editor is open. The audio thread does not recall scenes, so a host that moves `scene` with the editor closed changes nothing until the editor opens. Recording a scene change through the host works while the editor is open.
- **Header.** A scene bar under the header: buttons 1 to 8 (a dot marks a scene edited since it was saved), and Save, which stores the board into the selected scene. Names aren't built.
- **Click-free.** The footswitches fade over 10 ms and the order changes through the board's 5 ms output fade (`a_scene_of_footswitches_fades`, `a_scene_with_an_order_change_fades_the_output`). `a_knob_step_is_louder_than_a_scene_of_footswitches` records why knobs stay out.

## Consequences

- **A new persisted field** `scenes` (eight value maps) and a selector `scene` parameter. The persisted field needs a version so an older session without it loads with eight empty scenes.
- **Knob ramps touch the engine.** The 30 ms ramp is the one change in the audio path, and it applies to every knob, not just scenes. It needs its own ADR and listening tests on a real bass before it is built. Until then, scene recall ramps nothing and only footswitch-level scenes are safe to ship.
- **Hidden keys in presets** follow ADR 0020: a scene's values use the same parameter `#[id]`s, so the rule that `board_` is reserved still applies, and no parameter may take a scene key.
- **Testing.** A recall test must show that a scene with footswitches and the board, applied in one block, matches the steady click ratio (as `scenes_research` does now), and that a knob ramp keeps the knob step's click ratio under the steady baseline.

## Open questions

- Whether a scene should hold the tuner's mute (it's the one control that's never a sound).
- Whether the 30 ms ramp should apply to every knob by default, which would also fix the user-turn step, or only during a scene.
- How the edited dot should behave after a host automation change to a stored value.
