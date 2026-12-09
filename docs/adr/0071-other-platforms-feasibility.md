---
status: proposed
---

# Other platforms: iOS AUv3, LV2 on Linux, a WebAssembly demo and a Raspberry Pi standalone

Open Bass Pedalboard ships as VST3, CLAP and AU on macOS, with Windows and Linux installers (ADR 0007, ADR 0008, ADR 0023). This research asks whether four other platforms are worth doing, how much each would take, and whether the GPL fits each. Its answer: **do LV2 first, then the WebAssembly demo; leave iOS and the Raspberry Pi until a measurement or a licence check says they are worth it.** Nothing in the plugin is changed by this ADR. The measurements are test-only in `src/platforms_research.rs`.

## Method

- **CPU.** `cargo test --release --lib platforms_research -- --nocapture` on the development PC (Windows, x86-64). Ten seconds of a 55 Hz pluck train at 48 kHz, stereo, fed one frame at a time through `Board::process`, best of three runs. The number is the real-time factor: how many times faster than real time the board runs. Release profile, as shipped. Wall-clock timing is printed, not asserted.
- **Not measured.** The Raspberry Pi, WebAssembly and iOS. Their Rust targets (`wasm32-unknown-unknown`, `aarch64-unknown-linux-gnu`, `aarch64-apple-ios`) are not installed on this PC, and no device was available. Where a number for them appears below it is an estimate, marked as one.
- **Licence.** GPL-3.0-or-later (ADR 0002) means every new dependency must be GPL-compatible. The App Store question is checked against secondary sources only (see below).
- **Web searches.** clap-wrapper's supported targets, LV2 and CLAP hosts, the WebAudio and Rust WebAssembly examples, the FSF's App Store position, and Pi audio latency. Primary docs were not fetched, so every fact about a third-party project below is a claim to re-check before building on it.

## Measurements

Real-time factor, higher is faster. One effect on at a time, in slot 1, the tuner empty in the others. Release build, the development PC.

| Effect | × real time | Effect | × real time |
|---|---|---|---|
| Synth | 39 | Eq | 204 |
| Phaser | 68 | Freeze | 215 |
| Flanger | 126 | Oct | 228 |
| Delay | 125 | Gate | 234 |
| Crush | 114 | Comp | 197 |
| Reverb | 147 | Fuzz | 191 |
| Drive | 142 | Tremolo | 194 |
| Filter | 167 | Chorus | 171 |
| Wah | 163 | | |

Seven at once:

- **Worst case, the seven heaviest on together** (Reverb, Freeze, Synth, Delay, Chorus, Flanger, Filter in seven slots): **24 × real time.**
- **Worst of three groups of seven** from the full effect list: **21 × real time.**

Not measured: the NAM Amp (it needs a capture file, and is likely the heaviest pedal) and the Cab IR (with a long impulse response). Both need a follow-up before any Pi or browser decision leans on them.

Reading these numbers: at 24 × real time the seven-heavy board uses about 4% of one core on this PC. That is comfortable here. On a Raspberry Pi the margin is much thinner, and the browser is between the two.

## Options

### 1. iOS and iPadOS: an AUv3 plugin

- **clap-wrapper** wraps CLAP plugins as VST3, AUv2 and a standalone build. Its Rust crate `clap-wrapper` (0.3.1) covers VST3 and AUv2 only. No AUv3 or iOS support was found, and a forum comment notes that each plugin would need to be packaged as an app extension, which is AUv3's model. Treat that as unsupported until the project says otherwise.
- **So AUv3 needs a hand-written shell.** A Swift app extension hosts the Rust DSP through a C ABI (`cbindgen`, a small `extern "C"` surface for process, parameters and the order word). The DSP core has no GUI dependency in its processing modules, but several of them derive nice-plug's `Enum` (`effects.rs`, `crusher.rs`, `quantize.rs`) and `chain.rs` uses its `PersistentField`. Those derives would move behind a feature flag or into the host layer first.
- **The UI is the largest cost.** The editor is `egui` through `nice-plug-egui`, drawn for a mouse. A touch layout on a phone-sized screen is a redesign of the pedalboard, the page tabs and the knobs (AGENTS.md asks for a 900 x 600 minimum on desktop; a phone has no such minimum to match). An `egui` build for iOS is possible in principle but is not something to rely on without a spike.
- **Licence and distribution.** GPL-3.0 and the App Store. The FSF has said since 2010 that Apple's usage rules conflict with the GPL (the GNU Go and VLC cases). That was about GPLv2 and older terms; the FSF's view is that GPLv3 closes the gap the GPLv2 left, but it is still a contested claim. The current App Store terms were not checked, and no lawyer was consulted, so this is a **blocker to decide, not a fact to rely on**. The options are: get a written view on the GPL and App Store terms; ship only a sideloaded or developer build, which needs an Apple developer account (currently $99 a year) and is limited to a small number of devices or a short provisioning window; or skip iOS.
- **Effort.** Large: a Swift shell and C ABI, a touch UI, a spike to prove `egui` on iOS, and the licence question. Measured CPU is not the constraint on a current iPad.

### 2. Linux LV2

- **nice-plug has no LV2 backend.** Neither does clap-wrapper: its supported targets are VST3, AUv2 and a standalone build, and no LV2 output was found.
- **Hosts.** Ardour's developers said in a forum thread that CLAP support is not on the work list and that a well-made patch would be accepted; a 2024 article repeats that it is lower priority. So LV2 is the format Ardour already loads and CLAP is not. Carla was not checked for CLAP and LV2 coverage, so its support is **unverified**.
- **Wrapper options.** (a) Write a small C LV2 wrapper over the Rust DSP through the same C ABI as the iOS option, with `.ttl` metadata generated from `BassPedalboardParams`. (b) Use a CLAP-to-LV2 bridge if one exists and is maintained; none was found in this research. (c) Use a host that loads CLAP and LV2 both and skip LV2 entirely. Option (a) is the only one of these that is clearly available.
- **Licence.** The LV2 headers are ISC, which is GPL-compatible. The wrapper is a new C file in this repo, under GPL-3.0-or-later.
- **Value.** Linux bassists who use Ardour, or a Linux DAW that loads LV2 only, get the plugin for the first time. The Linux installers (ADR 0023) already ship VST3 and CLAP; an LV2 bundle would be a third format on the same install.
- **Effort.** Medium: about one to two weeks for a wrapper that passes LV2 validation (`lv2lint`), exposes the parameters, and reports latency (NAM only, ADR 0021). The main risk is the parameter model: LV2 has no notion of the plugin's grouped, nested parameters, so the metadata needs a flat list.

### 3. A WebAssembly demo on the GitHub Pages site

- **Shape.** The DSP runs in an `AudioWorkletProcessor`, compiled from Rust to `wasm32-unknown-unknown` with `wasm-bindgen`. The worklet pulls 128-frame render quanta, and a small page sends the parameters over a `MessagePort`. Rust's WebAudio examples exist (the `wasm-bindgen` WebAudio example and a few small projects), but none is a full effect chain, and none was checked for maintenance.
- **Inputs.** A browser microphone through `getUserMedia`, or a file through `decodeAudioData` (the page can play a bundled bass sample so the demo works with no mic). The mic input needs a user gesture and a secure context, which GitHub Pages provides.
- **What is reusable.** `Board` runs in a worklet without a host. The blockers are `realfft` (pure Rust, so it should compile to wasm; not tested) and the NAM loader, which reads files from disk and should be left out of the demo. The tuner's pitch code is pure Rust.
- **The GUI.** The egui editor does not run in the worklet. The demo needs its own small page of sliders and footswitches, or an `eframe` web build of the editor, which is a second build target and not required for a demo.
- **Size (estimate, not measured).** A few hundred kilobytes of wasm for the board without NAM, plus the worklet and page. Not measured: no wasm target is installed, and building one would be the first step.
- **Latency.** The worklet's render quantum is 128 frames, which is 2.7 ms at 48 kHz. The browser adds its own output buffer, usually tens of milliseconds, so the demo is not a latency tool. Measure it with a loopback before quoting a figure.
- **CPU (estimate).** Browser wasm is typically one to two times slower than native release for this kind of scalar float code. So the seven-heavy case is roughly 12 to 24 × real time in a browser on a current laptop. Not measured.
- **Licence.** `realfft` and `wasm-bindgen` are MIT or Apache-2.0, so both are GPL-compatible.
- **Effort.** Medium: about two to four weeks for a usable demo with a mic and a file input, a bundled sample, and the parameter page. It needs no plugin change if it is built as a separate crate that depends on the library.

### 4. A Raspberry Pi or ARM Linux standalone

- **Targets.** `aarch64-unknown-linux-gnu` is the Pi 4 and Pi 5 target. The standalone binary (`bass-pedalboard-standalone`) already builds for Linux on x86-64; a cross build would need the same dependencies for ARM. Not tested: `cargo build --target aarch64-unknown-linux-gnu` was not run because the target is not installed here.
- **CPU (estimate).** A Pi 4's Cortex-A72 at 1.8 GHz is roughly one fifth to one eighth of a current desktop core on scalar float work, so the seven-heavy case lands at about 3 to 5 × real time. A Pi 5 (Cortex-A76 at 2.4 GHz) is roughly twice as fast. So the chain fits, with the NAM Amp unmeasured and likely the one to drop. **This must be measured on the device before anything is promised.**
- **Latency.** A pedal-style Pi setup reports sub-4 ms round trips on a Pi 4 with a stock PREEMPT kernel and ALSA (PiPedal's published results; not reproduced here). Below about 10 ms is considered adequate for playing; the target is the audio interface's, not the plugin's.
- **Audio.** `cpal` supports ALSA and JACK on Linux, and the plugin's standalone path uses the host's backend; the exact backend the standalone uses was not checked in this research.
- **The hardware is the real work.** A hardware pedalboard needs an audio HAT, a footswitch GPIO layer, a small display and a case. The software side is a headless or small-screen front end, which the egui editor could drive on a touchscreen if the editor is shown fullscreen. That is a product decision, not a porting task.
- **Licence.** Fine: the Pi's Linux and ALSA are GPL-compatible, and so are the Rust dependencies.
- **Effort.** Large. A cross build and a measured soak test are about a week; a working headless pedal with footswitches and a display is months of hardware work.

## Ranking

| # | Platform | Value | Effort | Licence risk | Recommendation |
|---|---|---|---|---|---|
| 1 | LV2 on Linux | Medium: a format Ardour and LV2 hosts already load | Medium (1–2 weeks) | None | **Do first.** The DSP is already separable; the wrapper is a C shim. |
| 2 | WebAssembly demo | High for visibility: a playable demo on the Pages site | Medium (2–4 weeks) | None | **Do second**, as a separate crate. |
| 3 | Raspberry Pi standalone | Medium: a hardware product, not a plugin | Large (months) | None | Measure a Pi 4 and Pi 5 first (one week); decide after. |
| 4 | iOS AUv3 | Medium to high for bassists on iPad | Large (touch UI rewrite, Swift shell) | **High**: App Store terms vs GPL unresolved | Hold until a written licence view exists. |

## Consequences

- No code or sound change: this ADR and the test-only module are the whole change.
- Before LV2 or WASM is built, check the open questions that matter most: whether Carla and Ardour load LV2 bundles from a wrapper the way they load ours, and `lv2lint` on the first build.
- Before iOS is built, the App Store question needs a written answer. Until then, do not promise an App Store build.
- Before any Pi promise, measure the NAM Amp and Cab IR on a real Pi 4 and Pi 5 (cross-build with `aarch64-unknown-linux-gnu`).
- The measured numbers are from one PC. They show headroom on desktop, not on any target.
