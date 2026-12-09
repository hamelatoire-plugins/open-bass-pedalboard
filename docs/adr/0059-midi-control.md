---
status: accepted
---

# MIDI control: footswitch CCs, MIDI Learn and program change, with a plugin-side table

Open Bass Pedalboard has no MIDI today: `Plugin::MIDI_INPUT` is never set, so the host sends it no note or CC events, and the standalone opens no MIDI input. This research asks how a bass player would drive the board from a MIDI footswitch controller: CC toggles for each pedal's on/off, MIDI Learn on any knob, and program change to load a user preset. It answers how nice-plug exposes MIDI in VST3, CLAP, the AU wrapper and the standalone, where mappings should be saved, how to keep `process` real-time safe, and whether host parameter mapping can do the job instead. Its recommendation: a plugin-side CC table learned in the editor, with footswitch CCs and program change as the first step, and host CC mapping left to the hosts. Nothing in the plugin is changed by this ADR. The prototype is test-only in `src/midi_research.rs`.

## Method

- **Read the source, don't guess.** The nice-plug revision the plugin pins (`93940e8`) was read for `MidiConfig`, the `NoteEvent` variants, the VST3 and CLAP wrappers and the standalone's MIDI arguments.
- **Prototype the router, test-only.** A lock-free CC table the editor writes and the audio thread reads, a router that turns events into actions, and a JSON round trip for the saved mapping. It runs through `nice_plug::prelude::NoteEvent`, so the event shapes are the real ones.
- **Measure what can be measured here.** Routing cost per event, the saved size of a mapping, and allocation during routing, using `nice_assert_no_alloc` as `processing_never_allocates` does.

## What nice-plug exposes

- **`MidiConfig` has three levels.** `None` (the plugin today), `Basic` (note on/off, choke, pressure and SysEx), and `MidiCCs` (adds CC, pitch bend, channel pressure and program change). The levels are ordered, so `>= MidiConfig::MidiCCs` is the test in every wrapper.
- **Events arrive in `process`.** `context.next_event()` yields `PluginNoteEvent<P>`. The `MidiCC` variant carries `timing`, `channel` (0..16), `cc` (0..128) and `value` normalised to 0..1, so the raw value is `value * 127`. The source warns that 14-bit CC pairs and RPN are not combined for you.
- **VST3 and program change.** The VST3 wrapper cannot receive `MidiProgramChange` at all (the variant's doc says so). Under `MidiCCs`, VST3 adds 130 × 16 = 2080 host-mappable parameters (CCs, pitch bend, channel pressure, per channel); a host's own CC-to-parameter mapping then drives them. CLAP delivers CC and program change as note events directly.
- **The AU.** The AU is built by clap-wrapper from the CLAP build (`au/CMakeLists.txt`), so its MIDI is whatever clap-wrapper forwards from CLAP. It is not checked here, since the release build of this machine failed (see Limits).
- **Standalone.** `--midi-input <device>` picks the MIDI input (an empty string lists the devices), through midir on Windows and macOS and through JACK's `--connect-jack-midi-input` on Linux. The standalone only opens an input if `MIDI_INPUT >= Basic`.
- **No MIDI learn, and no audio-thread parameter setting.** nice-plug has no MIDI learn. `ProcessContext` has no `set_parameter` (the line is commented out in the source), and the parameter setter is a GUI-context type. So a CC that moves a knob from `process` has to go through the host (VST3 CC parameters, or CLAP's parameter events) or through a plugin-side value the board reads.

## Measurements

From `cargo test --lib midi_research -- --nocapture` in a **debug** build on this machine. The release build failed while compiling dependencies (a rustc stack-buffer overrun in the `windows` and `read-fonts` crates), so these numbers are an upper bound, and release timing is still to measure.

| check | result |
|---|---|
| routing, 100,000 CC events, 32 mapped CCs | 26.1 ns per event (2.6 ms in total, 18,816 actions) |
| allocation while routing 1,000 events (CCs and program changes) | none (`assert_no_alloc` passes) |
| saved mapping, 3 learned CCs, as JSON | 39 bytes |
| prototype tests | 6 of 6 pass (learn/clear, footswitch edges, program change, no allocation, timing, JSON round trip) |

The table itself is 128 `AtomicU32`s, 512 bytes, and the audio thread does one relaxed load per CC event. A 128-CC table with 64 targets is far below anything that matters to a block.

## Options

1. **Host CC mapping only.** Set `MIDI_INPUT = MidiCCs`, expose the board's knobs and footswitches as parameters, and let the host map CCs to them. *For:* no code of ours to write, and the host's MIDI Learn does the work. *Against:* the mapping lives in the host and not in the plugin, so a preset does not carry it. Program change never reaches VST3, so user-preset loading by program change is out. Each host has its own mapping UI, and the plugin cannot guide the user.
2. **Plugin-side CC table, learned in the editor.** Keep a lock-free table `CC → target` in the plugin. The editor writes it on Learn; `process` reads it per CC event and writes the target's value into a plugin-side override that the board reads each block, as `set_block` does now. *For:* the plugin owns the mapping, it works the same in every host, and it can save with the session. *Against:* the audio thread can't tell the host a parameter moved, so the knob in the editor and any host automation lag or disagree unless the override is shown in the UI, and that needs care.
3. **Plugin-side table plus host CC mapping.** Option 2 for footswitches and program change, and option 1 for knobs. *For:* the footswitch and program-change paths are under our control, and knobs keep the host's familiar mapping. *Against:* two mechanisms to explain.

**Footswitch CCs** (CC toggles for each pedal's on/off) work under option 2 without any host support. MIDI's convention is 64 and up is on. The router toggles on the rising edge only, so a held pedal that keeps sending 127 doesn't flip back (`footswitch_toggles_on_rising_edge_only`). The toggle state is kept on the audio thread, not in the shared table.

**Program change** loads a user preset by index, which is the only path to VST3 program change, so VST3 users would use a CC or a host mapping instead. Loading a preset reads files, which is not real-time safe: the audio thread may only set an atomic "load preset N" request, and the editor (or a background task through `task_executor`) does the file work and hands the result to the board the same way the NAM engines are handed over (ADR 0021).

## Where the mapping is saved

- **Saved with the session (`#[persist]`)**, like `user-preset` and `nam-path` (ADR 0020, ADR 0021). The mapping is a `Mutex` or `RwLock` of entries, read only by the editor and the loader. It travels with the session, which is what a player wants: the footswitch setup belongs to the rig, not to one sound.
- **Saved in the preset file**, under a new `board_` key. Not recommended: the board's preset keys (`board_slot_<n>`, `board_path_<n>`, `board_width_<effect>`) describe a sound, and a footswitch map describes a rig. Putting the map in presets would also break the rule that presets leave out Input and Output (`KEPT`).

The recommendation is a session-persisted map. The prototype's JSON form is 39 bytes for three CCs, so the full 128-CC table is a few hundred bytes.

## Real-time safety

- The table is `AtomicU32`s, read with a relaxed load and written only by the editor. Nothing in `process` allocates or locks (`routing_never_allocates`).
- Routing reads `NoteEvent`s with no allocation, so the existing `assert_process_allocs` check covers it.
- Anything that reads or writes files (presets, the saved map on load) stays off the audio thread.
- New `process` code must keep `processing_never_allocates` passing.

## Recommendation

Build option 3 in two steps, after the user has tried it on a real footswitch controller.

1. **Footswitch CCs and program change first.** Add `MidiConfig::MidiCCs`, a session-persisted CC table, and the footswitch toggles. Load presets by program change through an atomic request the editor serves, so the file work stays off the audio thread. These work in CLAP and standalone without host help; VST3 users use a host CC mapping to the footswitch parameters.
2. **MIDI Learn for knobs second.** Learn in the editor writes the table, and the knob moves through the override the board reads each block. The editor shows the override so the knob and the host agree. If the lag or disagreement is a problem, leave knobs to host mapping and keep the table for footswitches and presets.

Before any of this ships, measure in **release** on a real build: the routing cost (the 26 ns above is a debug number), the VST3 parameter count with `MidiCCs` (2,080 extra parameters that every host lists), and whether a real MIDI controller's program change reaches CLAP and the standalone. Test the AU through clap-wrapper too.

## Consequences

- `Plugin::MIDI_INPUT` goes from `None` to `MidiCCs`. That changes what the host sends, so it needs a test in a host with a MIDI track before release. The host's own CC mapping then sees 2,080 more parameters in VST3.
- A session-persisted map is a new `#[persist]` key. Per AGENTS.md, add it beside the existing persist keys and never rename one.
- The standalone's MIDI input is new behaviour, so `--midi-input` needs documenting in the README.

## Limits

- The release build failed on this machine (a rustc stack-buffer overrun while compiling `windows` and `read-fonts`), so no release timing is in this ADR. The debug numbers are an upper bound.
- No MIDI hardware was tested. The CC and program-change paths were exercised with synthetic `NoteEvent`s only.
- The AU was not built here; its MIDI path is inferred from clap-wrapper's forwarding of CLAP events.
- The 14-bit CC pairs and RPN are not handled (the source says so); none is planned for a footswitch.

## What was built

Built as recommended, in `src/midi.rs`, and the prototype (`src/midi_research.rs`) is deleted; its tests moved there.

- **`MidiConfig::MidiCCs`** (`MIDI_INPUT`): CC, program change and pitch bend reach `process`.
- **Footswitch CCs:** a `MidiTable` of 128 `AtomicU32`s maps each CC to a footswitch (`pedal number + 1`) or the expression (ADR 0060). `Router` toggles on the rising edge, and the toggle is xor'd with the pedal's own switch in the block's settings (`apply_toggles`), so a press always changes what you hear. Pedal numbers are saved, so the codes are stable. Targets come from `midi::footswitch_pedals()` and `footswitch()`, one match per pedal; the tuner has none.
- **Persisted:** `#[persist = "midi-map"]` on `MidiMap`, a newtype whose `PersistentField::set` fills the table on load and `map` reads it on save. Unknown codes are dropped, so newer sessions still load.
- **Program change:** the audio thread stores the preset index in `Shared::program_request`; the editor loads that user preset through `BoardPresets::load_index`. It needs the editor open, since the preset load goes through the GUI context.
- **MIDI window** (header button): Learn and Clear per target, and the expression controls (ADR 0060).
- **Real-time:** `process` only reads the table and the events. `routing_never_allocates` checks it.

Not built: MIDI Learn for general knobs. The ADR's option 2 needs a per-parameter override the board reads each block; only the expression source is learnable here. Footswitch toggles are not shown on the pedal's footswitch in the editor yet (it shows the pedal's own switch).

Measured in a debug build only (the test does not print a cost): release timing is still to measure, as the ADR asks.

## Prototype

Deleted. The prototype used `nice_plug::prelude::NoteEvent`, `nice_assert_no_alloc` and `serde_json`, which the plugin already has.
