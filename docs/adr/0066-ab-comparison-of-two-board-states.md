---
status: accepted
---

# A/B comparison: two board states at matched loudness

A player wants to hear two versions of a board, A and B, and switch between them without the volume jumping, so the comparison is about tone and not level. This research asks how to match the two loudnesses (reusing auto gain's measure, ADR 0022 and ADR 0050), how to switch without a click or a dip, how to hold the second state, how it differs from scenes (ADR 0061, researched in parallel and not yet on `main`), and whether to offer a blind mode. Its recommendation: a static, per-state loudness trim on top of the auto gain measure, a switch that crossfades with an equal-power curve over about 30 ms, a second state held as a plain `Settings` copy plus the chain word, and the A/B toggle with a copy-A-to-B button. Blind mode is optional and deferred. Nothing in the plugin is changed by this ADR; the prototypes are test-only in `src/ab_research.rs`.

## Method

- **Synthetic signals at 48 kHz.** A sustained 55 Hz note with its octave at 110 Hz (ADR 0050's case), and plucks every 0.6 s with a 0.5 s decay. State B is a tanh drive stand-in (drive `g` of 2, 4 and 8) on the same input; state A is the clean signal.
- **Loudness** is the flat mean square, the measure auto gain uses (ADR 0022); the 200 ms window is ADR 0050's quick window.
- **Fade** is a linear or an equal-power gain pair over 10, 30 or 100 ms, starting a third of the way into a 1 s signal. The dip is the worst window's level against a reference (see below).
- **Size** of a held state is `size_of::<Settings>()`, the board's whole parameter snapshot.
- Run with `cargo test --lib ab_research -- --nocapture` (test-only; see the note on the toolchain under Consequences).

## Results

**1. Matched loudness** (static match taken on the sustained note, error = worst 200 ms window after the match, windows where A is above -40 dB)

| drive g | static offset A−B, dB | sustained error, dB | pluck error, static match, dB | pluck error, own match, dB |
|---|---|---|---|---|
| 2 | 2.66 | 0.00 | 2.22 | 1.02 |
| 4 | 6.44 | 0.00 | 4.91 | 2.42 |
| 8 | 11.54 | 0.00 | 7.21 | 3.77 |

A static match taken on a sustained note holds exactly for that note by construction, but a plucked note leaves 2 to 7 dB in its worst window, because the driven state's level falls differently as a pluck decays. Even with the match taken on the plucks themselves, the worst window is 1 to 4 dB. A single number per switch is therefore not enough to match a whole phrase.

**2. Switch fade** (level dip in the worst window through the switch, dB; the tone's reference is the same window of the signal, the noise's is the level before the switch)

| material | fade | window | linear | equal-power |
|---|---|---|---|---|
| correlated tone | 10 ms | 110 ms | 0.00 | 0.00 |
| correlated tone | 30 ms | 110 ms | 0.00 | 0.00 |
| correlated tone | 100 ms | 110 ms | 0.00 | 0.00 |
| uncorrelated noise | 10 ms | 20 ms | −0.79 | −0.03 |
| uncorrelated noise | 30 ms | 20 ms | −2.07 | −0.11 |
| uncorrelated noise | 100 ms | 20 ms | −3.00 | −0.24 |

The tone rows are zero by construction (both states are the same signal, so any fade is inaudible); they confirm the metric, not the switch. The noise rows are the informative ones: a linear crossfade of uncorrelated material dips towards −3 dB at its midpoint, and an equal-power one stays within a quarter of a decibel. Bass material is partly correlated, so the real dip for a linear fade sits between the two rows.

**3. Holding a second state:** `Settings` is 552 bytes and `Copy` (the prototype asserts a copy equals the original). The chain order is one `u64` word (ADR 0013). A snapshot of the whole board is therefore well under 1 KB, cheap to hold and to copy off the audio thread.

## Options

### Loudness match

1. **Static offset from the last time each state was heard.** Each state keeps its own loudness (the 400 ms average of the input-gated level, the auto gain measure); switching applies the difference as an output trim, ramped over about 250 ms. A state never heard yet gets 0 dB and is flagged. Cheap, no second signal path.
2. **Run both states live and match them continuously** with auto gain's ratio. Sample-accurate and always current, but it needs two boards running (double the DSP, and two NAM or cab engines unless shared) for as long as A/B is on.
3. **Rely on the existing auto gain.** Auto gain already keeps a board as loud as its input (ADR 0022), so two states with auto gain on land near the same loudness. But it boosts at 6 dB a second (ADR 0050), so a 12 dB difference takes about 2 seconds to settle after a switch, and the player hears the level move.

**Recommendation: option 1**, trimmed by auto gain's ratio whenever auto gain is on. It matches sustained tones to the decibel and plucked phrases to within 1 to 4 dB, which is about what a player can judge by ear anyway; option 2 costs a second board for the whole session, and option 3 is too slow.

### Switch

1. **Mute, swap, unmute** with the existing 10 ms `Fade` on each side. No second board, but the delay and reverb tails of A are cut at the swap, and the gap is about 20 ms.
2. **Equal-power crossfade with both boards running for the fade (about 30 ms).** The second board is built off the audio thread and handed over through the same mailboxes as the NAM and cab engines (ADR 0021), so nothing allocates in `process`. Tails ring across the switch, and the level stays flat (−0.1 dB on noise, against −2 dB for a linear fade).
3. **Linear crossfade.** The simplest, but a dip of up to −3 dB on uncorrelated material.

**Recommendation: option 2 with a 30 ms equal-power fade**, the second board running only during the fade. Option 1 is the fallback if the second board can't be built off the thread in time.

### Holding the second state

- **Snapshot of the whole board:** a `Settings` copy (552 bytes) plus the chain word, the same things a preset stores (ADR 0020). Input and Output are left out, as in presets, because A/B is about the board's tone and the matched loudness is what should set the level.
- **Store it as a scene** (ADR 0061). See below.
- **Store it in host-automatable parameters.** Rejected: a second copy of every parameter would appear in the host's automation list and could be recorded by accident.

**Recommendation:** hold the snapshot in plain memory (not parameters), applied through the same path a preset load takes (`src/preset_menu.rs`). It's applied on the GUI thread, then the audio thread reads the parameters as usual.

### How A/B differs from scenes (ADR 0061)

Scenes (ADR 0061, researched in parallel) are a set of named board states the player moves between, probably with more than two. A/B is exactly two states, a quick comparison with a level match, a copy from one to the other, and (optionally) a blind mode. They share the same storage: an A/B pair can be two scene slots, and if 0061 lands with a snapshot store, A/B should use it rather than add its own. If 0061 doesn't, this ADR's snapshot is enough for A/B alone. This ADR doesn't decide that; it depends on 0061's result.

### Interface

- An **A/B toggle** in the header beside the preset menu (ADR 0020), with the loudness trim shown in dB like auto gain's readout (ADR 0022).
- A **copy A→B** button that copies the current state into the other slot (the non-current one is overwritten, after a confirmation if B holds changes).
- The toggle lights for the active state; the trim shows as "matched" when it's under 0.5 dB.

### Blind mode

A blind test would need the pair to be unlabelled (X and Y, assigned at random when the test starts), the knob values and pedal names hidden, and a reveal at the end. The editor shows every knob, so the blind mode must hide all of them, which is a larger change than the A/B switch itself. A blind mode is only honest if the loudness match holds (option 1 above), since a level difference would give the state away.

**Recommendation:** defer blind mode. Build the A/B toggle and the copy first; add blind mode only if players ask for it, as its own ADR.

## What was built

- **Two states, A and B, held in the editor's shared state** (`src/ab.rs`), not saved with the session. Each state is the footswitches and the order, the same snapshot as a scene. Knobs are not part of a state, for the reason given in ADR 0061.
- **Switching** stores the live board in the slot being left, then recalls the other. The footswitches fade over 10 ms and the order changes through the board's 5 ms fade, so the switch doesn't need a second board running. This is the recommendation's fallback (option 1), not the equal-power crossfade of option 2, because the brief asked for the board's existing fades.
- **Loudness match.** The board measures its output before the trim, a 400 ms average taken only while the output is audible (`Readout::level_db`). Switching to a state that was heard before sets the trim to the level the player was hearing, reached over 250 ms (`MATCH_MS`). A state never heard gets no trim, and the header says "level not matched yet". The trim is saved nowhere: it's rebuilt when A/B is next used.
- **Copy to the other state**, and the header readout ("matched", or the trim in dB).
- **Not built:** blind mode, and the equal-power crossfade of two running boards. The measured numbers in this ADR come from the research prototype, which is removed; the tests now cover the trim arithmetic and the measured level (`ab.rs`).

## Consequences

- No parameter changes for the A/B toggle itself: the snapshot is memory, not automation. A blind mode would add UI state only.
- The per-state loudness trim is new state, held in the plugin (not saved with the session) until a decision on whether it should be.
- Equal-power crossfade of two boards needs the second board built off the audio thread, through the mailbox pattern (ADR 0021). Its `process` must stay allocation-free (`processing_never_allocates`).
- Measurements are on synthetic signals, not a real bass, so a player must listen to the match and the fade on a real bass before building (AGENTS.md).
- **Toolchain.** On this machine (rustc 1.99.1), the locked `zmij` 1.0.23 (a dependency of `serde_json`) doesn't compile: `__m128i` is used without an import. The prototype was run with a local, out-of-tree patch that adds `use core::arch::x86_64::*;` to that crate (`[patch]` passed on the command line, not committed). The lockfile and `Cargo.toml` are unchanged in the PR. This affects `cargo test --lib` for every worktree on this machine, not only this research.
