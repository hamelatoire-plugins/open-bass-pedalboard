# Open Bass Pedalboard

A bass pedalboard plugin (VST3 and CLAP, plus an Audio Unit on macOS) in Rust, built with nice-plug and egui: a built-in tuner first in the chain (ADR 0026), then seven slots each holding one of twenty-three bass-voiced effects (compressor, multiband compressor, octaver, pitch shifter, amp drive, bass overdrive, envelope filter, chorus, delay, graphic EQ, synth, fuzz, noise gate, phaser, flanger, tremolo, reverb, wah, freeze, NAM Amp, Cab IR, bitcrusher, DI preamp) or a Split or Merge (ADR 0019), in a chain the user can reorder, each with a footswitch and knobs, voiced to keep the low end. A Split sends the chain down two paths, A and B, that a Merge joins again. `README.md` covers the features, how to build it and the release process. `docs/adr/` records why things are the way they are: read the ADR before changing what it covers. An ADR marked `proposed` isn't built on `main`.

## Commands

```sh
cargo test --lib                                      # filters, pedals and board tests
cargo xtask bundle bass-pedalboard --release          # target/bundled/OpenBassPedalboard.vst3 and .clap
cargo run --release --bin bass-pedalboard-standalone -- --input-device ""
```

Check changes to the editor in a host or the standalone, since the tests only cover the processing. Listen to changes to a pedal on a real bass too: the tests check pitch, levels and stability, not how it sounds.

## Where things are

- `src/dsp.rs`: biquads, the state-variable filter, the delay line and the footswitch fade.
- `src/chain.rs`: which effect is in each slot, and which path (A or B) it's on, saved with the session as one atomic word (ADR 0013, ADR 0018, ADR 0019). `Pedal`'s numbers are saved: never renumber them, add new effects at the end. `Tuner` (7) is built into the input now (ADR 0026): the effect list skips it, and in a slot it's an empty slot. `Split` is 17, `Merge` 18, `Nam` 19, `Cab` 20, `Crush` 21 (ADR 0025) and `Overdrive` 25 (ADR 0072; 22 to 24 are left to the effects added beside it). `ALL` is a slice in number order, and `KINDS` is the number space.
- `src/user_presets.rs`: copied unchanged from Open Lo-fi (its ADR 0016): the preset files, with save, load, delete and the folder. Don't edit it here. `src/preset_menu.rs`: the header's preset menu and the board in a preset (ADR 0020). Presets leave out Input and Output (`KEPT`).
- `src/pages.rs`: which page of a split board each slot is on, how a page's pedals make rows of four, and the saved `board-page` (ADR 0024). Editor only.
- `src/layout.rs`: each pedal's saved width and how a row shares its room (ADR 0014). The editor only.
- `src/effects.rs`: the ten effects added in ADR 0018, and the bitcrusher (ADR 0025) and the DI preamp (ADR 0055). `src/crusher.rs`, `src/quantize.rs` and `src/filter.rs`: the bitcrusher's DSP, copied unchanged from Open Bitcrusher (ADR 0025), so a fix goes there too. `src/pitch.rs` and `src/analyzer.rs`: the tuner's pitch detection, copied unchanged from Open Guitar Tuner; a fix goes there too. `src/stretch_fit.rs`: the tuner's stretch fit for the cents readout (ADR 0049), beside them.
- `installer/`: the Windows installer (`windows/`, ADR 0007), the macOS package (`macos/`, ADR 0009) and the Linux packages (`linux/build.sh`: .deb, .rpm and Arch, system-wide, ADR 0023).
- `src/oversampling.rs`: the 2x polyphase IIR half-band that the drive and fuzz clippers run through, and the dry path's 3-sample alignment (ADR 0053).
- `src/analogue.rs`: the helpers that make the digital pedals sound more analogue (ADR 0025): anti-aliasing for the fuzz and drive clippers' antiderivatives, the delay's tape wow and flutter, the chorus's bucket-brigade tone and the loop's saturation. Zero latency.
- `src/auto_gain.rs`: auto gain, under Output (ADR 0022). Off, it's exactly unity; keep `switching_auto_gain_off_returns_to_a_bit_exact_bypass` passing.
- `src/amp.rs`: the NAM Amp and Cab IR pedals (ADR 0021). `src/cabinet.rs`: the built-in cabinet the Cab IR pedal plays with no IR loaded (ADR 0040), its speaker, enclosure and mic as biquads. `src/loading.rs`: their loader, adapted from Open NAM Player. `src/nam/`, `src/resample.rs`, `src/convolver.rs`, `src/ir.rs` and `src/engine.rs` are copied unchanged from Open NAM Player; a fix goes there too.
- `src/pedals.rs`: the pedals and the `Board` that runs them in the saved order (ADR 0003, ADR 0004, ADR 0013). `Board::run_paths` runs the effects between a Split and its Merge on path A or B, with `Splitter` (the crossover, or both paths at half level) and `Merger` (levels, pans, phase flip) either side. `Settings` holds the defaults every parameter takes.
- `src/lib.rs`: parameters, one nested group per pedal, and what the editor reads. `src/editor.rs`: the window: a stompbox per pedal with its knobs, footswitch and a display drawn from the same helpers the engine uses (`comp_gain_db`, `drive_tone_stack`, `filter_q`, `eq_band`, `Coeffs::magnitude_db`), wired by a cable in signal order. With a Split the board shows pages (ADR 0024): an overview strip and MAIN, PATH A and PATH B tabs above one page (`pedalboard`, `page_cables`, `overview`, `page_tabs`, `path_switch`). Check it at the minimum size (900 x 600) too.
- Every effect is voiced for bass guitar: keep the low end solid (crossovers, low cuts, clean-lows blends) and track down to 25 Hz.
- A new pedal or control goes into `Settings`, the pedal, `BassPedalboardParams`, the editor and `param_defaults_match_the_engine_defaults`.

## Rules the code depends on

- **Real-time safe `process`:** allocate nothing in `process` and never lock on the audio thread. `assert_process_allocs` fails debug builds that allocate in `process`, and `processing_never_allocates` makes the same check in the tests; keep it passing.
- **Engines come through the mailboxes:** the NAM and Cab engines are built off the audio thread and handed over through `Engines`; the audio thread retires old ones instead of dropping them (ADR 0021). Only the loader and the editor lock the file paths and statuses.
- **Latency is reported, and only two things add any:** the NAM pedal when its capture is resampled (ADR 0021), and the pitch shifter, two periods of the lowest note, whenever it's on the board, on or off (ADR 0057). **No footswitch may change the latency:** nice-plug tells a CLAP host about a change outside `activate`, which CLAP 1.2 forbids, so the pitch shifter delays by its latency when off too, and the drive's and fuzz's 3-sample oversampling isn't reported (ADR 0078, to undo when nice-plug is fixed). `Board::latency` goes to the host from `activate()` and `process`, and a split board delays the other path to match (ADR 0021).
- **The order is one atomic word:** the editor writes the whole board (order and paths) with `ChainOrder::set_layout` and the board fades around a change (`changing_the_order_fades_instead_of_clicking`, `moving_an_effect_to_the_other_path_fades_instead_of_clicking`). Don't store it in pieces.
- **Everything off is a bit-exact bypass, and nothing else adds latency (but the two above, delayed by them):** `every_pedal_off_is_a_bit_exact_bypass`, ADR 0003. Pedals start off.
- **No NaNs or denormals out:** non-finite input is treated as silence and outputs are flushed (`nan_free_with_everything_on_at_extremes`).
- **Saved identities are permanent:** hosts save the parameter `#[id]`s, enum variant `#[id]`s, nested `id_prefix`es, the `order`, `widths`, `board-page`, `nam-path` and `ir-path` persist keys and `Pedal`'s numbers (ADR 0013, ADR 0014). `order` is seven numbers (version 1) or the number 2 and seven numbers, each with 32 added on path B (version 2, ADR 0019); keep both readable. The split and merge parameters are `split_*` and `merge_*`. A replaced control keeps its id as a hidden, unused parameter so old sessions load (`the_v0_1_0_ids_that_were_replaced_still_load_but_are_hidden`, ADR 0010, 0011, 0015, 0016). Hosts also save `CLAP_ID`, `VST3_CLASS_ID`, the AU's and the AUv3's manufacturer and subtype codes and the AUv3's bundle identifiers in `au/CMakeLists.txt` (ADR 0008, ADR 0073), the installer's `AppId` (ADR 0007), the macOS package identifiers (ADR 0009) and the Linux package names (ADR 0023). Renaming one breaks every saved session or install, so add new ones beside the old ones.
- **Preset keys are permanent:** `user-preset` (the last preset, ADR 0020) and the board keys in preset files, `board_slot_<slot>`, `board_path_<slot>` (1 on path B, ADR 0019; missing is path A) and `board_width_<effect>`, are saved like the IDs above. No parameter may use a `board_` prefix (`no_parameter_id_is_a_board_key`).
- **GPL-3.0-or-later:** the project's licence (ADR 0002). A new dependency needs a GPL-compatible licence. Keep NAM Core's MIT notice in the README while `src/nam/` follows its code.

## Pull requests

- `main` only accepts pull requests, and a ruleset requires the checks `Build windows`, `Build linux` and `Build macos-universal` by name. Renaming the build job in `.github/workflows/build.yml` means updating the ruleset. Auto-merge is on, so a pull request can be set to merge once those checks pass.
- A merged pull request publishes a release only when it has a `release:patch`, `release:minor` or `release:major` label (ADR 0006). Leave the label to the user unless they name one.
- Commit with the GitHub noreply address. The repository is public, so personal email addresses, local paths and credentials stay out of commits.
- Stage files by exact path.
- Show visible changes with screenshots in the pull request description. For changes with nothing visible, say so instead.
- After a release, `/update-website` brings `site/` up to date with it.
