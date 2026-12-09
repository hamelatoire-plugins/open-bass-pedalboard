---
status: accepted
---

# A repeatable listening test: DI set, offline render, blind ABX and a checklist per pedal

AGENTS.md asks for every pedal change to be heard on a real bass, and twenty-three of the research ADRs from 0026 to 0050 end by saying nothing has been heard yet: "not yet heard on a real bass", "listening has not been done", "listen before building". Each one names its own check, and each one wrote its own ad hoc renderer (`FUZZ_RENDER_DIR` in ADR 0036, `RENDER_DIR` in ADR 0038, `GATE_LAB_RENDER_DIR` in ADR 0039). This research asks how to close that gap once, in one protocol: which DI recordings to make, where they live, how a file is rendered through a board, how a comparison is judged, and where the result is recorded. Nothing in the plugin is changed. The prototype is test-only in `src/listening_research.rs`.

## Method

The prototype (`cargo test --lib listening_research`) does four things, and the measurements below come from it.

- **Stand-in stimuli.** Six synthetic clips, each about 6 s, the six cases the protocol asks the player to record: open strings (B0 then E1), a pick phrase (four E1 notes), a slap phrase (four bursts with a click), a fingerstyle line (eight notes), a chord (E1, B1, E2, G2) and a long decay (one E1 for most of the clip). They are harmonic plucks with a 1/k^1.3 spectrum and faster decay for higher harmonics, not recordings. They exist so the render path can be tested in CI without anyone's audio.
- **Offline render.** `render()` builds a `Board`, calls `set_block` and `set_order` as the plugin does, and runs `Board::process` one frame at a time. It removes the board's latency, so the output is the same length as the input. This is the same code the plugin runs, with no host.
- **WAV output.** `write_wav` uses `hound`, which the plugin already depends on for the NAM and cabinet pedals (ADR 0021). It adds no dependency. Files are mono 32-bit float at 48 kHz.
- **Judging helpers.** `rms_db` and `match_gain_db` level-match one take to another. `abx_schedule(trials, seed)` makes a balanced, repeatable order of X. `abx_p_value` gives the one-sided binomial chance of guessing that many right.

## Measurements

From `cargo test --lib listening_research -- --nocapture` (debug build, 48 kHz) and the full `cargo test --lib`:

- **The suite passes:** 292 tests pass, 5 ignored (the existing ones and the new render-to-disk test). `cargo build --release --bin bass-pedalboard-standalone` compiles.
- **Bypass is exact:** with every pedal off, the offline render equals the input bit for bit (`dry_board_is_bit_exact`). So a dry render is a valid reference.
- **Render cost:** 6.0 s of audio through the seven pedals in the default order (comp, octaver, drive, filter, chorus, delay, EQ) took 1.1 to 1.6 s in a debug build. That is a real-time factor of about 0.2 to 0.25 unoptimised. A release build is faster; the protocol needs only that it is well under real time, so renders of a whole set take seconds.
- **Peaks:** the first draft of the stimuli peaked at 1.11 (pick), 1.40 (slap) and 1.01 (fingerstyle), because overlapping plucks add. Every clip is now scaled to a 0.5 peak, so the set is level-matched by construction and no clip clips the converter.
- **File sizes:** a 24-bit 48 kHz mono recording is 144 KB a second, about 8.6 MB a minute. The six 6 s clips are about 5 MB at that depth, and a full DI set of 60 s per case would be about 52 MB. The 32-bit float renders are 192 KB a second, twice that.
- **ABX thresholds (one-sided, guessing at 0.5):**

| trials | correct needed for p < 0.05 | p at that score |
|---|---|---|
| 10 | 9 | 0.011 (8 of 10 is 0.055, not enough) |
| 16 | 12 | 0.038 (11 of 16 is 0.105) |
| 20 | 15 | 0.021 (14 of 20 is 0.058) |

  Twenty trials with 15 correct is the cheapest reliable bar. A listener who scores 12 of 16 has heard a difference in those 16 trials; that is not a finding about the population of listeners.
- **The scope of the claim:** all 23 ADR files numbered 0026 to 0050 mention a listen or a real bass (0027 to 0029 are unused). The gap they all share is the same: an untested sound, a choice between two options, and no record of who heard it.

## Options

### 1. The recording set

- **A. Stand-in stimuli only.** Cheap, and CI-safe. Not enough: the ADRs' open questions are about playing (pick attack, slap thump, decay of a real string), and a synthetic note cannot show them.
- **B. The player records a DI set, kept outside the repository, pinned by hash (recommended).** Six cases, as above, mono, 24-bit 48 kHz, 8 s each, with a dry DI from the bass straight into the interface, no amp and no plugin. The audio lives in a private folder or a GitHub release asset of a separate repository, never in this one. This repository commits only a manifest: case name, duration, SHA-256, the recording date, and the bass and string set. The render tool reads the path from an environment variable or a flag and refuses a file whose hash does not match.
- **C. Commit the recordings here.** No. The repository is public (ADR 0005), and every clone would carry about 50 MB of audio it does not need to build. A player's own recordings are their copyright; publishing them in GPL code is a separate decision the player must make.
- **D. Use a sample library.** No. Library licences rarely allow redistribution or use in a test comparison that might end up public, and a library's sounds are not a player's bass.

**Licence.** The player recorded the set, so the player decides. If the set is ever shared, it goes in a separate repository under CC0 with a note saying who played it. Third-party audio is never added without its licence in the manifest.

### 2. The render tool

- **A. A test with an environment variable (built now).** `listening_research::tests::render_listening_set` is `#[ignore]` and writes `<case>_dry.wav` and `<case>_board.wav` into `LISTENING_RENDER_DIR`. It needs no build changes and has no runtime cost. It does not yet read a DI file or a saved preset; those would be added.
- **B. An `xtask` command (recommended as the second step).** `cargo xtask listen --di <file> --preset <name.json> --out <dir>`. It reads a DI WAV, checks it against the manifest, loads a preset with the existing preset code (`src/user_presets.rs`, `src/preset_menu.rs`), renders it through the board and writes the WAVs. The xtask crate already exists in the workspace, but it would need to depend on the plugin's library. That is a build-time cost only, since the plugin is already built by xtask bundle.
- **C. The standalone or a host.** Real-time, but it cannot be repeated exactly, and the output is not captured sample for sample. Keep it for the final check in a DAW, not for comparisons.

Recommendation: A now, B when the first pedal goes through the protocol. The render must match the plugin's order of calls, which the test already does, and it must compensate latency, which it does.

### 3. Judging a change

- **A. Blind ABX, level-matched (recommended).** Two takes, A (the current pedal) and B (the change), and an X that is one of them, chosen by `abx_schedule` with a seed the record keeps. The file names are hashed, so the listener cannot see which is which, and the key is opened after the last trial. The candidate is level-matched to the reference by RMS over the whole clip (`match_gain_db`), before the trial. Pass: 15 of 20, or 12 of 16 (table above).
- **B. Level-matched A/B, no blinding.** Quicker, but the player knows which is the change and hears what they expect. Use for a first look only, and say so in the record.
- **C. Listen to each on its own and score it.** Gives an opinion, not a comparison. Useful for the checklist below, not for accepting a change.
- **D. Measure only.** The ADRs' tests already do this. It cannot say whether a difference is heard.

Level matching by RMS is what ADR 0050 found sufficient for this bass: flat RMS matched the output to the input on an octave-down, which a bass band did not. Its limits are that it matches the whole clip, so a difference in how loud the attacks are can still be heard; the protocol records the level offset applied, so the listener can say which.

### 4. The checklist and where results go

Each pedal's open questions become a checklist: one line per question, what to hear, and the answer that would accept the change. The table below is taken from the open-question lines and the "listen" notes of the ADRs; it is the starting list, not a complete one.

| ADR | Open question | What to hear on the DI set |
|---|---|---|
| 0025 | Compressor release follows the playing | Pick phrase, then fingerstyle: does the release breathe or pump? |
| 0025 | Reverb density | Pick phrase with reverb: is the tail smooth or grainy? |
| 0025 | Phaser nonlinear stages | Long decay with the phaser slow: is the sweep smooth? |
| 0025 | Chorus clock noise | Long decay with chorus: is there hiss under the note? |
| 0030 | Octaver sub edges | Open E1 with the sub on: buzz, or a clean sub? |
| 0031 | Envelope Log Sens | Fingerstyle line with the filter: does the sweep cover the dynamic range? |
| 0032 | Dense reverb as an option | Pick phrase: current reverb against the denser one, blind |
| 0033 | Six-stage phaser "block" | Long decay: four stages against six |
| 0034 | Ladder filter mode | Fingerstyle line on a synth: sweep character |
| 0035 | Bias and sag | Pick phrase at a hard drive: does the note bloom and recover? |
| 0036 | Fuzz sputter | Pick phrase at fuzz: the sputter, against the current fuzz |
| 0037 | Wah Q follow, pot taper, inductor saturation | Fingerstyle with wah rocked: does the peak move the way a bass wah does? |
| 0038 | Flanger loop filter and saturation | Chord with flanger: is the swirl smooth, or harsh? |
| 0039 | Gate detector change | Pick phrase with gate on: chatter in the release, old against new |
| 0041 | Chorus bucket brigade | Open strings with chorus: low end kept, top end right |
| 0042 | Delay wow and flutter | Pick phrase with delay: do the repeats drift like tape? |
| 0043 | Proportional Q at the top bands | Chord with EQ: top bands against constant Q |
| 0044 | Tremolo on the bass pulse | Open E1 with tremolo: does the fundamental pulse too much? |
| 0045 | Freeze on a decaying note | Long decay with freeze: the swell and the release |
| 0046 | Crossover phase on a split | Chord through split and merge: does the 4 ms shift color the low end? |
| 0048 | Bitcrusher split and anti-alias | Pick phrase crushed: top-end cost of the extra 8th-order filter |
| 0050 | Faster auto-gain boost | Pick phrase with drive switched off mid-phrase: how fast the level returns |

Each result goes into a section of the ADR it belongs to, named `## Listening results`, placed after the measurements:

- date, DI set version (the manifest hash), and the listener;
- the change tested, the take levels, and the level offset applied;
- the ABX score, the trial count and the p-value;
- the verdict: accepted, rejected or keep the current pedal; and the ADR's status, if the verdict decides it.

Option A puts results in the ADR they belong to, so a later reader of the ADR sees what was heard. Option B, a central results file, is simpler to scan but drifts away from the decision. Option C, GitHub issues, is for discussion and not for the record. Recommendation: A, with a short index at `docs/listening/README.md` that lists which ADRs have results. The index is generated from the sections, not typed.

## Recommendation

1. **Record the DI set once**, with the six cases in the table above, and keep the audio out of the repository. Commit only a manifest (`docs/listening/manifest.json`: names, durations, SHA-256, date, bass) so a change can be tied to the exact recording.
2. **Keep the render in the test module for now** (`src/listening_research.rs`, the `#[ignore]` render test), and move it to an `xtask listen` command when the first pedal is heard. The render uses the plugin's own process loop and removes latency, so the comparison is fair.
3. **Judge by blind ABX, level-matched by RMS**, 20 trials with a seed, pass at 15 of 20. Report the score and the p-value; do not call a result significant from a single short session.
4. **Work the checklist per ADR**, and record each result in a `## Listening results` section of that ADR. Mark an ADR accepted only with a result in that section.
5. **Mark the ADRs that are waiting**: the 23 ADRs above keep their status and get a line pointing at the checklist, so nobody reads "proposed" as "heard".

## Consequences

- Nothing in the plugin changes, and nothing is added to `Cargo.toml`. The prototype reuses `hound`, which is already a dependency.
- The synthetic stimuli are not a listening test. The ADRs must not describe them as heard.
- The player must record the DI set and decide its licence. Until then the protocol runs on the stand-in clips only, for render and CI checks.
- A single player's ABX result says what that player heard. For a claim about many players, more listeners and a larger trial count are needed; this ADR does not provide them.
- Test-only prototypes: `src/listening_research.rs` (registered in `src/lib.rs` as `#[cfg(test)] mod listening_research;`). It is test-only and adds no code to the plugin.

## What was built

- **The render tool, option 2B as a dev-only example:** `examples/listen.rs`, run with `cargo run --release --example listen -- --di <file.wav> --manifest docs/listening/manifest.json --out <dir> [--on comp,drive] [--order comp,oct,...] [--bpm 120]`. It renders a DI WAV through the board the way the plugin calls it (per 512-frame host block: tempo, settings, order; then `amp::CHUNK` pieces), removes the latency, and writes `<stem>_board.wav` with the RMS levels and the offset. It is an example, so nothing ships in the plugin; `cargo test --example listen` runs its tests, and CI runs them.
- **The manifest gate:** the tool refuses a DI file whose SHA-256 is not listed in `docs/listening/manifest.json`. That file is committed empty (`"cases": []`), so nothing renders until the player records the set and adds it.
- **Not built yet:** loading a saved preset (the tool sets pedals with their defaults, via `--on` and `--order`, because parameter values can't be set outside the plugin), the blind ABX schedule and p-value, and the level match for a comparison. The prototype's ABX and level-match tests were not moved. Add them with the first pedal's protocol run.
- **No audio is committed.** The DI set is still unrecorded; no listening result exists yet, so no ADR's status changed because of this.
- Prototype `src/listening_research.rs` deleted.

