# Open Bass Pedalboard

A bass pedalboard plugin in VST3 and CLAP (and Audio Unit on macOS), written in Rust with
[nice-plug](https://codeberg.org/RustAudio/nice-plug) and egui. A built-in tuner sits first in the
chain. Then seven slots, each holding one of twenty-one bass-voiced effects, or a Split and Merge that
send the chain down two paths and join it again. Every effect keeps the low end solid. Free software
under the GPL-3.0-or-later.

<img src="docs/screenshots/builtin-tuner.png" alt="The board with the tuner in the Input column, a compressor, octaver and amp drive on, an empty slot 4, and chorus, delay and graphic EQ on the second row, with a cable running from the input to the output in signal order">

## The board

The board has seven slots, numbered 1 to 7. A new board starts with compressor, octaver, amp drive,
envelope filter, chorus, delay and graphic EQ ([ADR 0018](docs/adr/0018-seventeen-effects-in-seven-slots.md)).

- **Choose an effect:** click a slot's name to open the effect list. Picking an effect that's already
  on the board swaps the two; picking one that isn't replaces the slot's effect.
- **Reorder:** drag a pedal by its name to another slot ([ADR 0013](docs/adr/0013-reorderable-pedals.md)).
- **Resize:** drag the border between two pedals to make one wider and the other narrower. Double-click
  the border to even them out ([ADR 0014](docs/adr/0014-resizable-pedals.md)).
- **Reset:** the header's RESET puts back the default order and widths. Order and widths are saved with the session.
- **Footswitch:** each pedal has a footswitch and a light. Switching fades over 10 ms, so it doesn't click.
  Pedals start off, and with every pedal off the sound passes through bit for bit unchanged
  ([ADR 0003](docs/adr/0003-a-fixed-chain-of-seven-pedals.md)).
- **Knobs:** drag up or down to turn a knob, hold Shift for fine steps, double-click to reset it.
- **Keyboard:** Tab moves focus across the knobs, sliders and footswitches, which show a ring when focused.
  The arrow keys turn a focused knob or slider a little, Page Up and Page Down turn it further, and Shift
  makes the steps finer. Space or Enter switches a focused footswitch ([ADR 0068](docs/adr/0068-accessibility.md)).
  Screen readers can't read the editor yet.
- **Displays:** each pedal has a screen that shows what it's doing as you play, such as the compressor's
  curve, the octaver's output wave or the delay's echoes.
- **Input and Output:** the Input column holds the tuner and the input level. The Output column holds
  the output level, AUTO and a meter for each side.
- **Window:** drag the corner to resize it. The minimum is 900 x 600.

With a Split, the board shows pages instead. See [Parallel paths](#parallel-paths).

## The effects

Each effect is voiced for bass. The notes below say how it keeps the low end, and link the decision.

### Dynamics

- **Compressor:** Input, Attack, Release, Blend, Output and a ratio of 4:1, 8:1, 12:1 or 20:1. It reads the level
  over 20 ms (RMS), so a held low note doesn't make the gain ripple, and it releases in two stages: a fast 50 ms
  stage for the attack of a note and a slower one at the Release knob, so it recovers quickly from a pluck and
  gently from a long note. Blend mixes the uncompressed bass back in for parallel compression. A ladder of lights
  shows the gain reduction you hear on its curve ([ADR 0011](docs/adr/0011-compressor-with-input-attack-release-and-ratio.md),
  [ADR 0026](docs/adr/0026-compressor-detector-and-release-research.md)).
- **Multiband compressor:** Comp, Balance, Blend and Output. The bass splits at 150 Hz, and the low end and the top each
  have their own detector and gain reduction, so a slap's top click doesn't pump the lows. Comp sets how far over the
  threshold the bass goes, and at 0 the pedal is a bypass. Balance moves the threshold of one band against the other,
  so you choose how hard the top is squashed against the lows. The ratio is fixed at 4:1, and the split is zero latency
  ([ADR 0056](docs/adr/0056-multiband-compressor-for-bass.md)).
- **Noise gate:** Threshold, Release, Range (how far a closed gate drops; all the way is silence), Hold (how long it stays open after a note falls away) and a Hum setting (Off, 50 Hz or 60 Hz) that filters mains hum out of the gate's detector only. Its detector looks back 25 ms and has 6 dB of hysteresis, so it doesn't chatter on a dying note
  ([ADR 0018](docs/adr/0018-seventeen-effects-in-seven-slots.md)).

### Drive

- **Octaver:** Direct, +1 Oct, −1 Oct and −2 Oct. The octaver locks out double crossings, gates the octaves when the note stops and follows the lowest note of a chord
  ([ADR 0012](docs/adr/0012-octaver-with-up-and-two-down.md), [ADR 0030](docs/adr/0030-octaver-tracking-research.md)).
- **Amp drive:** Level, Blend, Presence, Drive and Tight, and a Bass, Mid and Treble tone stack. The BASS switch
  picks 80 or 40 Hz and the MID switch picks 500 Hz or 1 kHz. Tight cuts the lows below 200 Hz going into the
  clipper and puts them back after it, so low notes distort less and stay clear, as on a bass preamp
  ([ADR 0016](docs/adr/0016-amp-drive-with-a-tone-stack.md), [ADR 0035](docs/adr/0035-amp-drive-realism-research.md)).
- **Fuzz:** Fuzz, Tone, Lows, Bias and Level. The Lows control keeps the bass clean under the fuzz. Bias lets the
  fuzz's bias sag as it plays, so the end of a fading note sputters like a transistor fuzz
  ([ADR 0018](docs/adr/0018-seventeen-effects-in-seven-slots.md), [ADR 0036](docs/adr/0036-fuzz-bias-and-cascade-research.md)).
- **Bass overdrive:** Drive, Tone, Lows, Level and a THIN / FULL switch. A stompbox overdrive whose low band never reaches the clipper: a 150 Hz Linkwitz-Riley crossover sends the lows through dry and only the highs are clipped, so a low string keeps its shape under drive. Lows at 0 turns the split off for a plain overdrive. THIN drives the mids harder, as an op-amp's mid hump ([ADR 0072](docs/adr/0072-bass-overdrive-with-dry-lows.md)).
- **Bitcrusher:** Bits, Rate, Lows, Mix, Level and an AA 4TH / AA 8TH anti-alias switch. Bit depth and sample rate, with
  the clean lows kept under the crush so the fundamental stays solid. The split is 4th order, and the 8th-order
  anti-alias cuts the alias harder, off by default ([ADR 0025](docs/adr/0025-bitcrusher-from-open-bitcrusher.md), [ADR 0048](docs/adr/0048-bitcrusher-for-bass.md)).
- **Pitch shifter:** Shift in semitones from −12 to +12, Mix and Level. +12 is an octave up, +7 a fifth and −2 drop
  tuning. It follows the note with a tracker-guided PSOLA, which keeps the timing and the partials of a bass note
  together. It reports a latency of two periods of the lowest note, 40 ms at 25 Hz ([ADR 0057](docs/adr/0057-pitch-shifter-and-harmonizer.md)).
- **DI preamp:** Drive, Blend, Grunt, Mid, Attack, Presence and Level, with a Valve / Tight voicing switch, a 500 / 800 Hz
  Mid switch and a low cut before the clipper (off, 90, 120 or 160 Hz). Valve is an asymmetric clipper with even harmonics;
  Tight is symmetric. The Blend control mixes the clean bass back in, and at full Blend the bass passes untouched
  ([ADR 0055](docs/adr/0055-bass-di-preamp-pedal.md)).

The amp drive and fuzz clippers use anti-aliasing with no added latency
([ADR 0025](docs/adr/0025-analogue-realism-audit.md)).

### Filter and pitch

- **Envelope filter:** Dry, FX, Decay, Q and Sens, opening (UP) or closing (DOWN) with how hard you play. It's a
  band-pass with the bass below 120 Hz blended in clean, so the note keeps its body under the quack. Sens sets
  the range of playing levels the sweep covers, so a normal pluck lands mid-sweep
  ([ADR 0015](docs/adr/0015-envelope-filter-with-dry-fx-and-decay.md), [ADR 0031](docs/adr/0031-envelope-filter-research-classic-bass-character.md)).
- **Synth:** Dry, Synth, Sens and Ctrl. It follows the note's pitch and plays one of eleven voices, from Saw
  and Square to Wobble, Glide and Ghost. Its filter opens with how hard you play. Its pitch tracker checks
  itself, so a weak low fundamental doesn't make it jump an octave up
  ([ADR 0018](docs/adr/0018-seventeen-effects-in-seven-slots.md), [ADR 0034](docs/adr/0034-bass-synth-tracking-and-sound.md)).
- **Wah:** Position, Q, Q Follow, Lows and Mix, with a Bass or Guitar range. Bass sweeps 180 Hz to 1.6 kHz and
  guitar 350 Hz to 2.2 kHz. Lows keeps the low E under the wah, and Q Follow thins the peak as the pedal goes toe
  down, as an inductor wah does. Position can be automated ([ADR 0018](docs/adr/0018-seventeen-effects-in-seven-slots.md), [ADR 0037](docs/adr/0037-wah-inductor-model-and-bass-range.md)).
- **Freeze:** Level, Dry, Swell and Octave. It finds the note you just played and loops a whole number of its
  cycles, about a quarter-second, so even a low B holds steady with no ripple or click, swelling in over Swell.
  Octave adds the same loop an octave down or up (the UP/DOWN switch)
  ([ADR 0018](docs/adr/0018-seventeen-effects-in-seven-slots.md), [ADR 0045](docs/adr/0045-freeze-period-locked-loop-and-octave.md)).

### Modulation

- **Chorus:** E.Level, Low Filter, Rate and Depth. Low Filter sets how much low end goes into the chorus, with a
  steep 4th-order cut, so the bass stays tight. The chorus runs through a bucket-brigade delay, like an analogue
  chorus, centred at 12 ms on the left and 16 ms on the right ([ADR 0017](docs/adr/0017-chorus-low-filter.md), [ADR 0041](docs/adr/0041-bass-chorus-bucket-brigade-and-low-end.md),
  [ADR 0025](docs/adr/0025-analogue-realism-audit.md)).
- **Phaser:** Rate, Depth, Res and Mix, through four mild JFET stages, like an analogue phaser. Everything under
  120 Hz passes untouched ([ADR 0018](docs/adr/0018-seventeen-effects-in-seven-slots.md), [ADR 0033](docs/adr/0033-analogue-phaser-character-for-bass.md)).
- **Flanger:** Rate, Depth, Regen and Mix. The flanged copy is high-passed at 150 Hz, so the lows stay out of it,
  and its feedback is filtered and softly saturated, as in an analogue flanger. Three switches: LIN/LOG for the
  sweep, THRU 0 for through-zero flanging and REGEN +/- for inverted feedback
  ([ADR 0018](docs/adr/0018-seventeen-effects-in-seven-slots.md), [ADR 0038](docs/adr/0038-flanger-analogue-character.md)).
- **Tremolo:** Rate (0.25 to 16 Hz), Depth, a Sine, Square or Optical shape, and Lows: Steady (the default) keeps the
  bass below 250 Hz steady while the top pulses, Pulse pulses the whole bass, and Opposite pulses the lows against
  the highs, like a harmonic tremolo. Stereo pans the pulse left and right, and Sync follows the host's tempo, from
  a whole note to a sixteenth ([ADR 0018](docs/adr/0018-seventeen-effects-in-seven-slots.md), [ADR 0044](docs/adr/0044-tremolo-optical-split-and-sync-for-bass.md)).

### Time

- **Delay:** Time (up to 2 s), Repeats, Mix and a Low Cut in the loop, 40 Hz by default, so the repeats don't mud the bass. Each repeat is darker, and the tape wow, flutter and saturation round off the echoes ([ADR 0025](docs/adr/0025-analogue-realism-audit.md)). Its second knob row (click the echoes) has Wobble, a slow Modulation and Duck, and the footer has a BBD mode, Duck and Sync to the host's tempo in note lengths up to a half note ([ADR 0042](docs/adr/0042-delay-realism-for-bass.md)). Trails, on that second row, lets the repeats ring out for up to six seconds after the footswitch goes off, instead of stopping ([ADR 0062](docs/adr/0062-spillover-trails.md)).
- **Reverb:** Decay (0.5 to 8 s), Tone, Low Cut, Mix and Duck, on a dense eight-line network. The Low Cut on its input,
  about 190 Hz by default, keeps the reverb from muddying the bass, and Duck dips the reverb while you play
  ([ADR 0018](docs/adr/0018-seventeen-effects-in-seven-slots.md), [ADR 0032](docs/adr/0032-a-denser-reverb-for-bass.md)). Its tail rings out after the footswitch goes off, as the delay's does, for up to six seconds ([ADR 0062](docs/adr/0062-spillover-trails.md)); a host parameter for now.

### Utility

- **Graphic EQ:** seven bands at 40, 100, 250, 630 Hz, 1.6k, 4k and 10 kHz, each ±15 dB, and a Level slider.
  The bands are pre-warped so each slider reads its own level, and the summed response is drawn behind the sliders ([ADR 0010](docs/adr/0010-seven-band-graphic-eq.md), [ADR 0043](docs/adr/0043-graphic-eq-bass-research.md)).

### Amp and cab

- **NAM Amp** plays a Neural Amp Modeler capture (.nam) of a bass amp or preamp. Input, Output and **XOVER**
  (the bass below it skips the capture, like a DI beside the amp; ADR 0047). NORM brings every capture to the same loudness;
  RAW plays it as captured ([ADR 0021](docs/adr/0021-nam-amp-and-cab-ir-pedals.md)).
- **Cab IR** plays a bass cabinet. With no file loaded it plays the built-in cabinet: choose 8x10, 4x10, 1x15 or
  2x12, ported or sealed, and a mic on- or off-axis, near or far, with the selectors under the pedal. The default
  is a ported 4x10 with the mic on-axis and near ([ADR 0040](docs/adr/0040-built-in-bass-cabinet-simulator.md)). Load
  an impulse response (.wav) to play your own cabinet instead. Mix blends the cabinet with the direct bass, and
  Low Cut, High Cut and Level shape it ([ADR 0021](docs/adr/0021-nam-amp-and-cab-ir-pedals.md)).

Click **LOAD** to choose a file, or the arrows to step through the folder. Files are saved with the session.

<img src="docs/screenshots/nam-cab.png" alt="A board with the tuner, compressor, NAM Amp playing a capture called Tube Bass Head, Cab IR showing an 8x10 cabinet's frequency response, and the graphic EQ, chorus and delay">

### Tuner

The tuner isn't a slot effect. It's built into the Input column and always hears the bass first, before any
pedal ([ADR 0026](docs/adr/0026-the-tuner-is-built-in-first.md)). It shows the note, octave and a needle from −50
to +50 cents, and reads down to 25 Hz, below a five-string's low B. After the note has held for 0.4 s, a number
to 0.1 cent sits in the corner. It reads a stiff string true, not sharp ([ADR 0049](docs/adr/0049-tuner-stiffness-and-tracking.md)).
The number and the needle are green within ±0.5 cent, amber within 5 and red beyond. The A4 reference is 440 Hz
by default and sets from 430 to 450 Hz under MUTE. TUNE turns it on. MUTE silences the board
while you tune, so delay and reverb tails still ring out. THRU lets the bass through.

A board saved with the old Tuner pedal in a slot loads with that slot empty.

## Parallel paths

A **Split** pedal sends the bass down two paths, A and B. A **Merge** pedal joins them again
([ADR 0019](docs/adr/0019-parallel-signal-paths-with-a-splitter-pedal.md)). Effects between the two are on
path A or B. The **A/B** switch on each one moves it to the other path.

- **Split:** **X-OVER** sends the lows (below the crossover, 50 to 400 Hz, 120 Hz by default) to path A and
  the highs to path B, so the lows stay clean while effects work on the highs. **BOTH** sends the whole bass
  down each path at half level.
- **Merge:** Level and Pan for each path, and a **NORM/FLIP** switch that inverts path B's phase. With the Split on X-OVER,
  FLIP cuts a deep notch at the crossover, since the two bands then cancel there ([ADR 0046](docs/adr/0046-split-and-merge-crossover-and-phase-for-bass.md)).

With a Split, the board shows one page at a time: MAIN, PATH A or PATH B. An overview strip of the whole chain
sits on top. Click a tile to go to its page, or its light to turn that effect on or off
([ADR 0024](docs/adr/0024-board-pages-with-an-overview-strip.md)).

<img src="docs/screenshots/board-pages.png" alt="A split board on its main page: an overview strip of the effects on top, with MAIN, PATH A and PATH B tabs under it. The compressor, Split, Merge and delay are on the first row and the graphic EQ on the second, and a cable runs from the Split to the Merge under a PATH A + B label">

<img src="docs/screenshots/board-pages-path-a.png" alt="The same board on its path A page: the overview strip with the amp drive highlighted on path A, and the amp drive drawn full width underneath">

A split board holds up to five effects, since Split and Merge take two slots. Each effect appears once on the
board, on either path. Sessions saved before paths existed load as one path.

## Presets

The preset menu in the header saves the whole board: every knob, the effect in each slot, the order and the
widths ([ADR 0020](docs/adr/0020-user-presets.md)). **Save** asks for a name. **Delete** removes the selected
preset's file. **Folder** opens the presets folder:

- Windows and Linux: `Documents\Hamelatoire\Open Bass Pedalboard\Presets`
- macOS: `~/Library/Audio/Presets/Hamelatoire/Open Bass Pedalboard/Presets`

Each preset is one JSON file, so you can copy them between machines. Input, Output, auto gain and the tuner's
switch and mute aren't part of a preset, so they stay where they are when one loads. Loading fades the board,
so it doesn't click.

The menu starts with **FACTORY** presets, built into the plugin on the v0.6 sounds: Tape Dub, Heavy Dub, Slap
Clean, Funk Wah, Pick Rock, Pick Fuzz, Tight Metal, Sub Synth, Squelch Synth, Freeze Pad, Ambient Wash, Jazz Clean
and Practice Drive ([ADR 0063](docs/adr/0063-factory-presets-on-the-v0-6-0-sounds.md)). They can't be deleted,
and saving one's settings asks for a new name. Under **USER** are your own presets.

<img src="docs/screenshots/preset-menu.png" alt="The header with the preset menu open, listing the presets Dub, Slap and Synth bass, with Save, Delete and Folder beside it">

## Scenes and A/B

The scene bar under the header holds eight **scenes**: switch a verse, chorus or solo in one press
([ADR 0061](docs/adr/0061-scenes-and-snapshots.md)). Each scene holds which effects are on and the order of the
board; it's saved with the session. Click a number to recall it, select a number and press **Save** to store the
board in it. A dot marks a scene the board has changed since. Knob values aren't in a scene yet, so a scene
changes footswitches and order, not knob settings. The scene number is automatable, though it recalls only while
the window is open.

**A** and **B** compare two states of the board ([ADR 0066](docs/adr/0066-ab-comparison-of-two-board-states.md)).
Switching stores the board you leave and recalls the other, and the output is trimmed so the new state comes out at
the level you were hearing. **Copy to** puts the board into the other state. The two states are kept while the
plugin is open, not saved with the session, and they hold footswitches and order, not knob settings.
## MIDI and expression

The plugin now listens to MIDI control changes and program change ([ADR 0059](docs/adr/0059-midi-control.md)).
Open the **MIDI** window from the header:

- **Footswitch CCs:** Learn a CC for any pedal's footswitch. Each rising edge of the CC (a value of 64 or
  more) toggles the pedal. A target has one CC, so learning it again moves it.
- **Program change:** program N loads the Nth user preset in the preset menu (1 is the first). This needs
  the editor open, since the preset is loaded there.
- **Expression pedal** ([ADR 0060](docs/adr/0060-expression-pedal-mapping.md)): pick a target (wah position,
  synth blend, octaver sub, reverb mix or delay feedback), then set the heel, toe, curve and invert. The
  source is the host's Expression parameter, or a CC you learn to it. Prefer a 14-bit controller: a 7-bit CC
  steps the wah sweep by about 30 cents, which can be heard on a slow sweep.

The mapping is saved with the session, under `midi-map`. The plugin reads MIDI in VST3, CLAP and the
standalone (`--midi-input <device>`, with an empty name listing the devices). In VST3 each CC appears as a
host parameter, so the host's own list grows.

## Auto gain

**AUTO**, under the Output level, keeps the board as loud as the bass going into it, so switching a drive, the NAM
amp or a fuzz on changes the tone, not the volume ([ADR 0022](docs/adr/0022-auto-gain.md)). It cuts quickly and
boosts more slowly (6 dB a second at most), so it catches up within a few seconds when a pedal goes off
([ADR 0050](docs/adr/0050-auto-gain-measure-and-speed-for-bass.md)). It holds while you're not playing, and it never boosts a tuner mute or a
tail. The switch shows the gain it's applying. Output still sets the final level.

<img src="docs/screenshots/auto-gain.png" alt="The board with the AUTO switch under the Output level lit green and showing -7.8 dB, the gain it's applying">

## Input level and listening tools

The board's nominal level is a bass DI that peaks near **−12 dBFS**. Each pedal keeps its own level response, so a
drive or a fuzz is louder or quieter with its input, as it is on a real pedal ([ADR 0052](docs/adr/0052-gain-staging-across-the-board.md)).

Four switches under the Output level are off by default, and each is a bit-exact bypass when off
([ADR 0064](docs/adr/0064-low-end-tools.md), [ADR 0065](docs/adr/0065-headphone-and-room-voicing-for-practice.md)):

- **RUMBLE:** a 20 Hz high-pass that takes out sub-bass rumble and leaves the low E and B alone.
- **MONO LOW:** sums the low end below 120 Hz of both channels. Out-of-phase stereo basses cancel when summed.
- **SMALL SPK:** adds harmonics that follow the note, so a bass reads on a phone or laptop speaker.
- **PHONES:** headphone crossfeed, with the mono bass level kept.

These are not presets' business: presets leave them out, like Input and Output.

## Latency

Only two pedals add latency. The NAM Amp adds a few samples when its capture was trained at a different sample rate
from the session's, and none at the capture's own rate ([ADR 0021](docs/adr/0021-nam-amp-and-cab-ir-pedals.md)). The
Pitch shifter adds two periods of the lowest note, 40 ms at 25 Hz, whenever it's on the board, even switched off,
so the latency never jumps when you stamp on it ([ADR 0057](docs/adr/0057-pitch-shifter-and-harmonizer.md),
[ADR 0078](docs/adr/0078-hold-the-latency-until-nice-plug-reports-it-in-activate.md)). Take it off the board to get it back. The plugin reports the total to the host. On a split
board, the other path is delayed to match.

## Updates and privacy

The plugin makes **no network request** unless you turn on **Check for updates** in the header's **Updates** menu.
It's off by default. When it's on, the plugin asks GitHub for the latest release at most once a day, with a
five-second timeout, in the background, so it never slows the audio or the window. The request sends your IP address
(which GitHub sees, as with any download) and the plugin's version in its User-Agent. Nothing else: no identifiers,
no DAW or OS details, no telemetry. The project receives nothing. If a newer release is out, the menu shows it and
links to the release page. The plugin never downloads or installs anything. Skip this version or Dismiss hides the
notice. The only thing it stores is `update.json` in your per-user data folder, with the setting, the last check
time and the version you skipped ([ADR 0051](docs/adr/0051-update-notice-for-new-versions.md)).

## Installing

Each [release](https://github.com/hamelatoire-plugins/open-bass-pedalboard/releases/latest) has these files.

### Windows

- `open-bass-pedalboard-<version>-windows-setup.exe`: the installer. Choose the VST3 and CLAP plugins. They go to
  `Common Files\VST3` and `Common Files\CLAP` ([ADR 0007](docs/adr/0007-windows-installer-with-inno-setup.md)).
- `open-bass-pedalboard-plugins-windows.zip`: the bundles, to copy by hand.

### macOS

- `open-bass-pedalboard-<version>-macos.pkg`: the installer, universal (Apple Silicon and Intel). Choose Customize
  to pick the formats. They go to `/Library/Audio/Plug-Ins` ([ADR 0009](docs/adr/0009-macos-installer-with-pkgbuild.md)).
- `open-bass-pedalboard-plugins-macos-universal.zip`: the bundles, to copy to `~/Library/Audio/Plug-Ins/VST3`,
  `~/Library/Audio/Plug-Ins/CLAP` and `~/Library/Audio/Plug-Ins/Components`.

The builds aren't signed, so macOS blocks them at first. Clear the quarantine flag on each bundle with
`xattr -dr com.apple.quarantine <bundle>`.

The Audio Unit is the CLAP wrapped with [clap-wrapper](https://github.com/free-audio/clap-wrapper), for
Logic, GarageBand and other hosts that only load Audio Units ([ADR 0008](docs/adr/0008-audio-unit-through-clap-wrapper.md)).
`OpenBassPedalboard AUv3.app` carries the same plugin as an AUv3 extension, for macOS 12 and later. The installer's
Audio Unit v3 choice puts it in `/Applications` (or copy it there): open it once so macOS registers the extension
([ADR 0073](docs/adr/0073-auv3-through-clap-wrapper.md)). The AUv3 runs in a sandbox, so it can't reopen a NAM capture
or IR a session saved after a restart: load the file again from the pedal. Its user presets are kept apart from the
other formats'.

### Linux

Packages install system-wide to `/usr/lib/vst3` and `/usr/lib/clap`, where hosts look by default. Installing needs root
([ADR 0023](docs/adr/0023-linux-packages.md)).

- Debian and Ubuntu: `open-bass-pedalboard-<version>-linux-amd64.deb`, with `sudo apt install ./<file>`
- Fedora: `open-bass-pedalboard-<version>-linux-x86_64.rpm`, with `sudo dnf install ./<file>`
- Arch: `open-bass-pedalboard-<version>-linux-x86_64.pkg.tar.zst`, with `sudo pacman -U ./<file>`

Remove a package with `sudo apt remove open-bass-pedalboard`, `sudo dnf remove open-bass-pedalboard` or
`sudo pacman -R open-bass-pedalboard`.

Without root, unzip `open-bass-pedalboard-plugins-linux.zip` into `~/.vst3` and `~/.clap` instead. If the
package is installed too, your host may list the plugin twice.

## Building

Bundle the plugin:

```sh
cargo xtask bundle bass-pedalboard --release
```

This writes `target/bundled/OpenBassPedalboard.vst3` and `OpenBassPedalboard.clap`. On Windows, copy them to
`C:\Program Files\Common Files\VST3` and `C:\Program Files\Common Files\CLAP`, or use the installer.

On macOS, `cargo xtask bundle-universal bass-pedalboard --release` builds the universal bundles. Run
`./au/build.sh` after it to make the Audio Unit `OpenBassPedalboard.component`, and `./au/build-auv3.sh` (needs
Xcode) to make the AUv3 host app `OpenBassPedalboard AUv3.app`.

To build the Linux packages, bundle the plugin, then run `./installer/linux/build.sh`. It builds whichever of
`dpkg-deb`, `rpmbuild` and `makepkg` is installed, and writes to `target/installer/`. Run `makepkg` as a normal user.

To run the standalone app:

```sh
cargo run --release --bin bass-pedalboard-standalone -- --input-device ""
```

Tests: `cargo test --lib`. They cover the processing, not how it sounds. Check the editor in a host or the
standalone, and listen to a change to a pedal on a real bass.

Every push to `main` and every pull request is built for Windows, Linux and macOS by
`.github/workflows/build.yml`. The bundles are attached to each run as artifacts.

## Releases

A merged pull request with a `release:patch`, `release:minor` or `release:major` label publishes a GitHub release
with the plugins zipped per platform, the Windows installer, the macOS package and the Linux packages
([ADR 0006](docs/adr/0006-release-label-on-the-pull-request.md)).

## Decisions

The reasons behind the design are in [docs/adr](docs/adr). Each section above links the decision that made it.

## Credits

Neural Amp Modeler and the .nam format are by Steven Atkinson. The network code in `src/nam/` follows
[NeuralAmpModelerCore](https://github.com/sdatkinson/NeuralAmpModelerCore), which is MIT-licensed:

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

Some code is copied from sibling Hamelatoire plugins: the tuner's pitch detection from Open Guitar Tuner, the
bitcrusher from Open Bitcrusher, the NAM engine and loader from Open NAM Player, and the user presets from Open Lo-fi.
See [ADR 0025](docs/adr/0025-bitcrusher-from-open-bitcrusher.md) and [ADR 0021](docs/adr/0021-nam-amp-and-cab-ir-pedals.md).

Open Bass Pedalboard isn't affiliated with or endorsed by the Neural Amp Modeler project.

## Licence

GPL-3.0-or-later. See [COPYING](COPYING) and [ADR 0002](docs/adr/0002-gpl-licence.md).
