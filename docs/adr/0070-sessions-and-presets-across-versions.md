---
status: accepted
---

# Sessions and presets across versions: golden fixtures from every release, and a state version

Saved sessions and user presets are the user's work, and they outlive the version that wrote them. v0.6.0 hid 22 parameters, changed defaults and added a board that saves in two `order` forms. This research asks how to prove that every release's sessions and presets still load, what "loads correctly" means now that the sound has intentionally changed, and whether a state version number and migration hooks are needed for future breaking changes. Its answer: **generate golden state fixtures from each tagged release, load all of them in one test that asserts values rather than absence of errors, and add a `state-version` key with a migration table now, though its first real migration is not needed yet.** Nothing in the plugin is changed by this ADR. The prototype is test-only in `src/compat_research.rs`.

## Method

- **What is saved, measured.** `git show <tag>:src/lib.rs` and `src/chain.rs`, for v0.1.0 to v0.6.0, plus the current `origin/main` (9aa3b0c). Parameter `#[id]` strings were counted per tag and checked against current source. Persist keys and effect-count constants were read from each tag.
- **Prototype, test-only.** `src/compat_research.rs` (registered with `#[cfg(test)]` in `lib.rs`) runs five checks against the current code: the six session keys are pinned, every `order` form that was ever written decodes as expected, a session holding only an old `order` loads the rest as defaults, widths load by effect index (short lists fill even, long lists reset), and a parameter inventory is printed.
- **Plugin behaviour read from nice-plug.** The derive in `nice-plug-derive/src/params.rs` (`deserialize_fields`) logs an unknown key with `nice_trace!` and ignores it; a missing key leaves the parameter or field at its default. Nothing in the load path returns an error to the host.
- **Not measured.** No tagged release was built or loaded in this session. The `cargo test --lib` build from the worktree hit an internal compiler error in the `colorchoice` crate on the installed rustc (1.99.1), so the worktree's `target/debug` was seeded from the main checkout's cache, and the build then passed. Generating fixtures from eleven tags is a follow-up (see Consequences).

## Measurements

What each release saved, from the tags:

| Release | Persisted session keys | `order` form | `KINDS` (effects in widths) | Preset `board_*` keys | `#[id]` strings |
|---|---|---|---|---|---|
| v0.1.0 | none (parameters only) | none | none | none | 22 |
| v0.2.0 | `order` | version 1, seven numbers | none | none | 38 |
| v0.3.0 | `order`, `widths` | version 1 | 17 | none | 67 |
| v0.4.0 | `order`, `widths`, `user-preset`, `nam-path`, `ir-path` | version 2 (Split, ADR 0019) | 21 | `board_slot_*`, `board_path_*`, `board_width_*` | 79 |
| v0.5.0 | as v0.4.0 | version 2 | 21 | as v0.4.0 | 80 |
| v0.5.1 | adds `board-page` | version 2 | 21 | as v0.4.0 | 80 |
| v0.5.4 | as v0.5.1 | version 2 | 21 | as v0.4.0 | 82 |
| v0.6.0 | as v0.5.1 | version 2 | 22 | as v0.4.0 | 165 |

- **Parameter ids.** Every `#[id]` string in v0.1.0 (22) still exists in the current source. The set difference is empty, so no id was renamed or dropped. This is a string-level check across all enums and parameters, not a per-parameter one: an enum variant renumbered inside the same id would pass it.
- **Current `origin/main` (9aa3b0c), measured by the prototype.** 172 parameters in the map, 22 of them hidden, 150 visible. Six session keys. A default session serializes to 116 bytes across those keys.
- **`order` in the code today.** `from_indices` accepts seven numbers (version 1) or `2` and seven numbers (version 2); it returns `None` for a repeated effect, a number with no `Pedal`, or a wrong length. `ChainOrder::set` maps `None` to the default board. Hidden in that reading: a session that a future version wrote in a new form loads as the default board, silently.
- **`widths` in the code today.** `PedalWidths::set` takes up to `KINDS` numbers. A shorter list fills the rest with 1.0. A longer list, or an empty one, resets every width to 1.0, the whole row even.

## What the old versions tell us

1. **The state is the parameters plus six keys, and the keys are the risk.** The parameter ids are the same across all releases. The keys were added one release at a time, and each one's values have a shape that only that release understood: `order` version 1 and version 2, the widths list by effect index, the preset board keys by slot and effect index. A key lost in a rename loads as the default silently, so a test that only checks "no error" passes.
2. **Forward compatibility is worse than backward.** A v0.6.0 session opened by a future version with a new effect number, or a longer widths list, loses the board or every width without a message. That is the same mechanism as the backward case, in the other direction, and it needs a version key, not a test.
3. **Presets have no version at all.** A preset holds parameter values by id and the board by slot and effect number. Missing keys mean the defaults (path A, even widths). That is consistent, but it means a preset written by v0.4.0 cannot say it came from v0.4.0, so a later change to what a slot number means cannot be told apart from an old preset.

## Options

**A. Golden fixtures from each tag (recommended).** For each tag v0.1.0 to v0.6.0, check the tag out in a throwaway worktree, add a small test-only generator that builds the default-state params, sets a known state (every pedal on, a board in version-2 form where the release supports it, widths set, nam/ir paths set, preset keys written as that release wrote them) and writes `serialize_fields()` plus the parameter values as JSON to `tests/fixtures/sessions/<tag>.json`. The fixtures are plain JSON and need no runtime dependency (`serde_json` is already a dependency). The test loads each fixture into the current `BassPedalboardParams` and asserts the values, not just that nothing panicked:
- every kept parameter id has the same normalized value the tag saved;
- `order` and `widths` decode to the board and widths the tag saved;
- the replaced controls (the 22 hidden ids) load and are hidden, and their values are not read by the engine;
- preset files from each tag decode to the same board and the same parameter values.

**B. Only the prototype checks in this ADR.** Cheap and runs now, but it checks the decoding of hand-written strings, not what a real release wrote. It misses a key the release wrote in a form nobody typed by hand.

**C. Sound-level golden renders.** Render each fixture through the engine and compare audio to the tag's output. This is what would catch the sound change, but the sound changed on purpose (defaults moved, replaced controls changed meaning), so a render comparison would fail for every intended change. Rejected for loading; the sound is covered by each pedal's own tests and the ADRs that changed it.

**Migration hooks, state version.**
- **D. No version key (current).** Keys are read by presence, and a breaking change needs a new key. Works until a change needs to say "this value means something else now", which for `order` and `widths` already happened (version 2). It also gives no way to tell a future session from a damaged one.
- **E. Add a `state-version` persist key now, with a migration table (recommended).** Writing `state-version` = 1 costs one persist key. An older version ignores unknown keys (the derive traces and skips them), so it stays readable backwards and forwards. A `migrate(&mut BTreeMap<String, String>)` hook runs before `deserialize_fields`, with a list of steps keyed by version (absent = 0, meaning v0.1.0 to v0.6.0 forms, which need no change). The fixture test runs the hook on every fixture and asserts it changes nothing for the current fixtures, so the hook is exercised before it is needed.
- **F. A version per key (`order-version`, `widths-version`).** Finer, but six keys and four preset forms make it hard to keep consistent. Rejected.

## What "loads correctly" means

After the sound changed on purpose, a session loads correctly when:

1. **Nothing is lost:** every persisted key the tag wrote decodes to the value the tag held (order, widths, page, paths, last preset name).
2. **Parameters keep their meaning:** for each kept id, the normalized value is the same. A replaced control keeps its hidden id and is ignored, and that is recorded per release in a table in the fixture generator, not left implicit.
3. **Defaults for new things are the defaults the user gets:** a parameter the tag did not have takes its current default, and the test checks that it is the default (the existing `param_defaults_match_the_engine_defaults`).
4. **Intended sound changes are listed, not tested as equal:** a table per release names each default that moved (for example v0.6.0's tremolo square to shape) so a reviewer can see what a loaded session will now sound like. The test checks the table is non-empty for a release that changed a default, not the audio.

## Recommendation

- Build the **fixture generator** and the **load test** (option A) in a follow-up PR, one tag at a time with the colorchoice cache seeded, starting with v0.2.0 (the first with a persisted key).
- Add the **`state-version` key and the migration hook** (option E) in the same follow-up, with the hook empty, so the first breaking change needs only a new step.
- Keep the five prototype checks in `src/compat_research.rs` as the cheap, always-on layer. Promote them to real tests with the fixtures.
- Keep the presets' board keys as they are. Add a `preset-version` only when a preset key changes meaning.

## Consequences

- No plugin behaviour changes now. The prototype is `#[cfg(test)]` and the release build is unaffected.
- The follow-up needs a stable way to build eleven old tags. Each tag's build differs in dependencies, so the generator should run in a clean worktree per tag, and the `colorchoice` ICE on rustc 1.99.1 needs either a pinned toolchain for the test or the seeded cache. This ADR does not settle that.
- A session written by a future version still loads as the default board when its `order` is unknown. The `state-version` key lets a future version say so, but an old reader still cannot tell the user why. Say that in the release notes for any version that changes a persisted form.
- The 22 hidden ids are kept for good. A hidden id costs one parameter in the host's list and nothing else, so the fixture test may assert them forever.

## What was built

- **Always-on checks, as real tests in `src/session_tests.rs`:** the six session keys are pinned, every `order` form that was written (version 1, version 2 and the damaged ones) decodes, a session with only an old `order` loads the rest as defaults, widths load by effect index and a longer list resets them, and at least 19 replaced controls stay as hidden parameters. The prototype `src/compat_research.rs` is deleted; its measurement print became an assertion.
- **Not built, from the recommendation:** the per-tag golden fixtures (option A: a session written by each release, generated in a clean worktree per tag, with `tests/fixtures/sessions/<tag>.json`) and the `state-version` key with its migration hook (option E). Both are the follow-up the ADR describes. Until they exist, the checks above use hand-written strings, which is the weaker option B this ADR set aside.
- Nothing in the plugin, the presets or the installer changed.
