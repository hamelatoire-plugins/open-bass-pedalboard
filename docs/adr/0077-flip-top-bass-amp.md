---
status: proposed
---

# A flip-top style all-tube bass amp: research and plan

Research and a plan, with test-only prototype measurements in `src/fliptop_research.rs` (a `#[cfg(test)]` module). Nothing in the plugin changes. The reference the owner asked about is the 1960s flip-top bass combo (the Ampeg B-15 family). It is named here only as that reference; no product name, branding or trade dress goes into code or UI.

The board already has an amp-style drive with a tone stack (ADR 0016, tightened by ADR 0035, SansAmp-style voicing), a DI preamp in a Darkglass-style voicing (ADR 0055), a NAM amp (ADR 0021, 0047) and a built-in cabinet with a 1x15 sealed option (ADR 0040). The owner wants a classic all-tube bass sound: Motown and studio bass, with a round, compressed breakup when pushed.

## What the reference sound is (generic)

- A small all-tube bass amp: a preamp tube stage, a tone stack, a power stage and an output transformer, all in valves and iron.
- Simple controls: Volume, Bass and Treble, on two channels (a clean and a driven channel) in the reference design. The board can model one channel with a Drive control standing in for the second.
- A warm, round breakup when pushed. The power stage's supply sags under load, so a loud note compresses and softens rather than clipping hard. The output transformer limits the top and bottom.
- A sealed 1x15 cabinet, mic'd and often recorded DI as well: the DI keeps the fundamental and attack, the cabinet adds the colour.

## The three options

1. **A new amp pedal**: preamp tube stage, sag power stage, output transformer, tone stack, with its own built-in sealed 1x15 voicing.
2. **A new voicing of the existing amp drive** (ADR 0016, 0035): a selectable voicing of the SansAmp-style drive.
3. **A new cabinet type in the Cab IR pedal** (ADR 0040, `src/cabinet.rs`) plus an amp pedal.

### Comparison

| | 1. New amp pedal | 2. New voicing of amp drive | 3. New cabinet type + amp pedal |
|---|---|---|---|
| Sound | Own preamp, sag and transformer: the reference's compression and low end | Still a biased `tanh` with a 6 kHz low-pass and blend: no sag, no transformer | Cabinet is new, amp still needs the pedal from option 1 |
| Saved ids | One new pedal number (27) and new parameter ids; nothing renumbered | Adds a voicing parameter to an existing pedal: old sessions default to the current voicing | New cab type ids on top of ADR 0040's; plus the amp pedal's ids |
| CPU | Small: one stage, one envelope, two transformer biquads | Lowest: no new stage | Cab cost is already paid for 1x15 (`cabinet.rs`) |
| Risk | Another pedal in the picker (the picker grows to 27) | Changing the drive's voicing risks the SansAmp sound the owner already has | More code paths for a cabinet that already exists |
| Fit with existing work | Clean: a new pedal is how the board grows (ADR 0013, 0055) | Mixes two references in one pedal | ADR 0040 already has a 1x15 sealed voicing: the cabinet half of option 3 is largely there |

**Recommendation: option 1, without its own cabinet.** The reference sound is mostly the preamp, sag and transformer, which the board lacks anywhere. The cabinet part of option 3 is already built: ADR 0040 has `cab_type` 1x15 with `cab_enclosure` sealed, so a new cabinet type would duplicate it. The amp pedal's default preset should pair with the Cab IR pedal set to 1x15, sealed, on-axis near. Option 2 is rejected because it would change the sound of an existing pedal the owner already relies on. This is a recommendation; the owner should confirm the pairing choice.

## Proposed pedal (if option 1 is accepted)

- **Position.** `Pedal` number 27, in the "AMP AND CAB" category of the effect picker, at the end of the numbers (ADR 0013). Number 26 is taken by a parallel plan for a sweepable-mid preamp (ADR 0076) and is not used here.
- **Controls.** Volume (output level), Drive (preamp gain, 0 to 36 dB), Bass (shelf at 100 Hz, ±12 dB), Treble (shelf at 3 kHz, ±12 dB), Sag (0 to 1, how much the rail drops under load). Footswitch as every pedal.
- **Defaults.** Volume 0.7, Drive 0.3, Bass 0, Treble 0, Sag 0.5. Sag 0.5 is a guess for a default; the prototype's sag 0 and sag 1 bracket it.
- **Voicing and DSP (what the prototype builds).**
  - Coupling high-pass at 25 Hz (the preamp's input), so the low strings reach the tube stage.
  - Preamp tube stage: `tanh(g x + bias) - tanh(bias)`, with a small bias (0.12) for even harmonics, g from Drive up to 36 dB.
  - Tone stack after the preamp: a bass shelf at 100 Hz and a treble shelf at 3 kHz. A real passive stack sits after the tube; the shelves here are a simplification, and the prototype places them before the power stage so a boosted bass hits the sag harder.
  - Power stage with sag: an envelope of the stage's swing (10 ms attack, 150 ms release) shrinks the headroom by up to half, then `headroom * tanh(x / headroom)`. Causal, no look-ahead.
  - Output transformer: a 35 Hz second-order high-pass and a 7 kHz second-order low-pass.
- **Zero latency.** Every stage is causal. The first output sample is non-zero for an impulse at sample 0 (`zero_latency_first_sample_is_the_response`), so `Board::latency` stays zero for this pedal.
- **Real-time safe.** Biquads and one envelope float, no allocation in `process`. Coefficients are set off the audio thread like the other pedals.
- **Bit-exact bypass.** Off, the pedal is the existing bypass (ADR 0003).
- **Editor layout.** A stompbox with four knobs (Volume, Drive, Bass, Treble) and a Sag knob, a footswitch, and a small response display: the tone stack's shelf curves drawn with `Coeffs::magnitude_db`, as the amp drive does. Check at 900 x 600 (AGENTS.md).

## Measurements (prototype, test-only)

Run with `cargo test --lib fliptop_research -- --include-ignored --nocapture`. Mono, 48 kHz, 0.5 s warm-up, 2 s window, exact DFT bins (whole-Hz frequencies). Levels are not matched: gain is the absolute output re the input, so compare shapes.

**Harmonics, input -20 dBFS, sag 0.** H2 to H5 are dB re the fundamental.

| note | drive | gain dB | H2 | H3 | H4 | H5 |
|---|---|---|---|---|---|---|
| E1 41.0 Hz | 0.3 | 4.7 | -33.5 | -34.1 | -61.1 | -67.6 |
| E1 41.0 Hz | 0.6 | 12.4 | -29.8 | -16.6 | -39.3 | -31.9 |
| E1 41.0 Hz | 0.9 | 14.6 | -37.2 | -9.0 | -38.6 | -15.6 |
| B1 62.5 Hz | 0.3 | 6.6 | -34.5 | -34.7 | -61.4 | -67.3 |
| B1 62.5 Hz | 0.6 | 14.1 | -31.3 | -17.4 | -40.3 | -32.3 |
| B1 62.5 Hz | 0.9 | 16.0 | -39.0 | -10.3 | -40.3 | -16.7 |

At drive 0.9 with sag 1 (E1): gain 10.7 dB, H2 -58.6, H3 -8.3, H4 -84.4, H5 -13.8. The bias keeps the even harmonics low (H2 near -30 to -40 dB), so the character is odd-order: a round third-harmonic breakup. The prototype is not a measurement of any real valve, so the even/odd balance is a design choice, not a match to the reference.

**Compression when pushed, 110 Hz, drive 0.5.** Slope is output dB rise per input dB rise between -30 and -6 dBFS (1.0 is linear):

| sag | output rise for 24 dB in | slope dB/dB |
|---|---|---|
| 0.0 | 11.9 | 0.50 |
| 0.5 | 10.6 | 0.44 |
| 1.0 | 8.1 | 0.34 |

Sag compresses the pushed tone: the slope drops from 0.50 to 0.34. The test `sag_makes_a_pushed_tone_compress` asserts the direction only. Even with sag 0 the power stage's own tanh compresses, so the total is more than the sag alone.

**Low-end response, small signal (-40 dBFS), drive 0.3, sag 0, re 1 kHz.**

| note | response |
|---|---|
| E1 41.0 Hz | -2.42 dB |
| B1 62.5 Hz | -0.52 dB |
| 100 Hz | -0.08 dB |
| 250 Hz | -0.00 dB |

The E1 loss of 2.4 dB is mostly the transformer's 35 Hz high-pass (about -1.9 dB at 41 Hz) plus the 25 Hz coupling high-pass. That is more than a bass player wants on a low E. **Design point to fix before building:** lower the transformer corner (for example to 25 Hz, which would cost roughly 0.6 dB at 41 Hz by the same formula, not yet measured) or keep it as a deliberate low-end character. The owner should decide; this is the one place the prototype disagrees with the board's rule that bass keeps its low end (AGENTS.md).

**Tone stack curves (shelves only, dB).**

| | 40 | 62 | 100 | 200 | 500 | 1k | 2k | 3k | 5k | 8k |
|---|---|---|---|---|---|---|---|---|---|---|
| bass +12 | 11.6 | 10.1 | 6.0 | 0.9 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 |
| bass -12 | -11.6 | -10.1 | -6.0 | -0.9 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 |
| treble +12 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.2 | 2.3 | 6.0 | 10.5 | 11.8 |
| treble -12 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | -0.2 | -2.3 | -6.0 | -10.5 | -11.8 |

The bass shelf reaches its full boost at 40 Hz and is flat above 500 Hz; the treble shelf is flat below 1 kHz. Both are the design curves, not measured against a reference.

**Latency.** Zero (see above). **CPU.** Not measured in this session; a few biquads and one float per sample, expected to be tiny.

**Sound.** Not listened to on a real bass. The owner should A/B against the reference before the pedal is built.

## Open decisions

1. Option 1 without its own cabinet, paired with ADR 0040's 1x15 sealed (recommended), or option 1 with a built-in sealed 1x15 of its own.
2. Transformer low corner: 35 Hz as prototyped (E1 -2.4 dB) or lower (25 Hz suggested).
3. Two channels: model one channel with Drive (as prototyped) or build a second channel's Volume, Bass and Treble.
4. Default Sag: 0.5 is a guess.

## Next steps (if accepted)

- Decide the open items above.
- Build `Pedal` 27 in `src/chain.rs` (picker "AMP AND CAB"), `Settings`, `BassPedalboardParams`, the editor, and `param_defaults_match_the_engine_defaults`, following AGENTS.md.
- Keep the prototype's checks as the pedal's tests: zero latency, sag compression, tone-stack curves, low-end response, bit-exact bypass.
- Listen on a real bass against the reference before merging.
