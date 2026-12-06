# Open Bass Pedalboard

A bass pedalboard in VST3 and CLAP formats (plus Audio Unit on macOS), written in Rust with
[nice-plug](https://codeberg.org/RustAudio/nice-plug) and egui: seven pedals in one chain, each
with its own footswitch and knobs, built to keep the low end solid. Free software under the
GPL-3.0-or-later.

<img src="docs/screenshots/plugin.png" alt="Open Bass Pedalboard with five pedals on: seven coloured stompboxes wired in order by a cable from the input to the output, each with its knobs, a live display (gain reduction, octave waveform, clipping curve, filter sweep, chorus sweep, echoes, EQ curve) and a footswitch, and input and output meters">

## The pedals

The order is fixed, as on a real board ([ADR 0003](docs/adr/0003-a-fixed-chain-of-seven-pedals.md)).
Every pedal starts off, and with all of them off the sound passes through unchanged.

1. **Compressor**: Sustain, Level, and a gain-reduction readout.
2. **Octaver**: a note one octave down (Octave) beside the original (Dry). Plays one note at a time.
3. **Overdrive**: Drive, Tone, Level and a Blend knob that keeps clean bass beside the distortion.
4. **Envelope filter**: a filter that opens (UP) or closes (DOWN) with how hard you play. Sens,
   Range, Res and Mix.
5. **Chorus**: Rate, Depth and Mix. The lows stay out of the chorus.
6. **Delay**: Time (up to 1 s), Repeats and Mix. Each repeat is darker.
7. **EQ**: Bass (100 Hz), Mid (500 Hz) and Treble (3 kHz), up to 12 dB each way.

Each pedal has a footswitch and a light, and a screen that shows what it does as you play: the
compressor's curve and gain reduction, the octave under the note, the clipping curve, the
filter's live cutoff, the chorus sweep, the echoes and the EQ curve. A cable runs from the input
to the output in signal order. Plus **Input** and **Output** levels and meters. Mono or stereo. Footswitches fade over 10 ms, so
switching doesn't click. No pedal adds latency. Drag the corner to resize the window. Drag a knob
up or down to turn it, hold Shift for fine steps, and double-click to reset it.

How each pedal keeps the low end is in [ADR 0004](docs/adr/0004-bass-voiced-pedals.md). The
overdrive doesn't oversample, so very high drive with the Tone knob up can alias.

## Building

```sh
cargo xtask bundle bass-pedalboard --release
```

This writes `target/bundled/OpenBassPedalboard.vst3` and `OpenBassPedalboard.clap`. On Windows,
copy them to `C:\Program Files\Common Files\VST3` and `C:\Program Files\Common Files\CLAP`, or
use the installer below.

Every push to `main` and every pull request is built for Windows, Linux and macOS (universal:
Apple Silicon and Intel) by `.github/workflows/build.yml`. The bundles are attached to each run
as artifacts.

The macOS build also has `OpenBassPedalboard.component`, an Audio Unit for Logic, GarageBand and
other hosts that only load Audio Units. It's the CLAP wrapped with
[clap-wrapper](https://github.com/free-audio/clap-wrapper). To build it on a Mac, run
`./au/build.sh` after `cargo xtask bundle-universal bass-pedalboard --release`
([ADR 0008](docs/adr/0008-audio-unit-through-clap-wrapper.md)).

The macOS builds aren't signed, so macOS blocks them at first. After copying them to
`~/Library/Audio/Plug-Ins/VST3`, `~/Library/Audio/Plug-Ins/CLAP` and
`~/Library/Audio/Plug-Ins/Components`, clear the quarantine flag with
`xattr -dr com.apple.quarantine` on each bundle.

There's also a standalone app:

```sh
cargo run --release --bin bass-pedalboard-standalone -- --input-device ""
```

Tests: `cargo test --lib`.

## Releases and installers

A merged pull request with a `release:patch`, `release:minor` or `release:major` label publishes a
GitHub release with the plugins zipped per platform, a Windows installer and a macOS package
([ADR 0006](docs/adr/0006-release-label-on-the-pull-request.md),
[ADR 0007](docs/adr/0007-windows-installer-with-inno-setup.md),
[ADR 0009](docs/adr/0009-macos-installer-with-pkgbuild.md)).

## Licence

GPL-3.0-or-later. See [COPYING](COPYING) and [ADR 0002](docs/adr/0002-gpl-licence.md).
