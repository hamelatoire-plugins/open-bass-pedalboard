---
status: accepted
---

# Factory presets on the v0.6.0 sounds

Players who install the plugin have an empty preset menu. Every preset in it is one they saved themselves (ADR 0020). This ADR audits what that means, proposes a first set of factory presets built on the v0.6.0 sounds, and says how factory presets sit beside user presets and keep loading as parameters change. The contents are in the tables below and, as built, in `presets/factory/`.

## Audit: what ships today

- **There are no factory presets.** `src/user_presets.rs` has a `Factory` type and a `ui` that can list factory presets under a FACTORY heading, copied from Open Lo-fi. This plugin's menu, `src/preset_menu.rs` (`BoardPresets`), doesn't use it: it lists only the files in the user presets folder. ADR 0020 lists factory presets as "could follow ... Not built".
- The README's preset screenshot shows Dub, Slap and Synth bass. Those are presets saved by a user, not shipped with the plugin. A new install shows "Custom" until the user saves something.
- The shared module's `KEPT` list, `input`, `output` and `auto_gain`, is the only thing a preset leaves alone (`src/preset_menu.rs:21`). Everything else, including the tuner's `tuner_on` and `tuner_mute`, is saved and loaded with a preset.

### Gap found while auditing

`tuner_on` and `tuner_mute` are ordinary parameters, not in `KEPT`. A preset saved while the tuner is on loads with the tuner on, and with `tuner_mute` on the output is muted. A factory preset must not depend on that, and a user preset can carry it by accident. **Recommendation:** add the tuner's two parameters to `KEPT` (a one-line change in `src/preset_menu.rs`, with a test) before factory presets ship. Not done here, since this ADR changes nothing.

## Audit: what v0.6.0 changed in the sounds

A user preset stores plain values by parameter ID (ADR 0020). When a sound changes, a saved preset either keeps its old values and sounds different, or ignores a value it used to set. From the ADRs and the commit history between v0.5.4 and v0.6.0 (`git log v0.5.4..v0.6.0`, 58 files):

| Area (ADR) | What changed | What an older preset does |
| --- | --- | --- |
| Compressor (0026) | Peak detector and one-stage release removed. Ids `comp_detect`, `comp_release_mode` now hidden. | Stored `peak` or `single` is ignored: plays RMS, two-stage. |
| Octaver (0030) | Classic tracking removed. `oct_track` hidden. | Ignored: always tracked. |
| Envelope filter (0031) | Low-pass mode removed. `filter_mode` hidden. Sensitivity remapped to a level window. | Mode ignored. The same `filter_sens` sweeps a different window. |
| Reverb (0032) | Classic network removed. `reverb_engine` hidden. | Ignored: always Dense. |
| Phaser (0033) | Ideal stage removed. `phaser_character` hidden. | Ignored: JFET only. |
| Drive (0035) | Tight shelves, default 1.0. `drive_tight` is new. | A preset without it gets Tight on. |
| Fuzz (0036) | Bias, default full. `fuzz_bias` is new; 9 kHz anti-alias. | A preset without it gets full bias and the filter. |
| Wah (0037) | Bass / Guitar range, default Bass; Lows and Q Follow new. | Presets without them get the new defaults. |
| Flanger (0038) | Loop filter and saturation always on for regen; log sweep new, default off. | Regen sounds slightly different; sweep unchanged. |
| Gate (0039) | Hold range and mains filter. New ids. | Defaults apply. |
| Cabinet (0040) | Built-in cabinet with no IR loaded, default 4x10 ported. | Cab on with no file now gains this cabinet. |
| Chorus (0041) | Bucket-brigade delay, 4th-order low filter. Same ids. | Same values, new sound. |
| Delay (0042) | Low cut (default 40 Hz), Digital or BBD mode, wobble, duck, sync, modulation. New ids. | Repeats lose sub-bass by default; mode and duck take defaults. |
| EQ (0043) | Bands moved to 40, 100, 250, 630, 1.6k, 4k, 10k. Old `eq_b50` etc. hidden. | Old band values are ignored: the EQ lands flat. |
| Tremolo (0044) | Lows (default Steady), Shape, Stereo, Sync. New ids. | Steady split on by default. |
| Freeze (0045) | Period-locked loop, octave layer `freeze_octave`. | Same ids; the loop itself changed. |
| Split (0046) | Crossover and flip notch; no value change. | None. |
| NAM (0047) | Clean blend replaced by a crossover, default 150 Hz. | Clean blend no longer applies. |
| Bitcrusher (0048) | 4th-order split at 200 Hz; AA 8th-order `crush_alias` new, default off. | Sessions with Lows below 1 sound different. |
| Tuner (0049) | Stretch fit readout. No parameter change. | None. |
| Auto gain (0050) | Speed only; `auto_gain` is `KEPT`, so presets never set it. | None. |

So a preset saved on v0.5.x will not sound the same on v0.6.0, for at least the compressor, octaver, envelope filter, reverb, phaser, EQ, drive, fuzz, delay and cabinet. The ADRs state the old sounds were removed, not kept. Factory presets are written on v0.6.0 and carry every value they depend on (see "Keeping them loading").

## Options for the set

1. **Full-state presets:** every parameter a preset cares about is written out, including the new ids. Then a default change can't move a factory sound. Cost: the files are long (about 40 to 60 keys each).
2. **Delta presets:** only the keys that differ from defaults. Short files, but a changed default changes the sound silently.
3. **Chosen: full-state for each pedal that is on, delta for the pedals that are off.** An off pedal's knobs don't matter, since off is a bit-exact bypass (ADR 0003). An on pedal's keys are all written, so the preset is stable against new defaults in its own pedals.

Where the preset ships: (a) a Rust table in the source, (b) JSON files embedded with `include_str!`, parsed by the existing `user_presets` loader, (c) JSON files on disk, read at startup. (b) is recommended: it adds no runtime dependency (`serde_json` is already a dependency), the files are readable and reviewable as data, and the tests parse the same files the plugin ships. (c) would need an install step on all three platforms and breaks when the folder is missing.

## Proposed set

Every board holds seven different effects in order; effects not listed are off. Each is a single path. Values are plain, as a preset file holds them. The ranges and units are as the Settings defaults give them and are not yet checked against the knobs; the tests check keys and boards only.

| Preset | Board (slots 1 to 7) | On, with the values that matter |
| --- | --- | --- |
| **Tape Dub** | Comp, EQ, Drive, Delay, Reverb, Chorus, Filter | Comp 4:1. EQ rolls off the top (4 kHz −4, 10 kHz −6). Delay BBD, 380 ms, feedback 0.55, mix 0.4, duck on (depth 0.6, release 0.3 s), wobble 1. Reverb decay 0.6, low cut 0.7, duck 0.4. |
| **Heavy Dub** | Comp, EQ, Filter, Delay, Reverb, Chorus, Drive | As Tape Dub, Envelope filter on (sens 0.5, res 0.6, dry 0.2), delay 470 ms feedback 0.7, reverb decay 0.7. |
| **Slap Clean** | Comp, EQ, Drive, Filter, Chorus, Delay, Octaver | Comp 4:1. EQ: 250 Hz −2, 1.6 kHz +2, 4 kHz +3 (slap click). Nothing else on. |
| **Funk Wah** | Comp, Wah, Drive, EQ, Filter, Chorus, Delay | Comp 4:1. Wah Bass range, Q 0.4, Lows 0.5, Q Follow 1. Drive 0.3, Tight on. The player sweeps Position. |
| **Pick Rock** | Drive, EQ, Comp, Octaver, Chorus, Delay, Wah | Drive 0.55, Tight, blend 0.35. EQ 250 Hz −1, 1.6 kHz +2, 4 kHz +2. Digital delay slapback, 120 ms, feedback 0.1, mix 0.15. |
| **Pick Fuzz** | Gate, Comp, Fuzz, EQ, Drive, Delay, Chorus | Gate on. Fuzz 0.5, tone 0.5, blend 0.5, bias full. EQ 250 Hz −1, 630 Hz −2, 4 kHz +2. |
| **Tight Metal** | Gate, Drive, EQ, Cab, Comp, Chorus, Delay | Gate −48 dB, release 60 ms. Drive 0.8, blend 0.35, Tight on. EQ scoops 250 and 630 Hz (−3), top +2. Built-in cabinet 8x10, ported, on-axis near, mix 1. |
| **Sub Synth** | Synth, Comp, EQ, Chorus, Drive, Delay, Filter | Synth voice Sub Pulse (index 2), dry 0.5, synth 0.8. Comp 4:1. EQ 40 Hz +3, 100 Hz +2. |
| **Squelch Synth** | Synth, Drive, Filter, Comp, Delay, EQ, Chorus | Synth voice Squelch (index 5), dry 0.2, synth 0.9. Drive 0.3, Tight. Envelope filter on. |
| **Freeze Pad** | Comp, Chorus, Freeze, Delay, Reverb, EQ, Flanger | Freeze level 0.8, dry 0.3, swell 300 ms, octave layer 0.4 up. Delay BBD 500 ms, feedback 0.4, mix 0.3. Reverb decay 0.8, mix 0.4. Freeze sits before the delay and reverb. |
| **Ambient Wash** | Chorus, Phaser, Delay, Reverb, EQ, Comp, Tremolo | Chorus rate 0.3, depth 0.6. Delay BBD 380 ms, feedback 0.35. Reverb decay 0.7, mix 0.35. |
| **Jazz Clean** | Comp, EQ, Drive, Chorus, Filter, Delay, Reverb | Comp 4:1, blend 0.6. EQ warm: 100 Hz +2, 250 Hz +1, 1.6 kHz −1, 4 kHz −2, 10 kHz −3. Small room reverb, decay 0.3, mix 0.15. |
| **Practice Drive** | Gate, Drive, Comp, EQ, Cab, Delay, Chorus | Gate on. Drive 0.4, Tight. Comp 4:1. Built-in cabinet 4x10 ported, mix 1. Good for quiet practice through a headphone. |

Order reasoning, from the ADRs: dynamics first (Comp, Gate) so the rest sees an even level; EQ before drive and time effects so the tone shapes what they repeat; the envelope filter and wah after the drive they follow; delay and reverb last, since the reverb's low cut (ADR 0032) and the delay's duck (ADR 0042) are set for the end of the chain; the cabinet after the drive (ADR 0035, ADR 0040).

## Keeping them loading as parameters change

- **Full state for pedals that are on** (above), so a new default in a pedal the preset uses can't change it.
- **Retired ids are never written.** The test `every_key_is_a_live_parameter_and_none_is_retired_kept_or_a_board_key` fails if a preset sets one, or a key that no longer exists, or `input`, `output` or `auto_gain`.
- **Board keys are checked by the existing board rules:** `board_from_values` must read each preset as seven different effects (`every_proposed_board_is_a_valid_board_in_the_proposed_order`).
- **A sound check, not built:** a golden render, a fixed burst through each preset with its RMS and spectral centroid kept in the test and compared within a tolerance, would catch a sound change from a default or a DSP edit. Proposed for the batch that ships the presets.
- **Names:** factory names must not collide with user names. Proposal: the menu shows FACTORY and USER sections, and a factory preset loads by a `factory:<name>` value in `user-preset`, since `user-preset` is a saved key (ADR 0020) and must keep its meaning.
- **Save from a factory preset** writes a user copy under a new name; it never overwrites the factory file, which is in the binary.

## Measurements

What was checked, on `claude/research-factory-presets` in this worktree:

- The thirteen proposed presets (`PROPOSED`) are read by the real `board_from_values` as valid seven-effect boards, in the order given.
- Every key is a parameter id in `BassPedalboardParams::default().param_map()`, none is retired, none is in `KEPT`, none is a board key, and every value is finite.
- Names are unique and sanitize to file names.

What was not measured: whether the values sound right, how loud each preset is against the others, CPU use per preset, and whether the plain units match the knobs' ranges. Those need a bass and the standalone. The auto gain (ADR 0050) will level presets with the board on, so loudness differences between presets should be small, but that is a guess until it is listened to.

## Options not taken

- **Ship presets as a Rust table:** no file parsing, but the data is hard to review and every edit is code. Not taken.
- **Presets on disk:** needs an installer step on three platforms. Not taken.
- **Partial presets** (one pedal's settings, ADR 0020): useful later, separate decision.

## Recommendation

1. Add `tuner_on` and `tuner_mute` to `KEPT` before any preset ships (a one-line change in `src/preset_menu.rs`, with a test).
2. Ship the factory set as JSON files under `presets/factory/`, embedded with `include_str!` and read by the existing `user_presets` parser, with the three tests from this ADR moved into the plugin's test suite and a golden render added.
3. Start with the thirteen presets above, each listened to on a real bass before the release, and adjust the values where the ear disagrees; the structure (boards, order, keys) is the part to keep.
4. Show factory presets under a FACTORY heading in the header's menu, with the `factory:` name rule, as above.

## Consequences

- A factory preset is a promise about a sound. A later change to a pedal the preset uses changes that sound unless the preset is updated, so the golden render is what makes the promise checkable.
- The v0.5.x to v0.6.0 changes in the audit table stay as they are: old user presets sound different on v0.6.0, and the release notes should say so.

## Sources

The research ADRs cited (0026 to 0050), `docs/adr/0020-user-presets.md`, `src/user_presets.rs`, `src/preset_menu.rs`, `src/lib.rs` (`#[id]` table and tests), `src/pedals.rs` (`Settings` defaults), and `git log v0.5.4..v0.6.0`.

## What was built

- **Thirteen factory presets** in `presets/factory/*.json`, the tables above, embedded with `include_str!` in `src/factory_presets.rs` and read by the same format as a user preset file (`plugin`, `format` 1, `name`, `values`).
- **Full state for each pedal a preset turns on:** every parameter of that pedal is written (retired ids never are), so a later default change in that pedal can't move the sound. A pedal in a slot that is off has no keys: a missing key is its default, and off is a bit-exact bypass (ADR 0003).
- **The tuner's switch and mute are in `KEPT`** (the first recommendation), so no preset turns the tuner on or mutes the output. Its test is `a_factory_preset_leaves_the_tuner_input_output_and_auto_gain_alone`.
- **The menu** (`src/preset_menu.rs`) lists FACTORY above USER. A factory preset is kept in `user-preset` as `factory:<name>`; `:` can't be in a file name, so no user preset can take that key. Factory names can't be saved as user presets (case-insensitive), and Save from a factory preset starts with an empty name, so it writes a new user copy and never the factory file. Factory presets have no Delete.
- **Tests** (moved from the prototype, in `src/factory_presets.rs`): every file loads for this plugin and is finite; every board is a valid one-path board in its order; every key is a live parameter and none is retired, kept or unknown; every on pedal has its whole state; applying a preset sets its board and values; names are unique and save as files; the factory selection is found by its prefix and shows by name while it matches. The prototype and its `#[cfg(test)]` registration are deleted.

### Not built

- **The golden render** (the fixed burst through each preset, RMS and centroid compared within a tolerance). The recommendation asked for it with the batch that ships the presets. It is still open.
- **Listening.** The values are the proposal's. They need a real bass and the standalone before release (recommendation 3). The menu and the editor's look at the minimum size are also unchecked in a host.
- **Presets for pedals 22 to 25** (DI preamp, multiband compressor, pitch shifter, overdrive). They land with their own ADRs and can follow this set.
