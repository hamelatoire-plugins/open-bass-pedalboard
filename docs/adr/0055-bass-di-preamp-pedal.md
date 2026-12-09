---
status: accepted
---

# A bass DI/preamp pedal: clean blend, a low cut before the clipper, and four tone bands

Research and prototypes only. Nothing in the plugin changes: no parameter, no pedal number, no sound. The prototypes are test-only in `src/di_preamp_research.rs`, registered under `#[cfg(test)]` in `src/lib.rs`. Run them with `cargo test --lib di_preamp_research -- --nocapture` for the tables below.

This asks whether the plugin needs a DI/preamp pedal beside the Amp Drive (ADR 0016, ADR 0035) and the NAM Amp (ADR 0021, ADR 0047), what it would add, and how to voice it for bass. The circuit families are described in general terms: nothing here copies a product's circuit, name or branding.

## Circuit families, in general terms

Bass DI preamps fall into three families. They differ in what does the clipping and where the tone sits relative to it.

- **Valve-style (tube-emulation) DIs.** A gain stage with an asymmetric transfer curve (one side clips earlier) makes even harmonics, the "warm" part. The tone bands sit after the clipper. Sound: round, a little thick, less fizz.
- **Tight solid-state drive with a mid-heavy tone.** A symmetric clipper makes odd harmonics only, the "hard" part. A low cut before the clipper keeps the sub-bass from smearing into the clipper's intermodulation (the flub). The mids sit after the clipper, in a band that helps a bass cut through a mix. Sound: punchy, focused, more fizz at high drive.
- **Clean studio DIs.** No clipper. A blend and a few tone bands, so the bass is recorded as played. The clean path is the reference for the other two.

The controls these share are a clean blend (mixing the untouched bass back in, so the fundamental stays), drive, presence (a high shelf), grunt (a low shelf), a mid band with a switch, and an attack band. The "tilt" idea reduces to grunt and presence moving in opposite directions, so it is not a separate control.

## What it would add beside the existing pedals

- **Amp Drive (ADR 0016, ADR 0035)** already has Level, Blend, Presence, Drive, the Tight knob (a low shelf cut of up to 6 dB before the clipper, with the matching boost after it, ADR 0035; a shelf, not the high-pass this ADR proposes), a Bass shelf with an 80/40 Hz switch, a Mid peak with a 500/1 kHz switch, and a Treble shelf. Its clipper is symmetric (`DRIVE_BIAS = 0.15`, a small bias). So on the Amp Drive, the new things a DI pedal could add are:
  1. an **asymmetric (valve-style) clipper** as a choice: the Amp Drive's bias is small, so its even harmonics are weak (see the tables below);
  2. an **attack band** (a peak near 1.8 kHz), which the Amp Drive does not have;
  3. a **clean-studio mode** with no clipper, which the Amp Drive cannot reach at drive 0 (it still runs the clipper's nonlinearity at small levels).
- **NAM Amp (ADR 0021, ADR 0047)** plays captured real amps and DIs. A DI pedal built from equations is cheaper to run, has no model file to load, and its controls are the ones a player expects. It does not replace a capture of a specific unit.

So a new pedal is worth building only if it adds the asymmetric choice and the attack band that the Amp Drive lacks. Otherwise the same two switches fit on the Amp Drive (see Options).

## Proposed controls and voicing

- **Clean blend** (0 to 1): mixes the untouched input in after the tone bands. At 1 the output is the input, bit for bit (tested).
- **Drive** (0 to 1): through the shipped `drive_gain` curve (60^drive), so it matches the Amp Drive's range.
- **Voicing switch: Valve / Tight.** Valve is the asymmetric clipper (bias 0.3). Tight is the symmetric clipper (bias 0).
- **Tight low cut** (off, 90, 120 or 160 Hz; a 2nd-order high-pass before the clipper). Default 120 Hz in Tight, off in Valve.
- **Grunt** (±12 dB): low shelf at 100 Hz.
- **Mid** (±12 dB) with a **500 Hz / 800 Hz switch**: a peak, Q 0.9.
- **Attack** (±12 dB): a peak at 1.8 kHz, Q 1.2.
- **Presence** (±12 dB): a high shelf at 3 kHz.
- **Output** to the cabinet stand-in: a 6 kHz low-pass after the clipper and a 25 Hz DC block, as in the Amp Drive.

Every band is a biquad from `Coeffs` in `dsp.rs`, the same as the Amp Drive's, and the clipper is `drive_curve`-style `tanh` with a bias. No new dependency, no allocation in `process`.

## Measurements

Mono, 48 kHz, 2 s steady (the first 0.5 s discarded so the DC block settles), Hann window, single-bin DFT. Harmonics are in dB relative to the fundamental; intermodulation is in dB relative to the 0.15 input. Source: the `research_table` test.

### Harmonics at 55 Hz, input 0.15, flat tone, blend 0

| family | drive | H2 | H3 | H4 | fizz above 3 kHz |
|---|---|---|---|---|---|
| Valve | 0.3 | -23.2 | -35.8 | -51.9 | -51.2 |
| Valve | 0.7 | -20.2 | -13.6 | -25.9 | -51.8 |
| Tight | 0.3 | -107.6 | -33.6 | -129.8 | -50.2 |
| Tight | 0.7 | -116.4 | -13.2 | -122.0 | -49.3 |

Reading it: the Valve family has a real second harmonic (-20 dB at drive 0.7) and the Tight family has essentially none (below -100 dB), so the bias alone selects warm or hard. Fizz above 3 kHz is within 2 dB across both, so the clipper's bias does not change top-end fizz on its own. The fizz is set by drive, and the anti-aliasing from ADR 0025 still applies on a real build.

For comparison, ADR 0035's baseline clipper (the Amp Drive's, with the tone stack flat) measured H2 -24.6 dB and H3 -16.6 dB at input 0.1, and H2 -30.7 dB and H3 -10.2 dB at input 0.3, both at drive 0.7. The Valve family here has H2 -20.2 dB at drive 0.7 with input 0.15, so its second harmonic is the stronger of the two, but the inputs and the cabinet stand-in differ; treat the comparison as indicative.

### Low intermodulation, 55 and 82 Hz at 0.15 each, drive 0.7 (dB relative to 0.15)

| variant | 27 Hz | 28 Hz | 109 Hz | 137 Hz |
|---|---|---|---|---|
| Valve, no low cut | -4.1 | 0.9 | 2.3 | -7.0 |
| Tight, no low cut | -13.3 | 0.6 | 2.7 | -19.5 |
| Tight, low cut 90 Hz | -25.9 | -11.0 | -0.1 | -28.4 |
| Tight, low cut 120 Hz | -31.8 | -16.6 | -6.1 | -39.0 |
| Tight, low cut 160 Hz | -41.0 | -25.5 | -15.7 | -55.4 |

The low cut lowers the 109 Hz product by 8.8 dB at 120 Hz (2.7 to -6.1). **Caveat:** the same cut also lowers the 55 and 82 Hz fundamentals by a linear 2nd-order high-pass response (about -7 dB at 82 Hz and -13 dB at 55 Hz at 120 Hz), so part of every drop is linear filtering, not clipper behaviour. The table is the raw levels; it does not separate the two. A clean comparison needs each product normalised by its own linear response, which this prototype does not do. The test asserts only the absolute 109 Hz drop of more than 3 dB. Listening on a real bass is what settles whether the flub is reduced.

### Tone bands, magnitude in dB

| setting | 55 | 100 | 250 | 500 | 800 | 1.8k | 3k | 6k |
|---|---|---|---|---|---|---|---|---|
| flat | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 |
| grunt +6 | 5.5 | 3.0 | 0.2 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 |
| mid +6 at 500 | 0.1 | 0.3 | 2.2 | 6.0 | 3.4 | 0.6 | 0.2 | 0.1 |
| mid +6 at 800 (switch) | 0.0 | 0.1 | 0.8 | 3.4 | 6.0 | 1.7 | 0.6 | 0.1 |
| attack +6 | 0.0 | 0.0 | 0.1 | 0.4 | 1.1 | 6.0 | 2.3 | 0.4 |
| presence +6 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.7 | 3.0 | 5.7 |

The bands are independent: grunt does not touch the mids, and the mid switch moves the peak as intended (the 500 Hz gain drops from 6.0 to 3.4 dB when the peak moves to 800 Hz). The mid and attack peaks are wide enough (Q 0.9 and 1.2) that adjacent bands overlap; a mid peak at 6 dB leaves 3.4 dB at 800 Hz when it sits at 500 Hz.

## Tests (all pass)

- `the_clean_studio_di_is_transparent`: flat Clean is within 0.01 dB of unity at 55 Hz, 1 kHz and 6 kHz.
- `full_clean_blend_is_the_bass_untouched`: blend 1 returns the input exactly, with the other controls at their extremes.
- `the_tube_family_is_the_even_harmonic_one`: Valve H2 is more than 5 dB above Tight H2, and Tight is odd-dominated.
- `the_pre_clip_low_cut_reduces_the_low_intermodulation`: the 109 Hz product falls by more than 3 dB with a 120 Hz low cut (see the caveat above).
- `the_mid_switch_moves_the_mid_band`: the 800 Hz switch moves the peak (a 2 dB margin at 500 and 800 Hz).
- `every_control_at_its_extremes_stays_finite`: every family at drive 1, every band at ±12 dB and a 200 Hz cut produces finite samples.

## Options

1. **A new DI/preamp pedal** with the controls above, in a new slot (a new `Pedal` number at the end, ADR 0018). Full control of the voicing. Costs a slot's worth of the board, another editor stompbox, and the saved-identity rules in `AGENTS.md`.
2. **Extend the Amp Drive** with a Valve/Tight switch (the clipper's bias) and an attack band. No new pedal and no new slot. The existing Tight shelf stays as it is; a true high-pass would be a further change. New ids are added beside the old ones so saved sessions load. The clean-studio mode is not covered: the Amp Drive always runs its clipper unless Blend is at 1.
3. **Do nothing.** The Amp Drive plus a NAM capture covers the ground. Cheapest, but the Amp Drive's clipper stays weak on even harmonics.

## Recommendation

Option 2 first. The Amp Drive already has a pre-clip tight shelf, the mid switch, the clean blend and the tone bands; the two things it lacks (an asymmetric clipper and an attack band) are small additions, and they keep the board at nineteen effects. The clean-studio case is the one gap option 2 leaves. If the user wants a separate DI on the board, option 1 with the controls above is ready to build, and the Valve/Tight switch and 120 Hz default are the voicing to listen to first.

Whatever is built, it needs a listen on a real bass before it ships: the tests check levels, harmonics and stability, not how the flub or the touch sound (see `AGENTS.md`). The low-cut claim in particular needs the caveat above resolved by a linear-normalised measurement or by ear.

## Not done here

- No plugin code or sound changed, and no runtime dependency added.
- The Valve family's bias (0.3) and the 120 Hz default are first guesses, not tuned against a real preamp.
- No sag or dynamic bias (ADR 0035's option 2 is still unbuilt); a DI that moves with touch would need it.
- The fizz numbers are measured before anti-aliasing and at one level; the shipped clipper's anti-aliasing (ADR 0025) reduces the fold-back on a real build.

## What was built

- A new effect, Pedal 22 (`DI preamp`), in `src/effects.rs` (`DiSettings`, `DiPreamp`, `di_tone_stack`). Its controls are Drive, Blend, Grunt (100 Hz low shelf), Mid (500 Hz, or 800 Hz with the switch, Q 0.9), Attack (1.8 kHz peak, Q 1.2), Presence (3 kHz high shelf) and Level, plus the Valve / Tight switch (bias 0.3 or 0), the low cut (off, 90, 120 or 160 Hz; default 120 Hz for both voicings) and the clipper's anti-aliasing from ADR 0025.
- The chain is: low cut, drive, clipper, DC block at 25 Hz, a 6 kHz low-pass as the cabinet stand-in, the four tone bands, then the blend. There is no latency, and it runs no allocation in `process`.
- The parameters are one nested group, `di_*`, with new ids. `Settings` holds the defaults, and `param_defaults_match_the_engine_defaults` checks them.
- The prototype's tests are ported to the real pedal (`src/effects.rs`, `di_tests`). `src/di_preamp_research.rs` and its `#[cfg(test)]` line are removed.
- The low cut is a choice of four values (an enum parameter), not a continuous control, so a session saves one of the four.
- The default voicing is Tight with the 120 Hz cut. Valve does not change the cut: the two are separate controls, unlike the first proposal's "120 Hz in Tight, off in Valve".

The sound is not yet judged on a real bass. Listen to it before deciding on the Valve bias (0.3) and the cut defaults.

