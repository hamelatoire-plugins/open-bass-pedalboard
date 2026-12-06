---
status: accepted (built)
---

# Saving user presets, with the board in them

Players want to save a board and come back to it: "slap", "synth bass", "dub". Each preset is one file: every parameter of the seventeen effects, **the board itself** (which effect is in each slot, in what order, and each effect's width), but not Input or Output.

## Where the files go

The family's user presets (ADR 0016 in Open Lo-fi, ADR 0014 in Open Vibrato): one JSON file per preset in:

| System  | Folder                                                          |
| ------- | --------------------------------------------------------------- |
| Windows | `Documents\Hamelatoire\Open Bass Pedalboard\Presets`            |
| Linux   | `~/Documents/Hamelatoire/Open Bass Pedalboard/Presets` (the XDG documents folder, else `~/.local/share`) |
| macOS   | `~/Library/Audio/Presets/Hamelatoire/Open Bass Pedalboard/Presets` |

The file is `src/user_presets.rs`, copied unchanged from Open Lo-fi and not edited here. The header's Folder button opens the folder.

## The file

```json
{
  "format": 1,
  "plugin": "com.hamelatoire.bass-pedalboard",
  "name": "Dub",
  "values": { "comp_on": 0.0, "drive_drive": 0.61, "board_slot_0": 5.0, "board_width_5": 1.0, ... }
}
```

- `values` holds every parameter by its `#[id]`, in plain units, as the family does, plus the board (below). Input and Output (`input`, `output`) are never written.
- `plugin` is the CLAP ID, so a file in another plugin's folder is skipped.

## The board in a preset

The board isn't a parameter (ADR 0013, ADR 0014): it's the `order` and `widths` persisted fields. The shared module only saves and loads parameters, so the board has to ride along in the file another way. Options considered:

- **Extend `user_presets.rs` with a board field:** the cleanest file, but the module is copied unchanged across the family, so that is a family-wide decision. Not done here.
- **Make the slots hidden parameters:** the board would then be automated, saved and undone like a knob. But the order is one atomic word on purpose (ADR 0013), and hidden parameters add permanent IDs for the order. Rejected.
- **Chosen: the board as plain numbers in `values`,** under keys no parameter has. `board_slot_<slot>` holds the effect's index (`Pedal`'s number, ADR 0018) and `board_width_<effect index>` its relative width. The shared module carries these through unchanged, since it saves every value it's given and its load and match look only at parameters. The file stays the one `values` map the family reads.
- **Paths (ADR 0019):** `board_path_<slot>` is 1 when that slot's effect is on path B and 0 when it's on path A. A preset saved before parallel paths has no path keys and loads as one path, like a session saved before them. The board is read through the same rules as a session's saved board (`chain::from_indices`), so a damaged board (an effect out of range, twice, or a path that isn't 0 or 1) leaves the board as it is (`a_split_board_comes_back_with_its_paths`, `a_preset_from_before_paths_loads_as_one_path`).

The shared `PresetMenu` can't do the job because its Save captures and its load applies inside it, so the plugin never gets to add the board on save or set it on load. So `src/preset_menu.rs` has its own menu (the combo, Save with its replace prompt, Delete, Folder) over the same `Store`, `UserPreset`, `sanitize` and `default_dir`. The dialogs are a copy of the shared ones, not a change to them. If the family wants this everywhere, `PresetMenu` needs a hook for the extra values on save and on load; that's the family's call.

## Loading

- Parameters go through the host, one gesture each, as in the family. Input and Output are left alone.
- Then the board: `order.set` and `widths.set`. The audio thread already fades to a new board through the same path as a reorder (`Board::set_order`, `changing_the_order_fades_instead_of_clicking`), so a loaded board doesn't click.
- A file with no board, or a damaged one (not seven different effects, a value that isn't a whole number), leaves the board as it is. A file that can't be read at all is skipped and counted, as in the family.
- The menu shows the preset's name while its parameters **and** its board still match it. Moving a pedal after loading shows "Custom".

## Saved with the session

The name of the preset last loaded or saved is the `user-preset` persisted field, as in Open Vibrato. It's read and written only on the GUI thread; `process` never sees it.

## Considered options

- **The host's own presets:** differ per host and format, and don't move between them (ADR 0011 in Open Vibrato).
- **Normalized values in the file:** a range change would silently change every saved preset.
- **Partial presets** (one pedal's settings, "my fuzz" for any board) and **factory presets** could follow as further kinds of file. Not built.

## Consequences

- The keys `board_slot_`, `board_path_` and `board_width_` and the field `user-preset` are saved in people's files and sessions: they're permanent, like the parameter IDs (ADR 0013). `no_parameter_id_is_a_board_key` keeps parameter IDs clear of them.
- New effects go at the end of `Pedal` (ADR 0018). Each gets its own `board_width_` key, and an old preset without that key loads the effect at the default width.
- With parallel paths (ADR 0019), a preset has to hold the whole tree, with the same version as the saved board. Not built: the board here is the seven-slot chain.
- A fix to `user_presets.rs` still has to be copied to every plugin. A fix to this menu's dialogs lives here only.
- The header's reset button is labelled **RESET** now, not "Reset layout" as in ADR 0014, so the preset menu fits beside it at the minimum width of 900 pixels.

Auto gain (ADR 0022) is left out of presets with Input and Output (`KEPT`).
