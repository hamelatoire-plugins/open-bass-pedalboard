---
status: accepted
---

# Host compatibility: block size is the one measured fault, and validators should run in CI

This records a research pass on how Open Bass Pedalboard behaves in the hosts it has to run in: editor resizing and DPI, keyboard focus, nested parameter groups, state save and restore, the saved `order` word, latency reports, tempo and transport for the tempo-synced delay and tremolo, and offline render. It also proposes a hand-run test matrix and the validators to add to `.github/workflows/build.yml`.

Nothing in the plugin changes. The measurements come from a test-only prototype, `src/hosts_research.rs`, registered in `src/lib.rs` under `#[cfg(test)]`. Run them with `cargo test --lib hosts_research -- --nocapture`.

## Result in one paragraph

Measured on the board, the plugin's output **depends on the host's block size** when the block is not a multiple of the 64-frame chunk the board runs in. At a host block of 1 frame the stereo output differs from a single-call run by up to 0.021 (peak), at 7 frames by 0.016, and at 100 frames by 0.012. Blocks of 64, 512, 1024 and 4096 match exactly. The difference shows with each effect on its own, and it is not caused by the per-block settings calls. It reaches almost every frame (94,628 of 96,000), so it is a real, continuous difference, not a click. I have not yet found the line that causes it, so the cause is open. Hosts that use 480 or 441 frames are not yet measured here, and those are the likeliest sizes to hit it. Everything else checked on the board is clean: five sample rates, no-tempo operation, and the saved order word. The host-specific claims (Logic, Reaper, Bitwig, Live, FL Studio, Cubase, Studio One) are **not verified**: the web results were thin, and each is listed below as a hand-test item, not a finding. I recommend adding `clap-validator` and `pluginval` to CI and fixing the block-size dependence first.

## Method

- **Host driving.** The prototype copies `OpenBassPedalboard::process` (`src/lib.rs`): for each host block it sets the tempo, the settings and the order, then cuts the block into `amp::CHUNK` frames for `Board::process_chunk`. A reference run is one host block of the whole input.
- **Input.** Two seconds at 48 kHz: a decaying 55 Hz pluck with its octave, the right channel a little different. Stereo for most cases, mono for the mono layout.
- **Chain.** Compressor, drive, chorus, tempo-synced delay, tempo-synced tremolo (quarter note), reverb and EQ, all on, in the order Comp, Drive, Chorus, Delay, Tremolo, Reverb, Eq. Tempo 120 BPM unless noted.
- **Metric.** The largest absolute sample difference from the reference, over both channels.

## Measurements

**Block size, stereo, full chain** (`block_size_does_not_change_the_output`)

| host block (frames) | max abs diff vs one block |
|---|---|
| 1 | 2.14e-2 |
| 7 | 1.59e-2 |
| 64 | 0 |
| 100 | 1.20e-2 |
| 512 | 0 |
| 1024 | 0 |
| 4096 | 0 |

**Block size, mono** (`block_size_does_not_change_the_mono_output`): 1 frame 2.19e-2, 64 frames 0, 512 frames 0.

**Each effect alone** (`block_size_per_effect`). Every effect shows the same pattern. Block 1: comp 3.2e-2, drive 2.3e-2, chorus 2.4e-2, delay 2.4e-2, tremolo 2.3e-2, reverb 2.4e-2, EQ 2.4e-2. Block 7: 1.7e-2 to 2.4e-2. Blocks 64 and 512: 0 for all.

**Is it the per-block setters?** No. With `set_tempo`, `set_block` and `set_order` called once for the whole run (`block_size_with_setters_called_once`), the differences are the same: 2.14e-2 at 1 frame, 1.59e-2 at 7, 1.20e-2 at 100.

**Where it sits** (`where_the_block_size_difference_sits`): at host block 1, 94,628 of 96,000 frames differ, the first at frame 241 and the last at the end. So it is not a start-up transient.

**Sample rates** (`every_common_sample_rate_gives_a_finite_board_without_latency`): 44.1, 48, 88.2, 96 and 192 kHz all give finite output, rms 0.314, 0.262, 0.242, 0.210 and 0.114, with latency 0 and no NaN.

**No tempo** (`a_host_without_tempo_still_gives_a_finite_signal`): with `None` as the host tempo, output is finite and peaks at 0.904. The synced delay and tremolo fall back to their own time and rate controls, which is also covered by `tempo_sync_without_a_host_tempo_uses_the_time_knob`.

**Saved order word** (`every_layout_survives_the_saved_word`): the default order, a split board with Split at slot 2, Merge at slot 6 and path B flags on slots 3 and 4, and a NAM and Cab board, all round-trip through `ChainOrder::set_layout` and `layout` unchanged.

**NAM latency with no model** (`nam_in_the_chain_without_a_model_adds_no_latency`): 0 samples. The latency that matters, a loaded and resampled model, is not measured here: the prototype has no NAM fixture.

## Reading the code

- **Editor size.** `WINDOW_SIZE` is 1120 × 700 and `MIN_SIZE` is 900 × 600 (`src/editor.rs`); the resize hint is resizable with that minimum. The standalone build turns on nice-plug's `unsafe_standalone_dpi_fix` (`Cargo.toml`); the plugin's own DPI handling inside a host is left to the host and to nice-plug-egui, which uses an initial scale of 1.0 outside macOS (from its source, not run here).
- **State.** `order`, `widths`, `board-page`, `user-preset`, `nam-path` and `ir-path` are `#[persist]` fields (`src/lib.rs`). `order` is one atomic word (`ChainOrder`), which is what `every_layout_survives_the_saved_word` checks.
- **Latency.** The plugin reports `Board::latency()` in `activate()` and again on each `process` when it changes (`src/lib.rs`). Only a NAM slot can change it: it is nonzero only when a resampled model is in the chain. Moving the NAM slot in or out, or a model finishing loading, changes it during playback. Whether a host applies a change made mid-playback is not verified here.
- **Tempo.** `process` reads `context.transport().tempo` per host block and passes it to `Board::set_tempo`. The delay and tremolo use it only when their sync is on.
- **Nested groups.** One nested group per pedal, with `id_prefix`, in `src/lib.rs`. Whether a given host lists them as groups is not checked here.

## Web research, and what it did not settle

The search results were thin for every host. Each item below is a lead to check by hand, not a finding:

- **Logic (AU).** Older Apple developer threads say Logic may ignore latency changes sent after initialisation, and may not apply a change during playback. These are 2016-era and JUCE-era reports, not nih-plug or clap-wrapper reports.
- **Reaper, FL Studio, Cubase.** Forum reports say per-monitor DPI hosts leave scaling to the OS, and that FL Studio can size a wrapped window wrongly when its GUI scale differs from Windows. These are JUCE-era reports, not nih-plug ones.
- **Bitwig.** One community report says a CLAP build did not receive the host tempo while the VST3 build did. Unconfirmed, and about another plugin.
- **nih-plug and clap-wrapper.** No specific open issues on Logic, parameter groups or DPI were found.

## Test matrix for a person to run

Run each check in each host on Windows and macOS, with the plugin at the default and at the minimum size, and with a real bass.

| check | how | automatable? |
|---|---|---|
| loads, scans, shows the editor | open the plugin in the host | pluginval (VST3) and clap-validator (CLAP) cover load and basic conformance |
| editor resize and minimum size | drag to 900 × 600 and back, change the Windows display scale to 125 % and 150 % | no |
| keyboard focus | type into the preset name and a knob, then leave the editor | no |
| parameter automation, nested groups | write automation on a knob in each group, then reload | partly (pluginval runs parameter tests) |
| state save and restore | save a session with a split board and a moved effect, reopen it | partly (`the_order_is_saved_with_the_session` covers the bytes) |
| latency | with NAM and a model on, check the host's delay compensation before and after moving the NAM slot | no |
| tempo and transport | sync the delay and tremolo, play, stop, change the tempo | no |
| offline render | bounce a bass part at each host block size the host offers (64, 480, 512 and 1024 where available) | no; the prototype covers the block-size dependence |
| auto gain, tuner mute | switch on in the host, check the output level and the mute | no |

Hosts to test: Logic Pro (AU, macOS), Reaper, Bitwig Studio, Ableton Live, FL Studio, Cubase, Studio One. A host that is not installed is recorded as not tested.

## Options

1. **Fix the block-size dependence first, then rerun the research.** Likely the right first step, because a host that renders at 480 frames gets a different sound from one that renders at 512. Cause not yet found; the next step is to bisect inside `Board::process_chunk` (tuner, auto gain, the swap fade and the per-pedal `run` path) with the prototype, not to guess.
2. **Accept it, and document it.** Cheap, but the sound differs between hosts and between offline and real-time. Not recommended.
3. **Run the processing at a fixed internal block size.** Feed the board whole 64-frame chunks regardless of the host block, carrying the remainder across calls. Removes the dependence if the cause is the chunk boundary. Costs a small buffer and some latency (under 64 frames, not reported) and changes the code path, so it needs the existing tests and a listen.

## Validators for `.github/workflows/build.yml`

Recommend, not done here (the task was research only, and CI changes need the ruleset check names kept as they are):

- **`auval`**: already in the macOS job. Keep it.
- **`clap-validator`** (free-audio): run `validate` on the `.clap` bundle in the Windows and Linux jobs after the bundle step, pinned to a release binary. It runs its tests in separate processes, so a crash is reported as a failure, not a stuck job. Verify the flags against its own help before adding them.
- **`pluginval`** (Tracktion): run it headless on the VST3 bundle in the Windows job, at a fixed strictness level, so a host-visible fault fails the build. It also covers parameter tests on VST3 and AU.
- **The VST3 SDK validator**: an option for the VST3 bundle; more setup than pluginval, so it can wait.

Keep the three job names `Build windows`, `Build linux` and `Build macos-universal` as they are, since the ruleset requires them.

## Recommendation

1. Find the cause of the block-size dependence with a bisect inside `Board::process_chunk`, using the prototype. Measure 480 and 441 frames too. Fix it in a separate change, which needs a listen on a real bass.
2. Add `clap-validator` to the Windows and Linux jobs and `pluginval` to the Windows job, behind a pinned version, in a separate change. Keep `auval`.
3. Run the hand matrix above once in Logic, Reaper and Bitwig before the next release, since those are where the notes point.

## Caveats

- The web results were thin and mostly about other plugin frameworks. No host claim here is verified.
- The block-size difference is measured, not heard. It is about 0.02 of full scale at most; its audibility has not been tested.
- The prototype runs the board in a debug test build. Timing was not measured.

## What was built

- **The block-size fault is already fixed on main (v0.6.2).** The prototype's checks now run as real tests in `src/host_tests.rs`: host blocks of 1, 7, 64, 100, 441, 480, 512, 1024 and 4096 frames give the same output as one block, stereo and mono, each effect alone and the busy chain, and the same for five sample rates. They assert, and they pass. The bisect in recommendation 1 wasn't needed, so no board code changed.
- **Validators, as a new job `validate` in `.github/workflows/build.yml`.** It is not in the ruleset and has `continue-on-error`, so a failure shows on the pull request without blocking a merge. It runs `clap-validator` 0.4.1 (pinned) on the CLAP bundle on Windows and Linux, and `pluginval` v1.0.4 (pinned) at strictness 5 on the VST3 bundle on Windows. The `pluginval` flags come from its README; `clap-validator validate <plugin>` comes from its README. Neither was run here, so the first CI run is the first check of the steps.
- The three required jobs keep their names. `auval` stays. The test step also runs `cargo test --example listen` (ADR 0067).
- The hand-run matrix above is unchanged: Logic, Reaper and Bitwig still need a person to run it before the next release.
- Prototype `src/hosts_research.rs` deleted.

