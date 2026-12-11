---
status: proposed
---

# A tone preamp with a sweepable mid, a drive-linked low cut and a clean-to-warm clipper

Research and a test-only prototype. Nothing in the plugin changes: no parameter, no `Pedal` number, no sound. The prototype is in `src/tone_preamp_research.rs`, registered under `#[cfg(test)]` in `src/lib.rs` above its `mod` line. Run it with `cargo test --lib tone_preamp_research -- --nocapture --test-threads=1` for the tables below.

The user asked for a bass preamp in the style of the Aguilar Tone Hammer, a preamp/DI reference that is named here only as that reference. The description is generic: it covers the behaviour the user asked about (gain and drive, a three-band EQ with a sweepable mid, low end cleaned up as gain rises, a clean-to-warm overdrive, and a DI role). Nothing here copies a product's circuit, name or branding.

## The reference behaviour, in general terms

- **Gain and Drive:** one control sets how hard the clipper is pushed, and the clipper's character changes with it, not just its level.
- **Three-band EQ with a sweepable mid:** bass and treble as shelves, and a mid peak whose frequency and level are both knobs. A sweep lets a player place the mid where a bass cuts through a band.
- **Adaptive gain shaping:** as gain rises, the low end is cleaned up before the clipper, so a low note doesn't smear into distortion.
- **Clean-to-warm:** at low drive the stage is close to clean; at higher drive it adds even harmonics, which read as warm.
- **DI role:** the untouched input can be blended back in, so the bass is also recorded as played.

## What the board already has

- **Amp drive (ADR 0016, ADR 0035):** a symmetric clipper (`DRIVE_BIAS` 0.15, so weak even harmonics), a Tight low shelf before the clipper, a Bass shelf with an 80/40 Hz switch, a Mid peak with a 500/1 kHz switch, a Treble shelf and a Blend. Its mid is a switch, not a sweep, and its bias is fixed.
- **DI preamp (ADR 0055, Pedal 22):** a Valve/Tight switch (bias 0.3 or 0), a low cut with a fixed choice of 90, 120 or 160 Hz, Grunt, a Mid with a 500/800 Hz switch, an Attack band at 1.8 kHz, Presence, and a Blend. Its voicing is a switch, not a continuous change with drive.
- **Bass overdrive (ADR 0072, Pedal 25):** a 150 Hz Linkwitz-Riley crossover that keeps the low band dry and clips only the highs, with a Lows control and a Thin/Full voice. It is the board's answer to the low end at high gain, and it does this without a low cut.

## What this would add

Measured below, the prototype's three distinct things are:

1. **A continuous mid sweep** (frequency and level). None of the three has one: the amp drive and the DI each offer a two-position switch.
2. **Drive-linked voicing.** The clipper's bias and the low cut both move with Drive, so one knob goes from clean to warm and from a looser to a tighter low end. The DI does this with a switch, and the amp drive's bias is fixed.
3. **A DI role with the same knob set.** This is already the DI preamp's Blend, so it adds nothing new.

Item 3 is covered already. Items 1 and 2 are the real additions, and item 2's low-end claim did not hold up in measurement (below).

## Proposed controls and voicing

- **Drive** (0 to 1): the gain into the clipper, `drive_gain` (60^drive), as the amp drive and the DI.
- **Bias** (not a knob): `0.05 + 0.3 × Drive`, so the clipper is nearly symmetric at low drive and gains even harmonics as it rises.
- **Low cut** (adaptive): a 2nd-order high-pass before the clipper, its corner 30 Hz at Drive 0 rising to 90 Hz at Drive 1. An "Adaptive" switch turns it off to a fixed 30 Hz.
- **Bass** (±12 dB): a 100 Hz low shelf after the clipper.
- **Mid** (±12 dB) and **Mid frequency** (250 Hz to 1.5 kHz, logarithmic): a peak at Q 1.0. This is the sweep.
- **Treble** (±12 dB): a 3 kHz high shelf.
- **Blend** (0 to 1): mixes the untouched input back in. At 1 the output is the input, bit for bit (tested).
- **Level**: the output level, 0.7 at unity as the amp drive's.

Every band is a biquad from `Coeffs` in `dsp.rs`, as the other pedals'. The clipper is a biased `tanh` with first-order antiderivative anti-aliasing (ADR 0025, `Adaa` in `analogue.rs`), so there is no oversampling and no latency. No allocation in `process`.

## Measurements

Mono, 48 kHz, a 0.5 s settle then a 2 s Hann-windowed analysis. Every frequency used is a multiple of 0.5 Hz, so each is an exact DFT bin. Levels are not matched across rows: the fundamental gains are absolute (the 0.7 output level applies), so compare shapes within a table.

**Harmonics of E1 at 41.0 Hz, input 0.15, flat EQ, Blend 0 (dB re the fundamental):**

| drive | H2 | H3 | H4 | H5 |
|---|---|---|---|---|
| 0.2 | -37.8 | -47.0 | -78.9 | -92.8 |
| 0.5 | -26.9 | -35.1 | -55.6 | -69.5 |
| 0.8 | -19.6 | -24.0 | -36.4 | -47.4 |

Reading: the even harmonic rises from -38 to -20 dB across the drive range, so the bias does what the clean-to-warm description asks. The odd harmonics rise too, so this is not a pure even-harmonic colour; at drive 0.8 the odd ones are not much lower than the even. A clean-to-warm voicing that keeps H3 well below H2 needs a bias above 0.3; the 0.35 top of this prototype does not reach it.

**Low-end retention: fundamental gain re input 0.1, flat EQ (dB), adaptive low cut off and on.**

| note | adaptive | drive 0.0 | drive 0.5 | drive 1.0 |
|---|---|---|---|---|
| E1 41 Hz | off | -4.5 | 12.2 | 18.6 |
| E1 41 Hz | on | -4.5 | 6.4 | 15.4 |
| B1 61.5 Hz | off | -3.4 | 13.1 | 18.8 |
| B1 61.5 Hz | on | -3.4 | 10.9 | 18.2 |

Reading: **the adaptive low cut does not clean up the low end in any useful way.** It takes 3.2 dB off E1 and 0.6 dB off B1 at full drive, and the fundamental still rises 19 dB from drive 0 to drive 1, because the clipper's gain (60×) is on the low notes. The premise that a rising corner would keep a low string clean does not hold at 30 to 90 Hz: a 41 Hz note sits well inside the corner's range, and a gentle 2nd-order slope cannot separate it from the clipper. This is the same problem ADR 0035 measured on the amp drive. ADR 0072 solved it with a crossover that keeps the low band out of the clipper, not with a high-pass. A tone preamp that is meant to keep low notes clean needs that dry-low split, or it is not an improvement on the amp drive's Tight shelf.

**The mid sweep (9 dB peak, Q 1.0, each setting against the peak found on a 1% grid from 100 Hz to 4 kHz):**

| setting (Hz) | peak found (Hz) | level (dB) |
|---|---|---|
| 250 | 250 | 9.00 |
| 500 | 501 | 9.00 |
| 1000 | 996 | 9.00 |
| 1500 | 1498 | 9.00 |

The sweep tracks the setting to within 0.4% and the level is exact. The control works; the question is whether a continuous sweep is worth a knob over the two-position switches the board already has.

**Aliasing: 7.3 kHz at 0.3, drive 0.8, folded harmonics (dBc re the 7.3 kHz output):**

| anti-alias | H4 folded to 18.8 kHz | H5 folded to 11.5 kHz | H6 folded to 4.2 kHz |
|---|---|---|---|
| off (bare clipper) | -29.6 | -15.5 | -30.7 |
| on (ADAA, ADR 0025) | -35.2 | -27.8 | -54.5 |

Reading: ADAA helps by 5 dB on the folded 4th, 12 dB on the folded 5th and 24 dB on the folded 6th. The folded 5th at -28 dBc is still the one that reaches the audible band, so a real build should use the same oversampling-free route as ADR 0072 and listen. These are fold-back figures for one input level, not a bar; the shipped drives use ADAA already (ADR 0025).

**Zero latency:** the prototype has no buffer and no oversampler, so it adds none. The test `blend_one_is_the_dry_input_and_extremes_stay_finite` checks the Blend is exact and every extreme stays finite.

## Tests (all pass)

- `harmonics_by_drive`: the H2 rise with drive, and finite output.
- `low_end_retention_on_b1_and_e1`: finite output across adaptive and drive.
- `mid_sweep_moves_the_peak`: the peak lands within 10% of each setting and at +9 dB.
- `aliasing_with_and_without_adaa`: finite output with ADAA on and off.
- `blend_one_is_the_dry_input_and_extremes_stay_finite`: Blend 1 is exact; all bands at +12 dB and Drive 1 stay finite.

## Options

1. **Extend the DI preamp (Pedal 22) with a continuous mid sweep and an Adaptive low-cut mode.** The DI already has a Blend, four tone bands and a Valve/Tight switch. The sweep and the drive-linked low cut are small additions to it, with new ids beside the old ones. No new slot, and the board stays at 23 effects. **Recommended** as the first step, because the measurements say the adaptive low cut is not the low-end fix, so it should be built only if a listen says the sweep is worth having.
2. **A new Pedal 26 in the "DRIVE AND PREAMP" category**, built from the prototype's chain. It would also need ADR 0072's dry-low crossover before the clipper to make the low-end claim true. That is a full pedal with its own editor stompbox, saved ids and the rules in `AGENTS.md`, for a gain of one control (the sweep) and a drive-linked bias.
3. **Leave it.** The amp drive, the DI and the bass overdrive cover the ground, and the sweep can be listened to on the DI before anything is built.

## Recommendation

Option 1, pending a listen. The one thing this planning shows is new is the continuous mid sweep, which fits on the DI without a slot. The drive-linked low cut should not ship on its own, because it does not clean up the low end (measured above). If the user wants a separate pedal, the low end has to come from the dry-low crossover in ADR 0072, not from the high-pass in this prototype, and the pedal would be Pedal 26 with the controls above.

Whatever is built, it needs a listen on a real bass before it ships: the tests check levels, harmonics, sweep and stability, not how the touch or the low end sound (see `AGENTS.md`).

## Not done here

- No plugin code, parameter, number or sound changed; no dependency added.
- The bias range (0.05 to 0.35) and the 30 to 90 Hz corner are first guesses, not tuned against a reference.
- No sag or dynamic bias (ADR 0035's option 2 is still unbuilt).
- The levels are not matched across rows, so the gains are compared as shapes only.
- The prototype's clipper and EQ are not measured against the board's amp drive and DI on the same inputs: the comparison in "What the board already has" is from their ADRs, not a side-by-side run.
