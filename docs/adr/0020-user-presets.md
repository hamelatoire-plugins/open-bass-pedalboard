---
status: proposed
---

# Saving user presets

Players will want to save a board and come back to it: "slap", "synth bass", "dub". This plans user presets for the pedalboard. Nothing here is built.

## Proposal

- **The family's user presets:** use `src/user_presets.rs` as the other plugins do (copied unchanged from Open Lo-fi, its ADR 0016): presets are JSON files in `Documents\Hamelatoire\Open Bass Pedalboard\Presets` (on macOS, `~/Library/Audio/Presets/Hamelatoire/Open Bass Pedalboard/Presets`), with save, load and delete in a menu in the header, and a Folder button.
- **What a preset holds:** every parameter of all seventeen effects, **and the board itself**: which effect is in each slot, in what order (ADR 0013, ADR 0018), and each effect's width (ADR 0014). Loading a preset changes the board through the same fade as reordering, so it doesn't click.
- **What it leaves out:** Input and Output, so a preset sounds right with any bass and any level into the host, as Output is left out by the other plugins' presets.
- **Partial presets later:** saving a single pedal's settings ("my fuzz") to load into any board could follow, as a second kind of preset file.
- **Factory presets** could ship the same way, as in the other plugins' ADR on factory presets.

## What it needs

- `user_presets.rs` saves parameters only. The board's persisted fields (`order`, `widths`) need to go into the preset file too: either an extension to the shared module that every plugin gets, or a pedalboard-only field in the JSON that other plugins ignore. The shared module is copied unchanged across the family, so this is a family-wide decision.
- If parallel paths (ADR 0019) are built, a preset holds the whole tree, with the same version number as the saved board.
