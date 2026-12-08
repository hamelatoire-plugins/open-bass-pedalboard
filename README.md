# Open Bass Pedalboard

A bass pedalboard in VST3 and CLAP formats (plus Audio Unit on macOS), written in Rust with
[nice-plug](https://codeberg.org/RustAudio/nice-plug) and egui: seven pedals in one chain, each
with its own footswitch and knobs, built to keep the low end solid, and parallel paths to split the bass
and join it again. Free software under the
GPL-3.0-or-later.

<img src="docs/screenshots/plugin.png" alt="Open Bass Pedalboard with five pedals on: seven coloured stompboxes wired in order by a cable from the input to the output, each with its knobs, a live display (gain reduction, octave waveform, clipping curve, filter sweep, chorus sweep, echoes, EQ curve) and a footswitch, and input and output meters">

## The pedals

This is the usual order, and a new instance starts in it ([ADR 0003](docs/adr/0003-a-fixed-chain-of-seven-pedals.md)).
**Drag a pedal by its name** to another slot to change the order ([ADR 0013](docs/adr/0013-reorderable-pedals.md)),
and **drag the border between two pedals** to make one wider and the other narrower; double-click it to even
them out ([ADR 0014](docs/adr/0014-resizable-pedals.md)). **Reset** in the header puts back the usual
order and widths. Both are saved with the session.
Every pedal starts off, and with all of them off the sound passes through unchanged.

1. **Compressor**: Input, Attack, Release, Ratio (4:1, 8:1, 12:1, 20:1) and Output, with a
   gain-reduction ladder of lights over its curve ([ADR 0011](docs/adr/0011-compressor-with-input-attack-release-and-ratio.md)).
2. **Octaver**: Direct, +1 Oct, −1 Oct and −2 Oct levels. Plays one note at a time
   ([ADR 0012](docs/adr/0012-octaver-with-up-and-two-down.md)).
3. **Amp drive**: Level, Blend, Presence and Drive, and a Bass, Mid and Treble tone stack with
   switches that move Bass (80/40 Hz) and Mid (500 Hz/1 kHz) ([ADR 0016](docs/adr/0016-amp-drive-with-a-tone-stack.md)).
4. **Envelope filter**: Dry, FX, Decay, Q and Sens, opening (UP) or closing (DOWN) with how hard you
   play ([ADR 0015](docs/adr/0015-envelope-filter-with-dry-fx-and-decay.md)).
5. **Chorus**: E.Level, Low Filter (how much low end goes into the chorus, Cut to Flat), Rate and
   Depth ([ADR 0017](docs/adr/0017-chorus-low-filter.md)).
6. **Delay**: Time (up to 1 s), Repeats and Mix. Each repeat is darker.
7. **Graphic EQ**: seven sliders at 50, 120, 400, 500, 800 Hz, 4.5 and 10 kHz, ±15 dB each, and
   a Level slider, with the response drawn behind them ([ADR 0010](docs/adr/0010-seven-band-graphic-eq.md)).

### More effects

Click a pedal's name to pick another effect for its slot ([ADR 0018](docs/adr/0018-seventeen-effects-in-seven-slots.md)).
Besides the seven above there are ten more, all voiced for bass guitar:

- **Tuner**: built into the Input column, always first in the chain, so it never takes a slot
  ([ADR 0026](docs/adr/0026-the-tuner-is-built-in-first.md)). It reads down to a five-string's low B, with
  **TUNE** and **MUTE/THRU**.
- **Synth**: follows your note with one of eleven voices, from Saw and Square to Wobble, Glide and Ghost.
- **Fuzz**: with clean lows kept under it. **Noise gate**: threshold and release.
- **Phaser** (above 120 Hz only), **flanger** (lows kept out) and **tremolo** (sine or square).
- **Reverb**: with a low cut so it doesn't muddy the bass. **Wah**: a bass range, automatable.
- **Freeze**: holds the note you just played.
- **Bitcrusher**: bit depth and sample rate, with clean lows kept under the crush so the fundamental stays
  solid ([ADR 0025](docs/adr/0025-bitcrusher-from-open-bitcrusher.md)).

<img src="docs/screenshots/effect-picker.png" alt="The effect list open under a pedal's name, with all seventeen effects and the slot each is in">

Each pedal has a footswitch and a light, and a screen that shows what it does as you play: the
compressor's curve and gain-reduction lights, the octaves in the output wave, the clipping curve, the
filter's live cutoff, the chorus sweep, the echoes and the bitcrusher's stepped wave; the EQ draws its curve behind its sliders. A cable runs from the input
to the output in signal order. Plus **Input** and **Output** levels and meters. Mono or stereo. Footswitches fade over 10 ms, so
switching doesn't click. No pedal adds latency. Drag the corner to resize the window. Drag a knob
up or down to turn it, hold Shift for fine steps, and double-click to reset it.

How each pedal keeps the low end is in [ADR 0004](docs/adr/0004-bass-voiced-pedals.md). The
overdrive doesn't oversample, so very high drive with the Tone knob up can alias.

### Parallel paths

A **Split** pedal sends the bass down two paths, A and B, and a **Merge** pedal joins them again
([ADR 0019](docs/adr/0019-parallel-signal-paths-with-a-splitter-pedal.md)). Effects between the two
are on path A or B: the **A/B** switch on each one puts it on the other path. With a Split the board
shows one page at a time, MAIN, PATH A or PATH B, under an overview strip of the whole chain: click a
tile to go to its page, or its light to turn the effect on or off ([ADR 0024](docs/adr/0024-board-pages-with-an-overview-strip.md)).

- **Split**: **X-OVER** sends the lows (below the Crossover, 50 to 400 Hz, 120 Hz by default) to A and
  the highs to B, so the lows stay clean while effects work on the highs. **BOTH** sends the whole
  bass down each path at half level.
- **Merge**: a Level and a Pan for each path, and **FLIP** inverts path B's phase.

<img src="docs/screenshots/board-pages.png" alt="A split board on its main page: an overview strip of all seven effects on top, with MAIN, PATH A and PATH B tabs under it. The compressor, Split, Merge and delay are on the first row and the graphic EQ on the second, and a cable runs from the Split to the Merge under a PATH A + B label">

<img src="docs/screenshots/board-pages-path-a.png" alt="The same board on its path A page: the overview strip with the amp drive highlighted on path A, and the amp drive drawn full width underneath">

At the minimum size (900 x 600) the pedals on a split page are a little shorter than on a board with no Split, and the compressor's reduction readout is the tightest.

<img src="docs/screenshots/board-pages-minimum-size.png" alt="The split board at 900 by 600 on its main page, with the overview strip and tabs above the pedals">


Split and Merge take slots, so a board with a split has up to five effects. Each effect appears once
on the board, on either path. No latency, and sessions saved before this load as one path.

## Auto gain

**AUTO**, under the Output level, keeps the board as loud as the bass going into it, so switching a drive, the NAM
amp or a fuzz on changes the tone, not the volume ([ADR 0022](docs/adr/0022-auto-gain.md)). It cuts quickly and
boosts slowly (3 dB a second at most), holds while you're not playing, and never boosts a tuner mute or a tail. The
switch shows the gain it's applying; Output still sets the final level.

## Amp and cab

**NAM Amp** plays a Neural Amp Modeler capture (.nam) of a bass amp or preamp, and **Cab IR** plays a speaker
cabinet from an impulse response (.wav) ([ADR 0021](docs/adr/0021-nam-amp-and-cab-ir-pedals.md)). Click **LOAD** to
choose a file, or the arrows to step through the folder.

- **NAM Amp**: Input, Output, **Clean** (dry bass under the capture, like a DI beside the amp), and NORM/RAW to bring
  every capture to the same loudness or play it as captured.
- **Cab IR**: **Mix** (the cabinet against the direct bass, the DI blend that keeps the low end tight), Low cut,
  High cut and Level.

The files are saved with the session. A capture trained at another sample rate than the session's is resampled,
which adds a few samples of latency that the plugin reports to the host; at the capture's own rate there's none.

<img src="docs/screenshots/nam-cab.png" alt="A board with the tuner, compressor, NAM Amp playing a capture called Tube Bass Head, Cab IR showing an 8x10 cabinet's frequency response, and the graphic EQ, chorus and delay">

## Presets

The preset menu in the header saves the whole board: every knob, which effect is in each slot, the order
and the widths ([ADR 0020](docs/adr/0020-user-presets.md)). **Save** asks for a name, **Delete** removes the
selected preset's file, and **Folder** opens the presets folder: `Documents\Hamelatoire\Open Bass Pedalboard\Presets`
on Windows and Linux, `~/Library/Audio/Presets/Hamelatoire/Open Bass Pedalboard/Presets` on macOS. Each preset
is one JSON file, so you can copy them between machines. Input and Output aren't part of a preset, so they stay
where they are when one loads. Loading fades the board, so it doesn't click.

<img src="docs/screenshots/preset-menu.png" alt="The header with the preset menu open: three user presets listed under the name Custom, with Save, Delete and Folder beside it">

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
GitHub release with the plugins zipped per platform, a Windows installer, a macOS package and Linux
packages (.deb, .rpm and Arch)
([ADR 0006](docs/adr/0006-release-label-on-the-pull-request.md),
[ADR 0007](docs/adr/0007-windows-installer-with-inno-setup.md),
[ADR 0009](docs/adr/0009-macos-installer-with-pkgbuild.md),
[ADR 0023](docs/adr/0023-linux-packages.md)).

### Installing on Linux with a package

Each release has a package for each distribution family, from the
[latest release](https://github.com/hamelatoire-plugins/open-bass-pedalboard/releases/latest):

- Debian and Ubuntu: `open-bass-pedalboard-<version>-linux-amd64.deb`, with `sudo apt install ./<file>`
- Fedora: `open-bass-pedalboard-<version>-linux-x86_64.rpm`, with `sudo dnf install ./<file>`
- Arch: `open-bass-pedalboard-<version>-linux-x86_64.pkg.tar.zst`, with `sudo pacman -U ./<file>`

The plugins go to `/usr/lib/vst3/OpenBassPedalboard.vst3` and `/usr/lib/clap/OpenBassPedalboard.clap`, where hosts
look by default. Installing needs root. Remove the plugin with the same package manager:
`sudo apt remove open-bass-pedalboard`, `sudo dnf remove open-bass-pedalboard` or `sudo pacman -R open-bass-pedalboard`.

Without root, copy the bundles into `~/.vst3` and `~/.clap` from the zip instead. Then your host
may list the plugin twice if the package is installed too.

To build the packages yourself, bundle the plugin, then run `./installer/linux/build.sh`. It
builds whichever of `dpkg-deb`, `rpmbuild` and `makepkg` is installed, and writes to
`target/installer/`. Run `makepkg` as a normal user. See
[ADR 0023](docs/adr/0023-linux-packages.md).

## Credits

Neural Amp Modeler and the .nam format are by Steven Atkinson. The network code in `src/nam/`
follows [NeuralAmpModelerCore](https://github.com/sdatkinson/NeuralAmpModelerCore), which is
MIT-licensed:

> Copyright (c) 2023 Steven Atkinson
>
> Permission is hereby granted, free of charge, to any person obtaining a copy of this software
> and associated documentation files (the "Software"), to deal in the Software without
> restriction, including without limitation the rights to use, copy, modify, merge, publish,
> distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the
> Software is furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included in all copies or
> substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING
> BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
> NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
> DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
> OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

Open Bass Pedalboard isn't affiliated with or endorsed by the Neural Amp Modeler project.

## Licence

GPL-3.0-or-later. See [COPYING](COPYING) and [ADR 0002](docs/adr/0002-gpl-licence.md).
