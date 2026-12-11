---
status: accepted
---

# A stompbox overdrive for bass with dry lows

Research and measurements, built as `Pedal::Overdrive` (see "What was built" below). The measurements were made on the test-only prototype in `src/overdrive_research.rs`, since removed; the built pedal's tests and `print_measurements` replace it. The board has an amp-style drive (ADR 0016, tightened by ADR 0035) and a fuzz (ADR 0036), but no stompbox overdrive: a pedal that is a small, clipped gain stage with a tone control and a level, which bass players reach for when they want a little grit without the amp's tone stack or the fuzz's collapse.

The rules stay as they are: allocation-free `process`, a bit-exact bypass with the pedal off, zero added latency, and no changed or reused ids. A new pedal goes at the end of `Pedal`'s numbers (ADR 0013), with new parameter ids.

## What the circuit families do

Described generically from how each one is built. These are my summaries of the common topologies, not measurements of any product, and no component values are quoted.

- **Op-amp soft clipper with diodes in the feedback loop.** An op-amp stage whose feedback network clips: a pair of diodes in the feedback path limits the output to about a diode drop either side. The gain network has a capacitor in series with the ground resistor, so the stage's gain rises above a corner frequency: it is unity for the lows and gets its full gain in the mids. The result is the classic "mid hump". The low band is barely driven, so it stays clean, and the mids are driven hard. For a bass that means the low strings lose their clipping and the band around 0.7 to 1 kHz is pushed. Symmetric diode clipping makes odd harmonics only.
- **Transparent overdrive.** A mild clipper mixed with a large clean component, so the drive colours the signal without a big change in its shape. The clean blend keeps the fundamental and the dynamics. Its distinguishing feature is the dry path, not the clipper.
- **JFET and MOSFET drives.** A transistor in its non-linear region: the transfer curve has a gentler knee than a diode pair, and the bias point sets the balance of even and odd harmonics. JFET-style drives are usually asymmetric (even harmonics, warm) and MOSFET-style are harder and more symmetric. On a bass the bias controls how much the lows are squashed.
- **Bass overdrives with a dry low band.** A crossover (typically a Linkwitz-Riley split somewhere between 100 and 250 Hz) sends the low band straight through and the highs through the clipper, then sums them. The lows never see the clipper, so the fundamental of a low string keeps its shape, and the clipper only sees the strings where it sounds musical.

## What is different from what the board already has

- **The amp drive (ADR 0016).** A biased `tanh` clipper after a 30 Hz high-pass and before a 6 kHz cab low-pass and a tone stack. The low end goes into the clipper at full gain. Its Blend mixes the full-band dry signal back in, so a low note is clipped and dry at once, which gives the square-wave low end that ADR 0035 measured. A Tight shelf (ADR 0035) was added to cut that. The crossover variant below does not need Tight: its low band never reaches the clipper.
- **The fuzz (ADR 0036).** Very high gain, asymmetric, and far more compressed. A stompbox overdrive is a smaller gain with an audible but recognisable bass note.
- **The new gap:** a pedal that is an overdrive in the clean-ish sense, with a low end that is clean because the crossover keeps it out of the clipper, and a tone that can move the mid hump. The board has nothing between a clean blend (the drive, with the square-wave low end) and a fuzz.

## The clipping model and its aliasing

Every variant uses the drive's clipper (or a symmetric or algebraic one) with the first-order antiderivative anti-aliasing of ADR 0025 (`Adaa` in `analogue.rs`), so there is no oversampling and no latency. The aliasing and the folded harmonics are measured below.

- **`drive_curve`** (baseline): a `tanh` with a bias, so even harmonics are present. ADAA is its own anti-aliasing.
- **`tanh`** (the op-amp hump and the transparent mix): symmetric, so no even harmonics; its antiderivative is `ln cosh`.
- **`fet_curve`**: an algebraic `u / sqrt(1 + u²)` with a bias of 0.25. Its antiderivative is `sqrt(1 + u²)`, so it also gets ADAA. It is gentler than `tanh` at the knee.

The op-amp hump's gain path is high-passed at 720 Hz, so `u = x + gain · hp720(x)`. The crossover's high band is a 4th-order Linkwitz-Riley high-pass at 150 Hz (two cascaded 2nd-order Butterworth sections), and its low band a matching low-pass; the low band is summed with the clipped high band, unclipped.

## Measurements

From `cargo test --release --lib overdrive_research -- --ignored --nocapture` (the `measure` test). Mono, 48 kHz, 0.5 s warm-up and a 2 s window, so every frequency is a whole number of cycles and the DFT bins are exact. Drive 0.6 unless stated. **Levels are not matched:** the gain figures are the absolute output level re the input, so a variant with a larger gain is louder, not better. Compare the shapes (harmonic and intermodulation levels relative to the fundamental) and the gain differences inside one table. The output level is 0.7 for every variant, as the amp drive's.

**Harmonics of a 41.0 Hz sine (E1 is 41.2 Hz; 41.0 is used so the bins are exact).** Gain is re the input. H2 to H5 are dB re the fundamental.

| variant | input | gain dB | H2 | H3 | H4 | H5 |
|---|---|---|---|---|---|---|
| baseline (amp drive) | 0.1 | 14.7 | -24.1 | -20.7 | -39.0 | -40.6 |
| op-amp hump | 0.1 | -4.6 | -112.7 | -61.2 | -123.6 | -121.1 |
| transparent | 0.1 | 5.9 | -116.2 | -29.9 | -123.1 | -58.3 |
| FET-biased | 0.1 | 14.0 | -18.9 | -20.2 | -31.1 | -38.9 |
| low crossover | 0.1 | -2.9 | -90.7 | -109.1 | -113.7 | -109.1 |
| baseline (amp drive) | 0.3 | 8.0 | -27.1 | -10.8 | -30.4 | -19.2 |
| op-amp hump | 0.3 | -4.7 | -105.5 | -42.3 | -113.8 | -83.9 |
| transparent | 0.3 | 2.4 | -111.7 | -16.1 | -140.7 | -29.3 |
| FET-biased | 0.3 | 7.6 | -23.2 | -11.5 | -26.6 | -19.8 |
| low crossover | 0.3 | -2.9 | -80.7 | -104.4 | -102.2 | -129.0 |

Readings:

- A 41 Hz note at 0.1 never reaches the op-amp hump's clipper: its gain path is high-passed, so the fundamental passes at -4.6 dB with its harmonics below -100 dB. The hump only clips what the mids and highs contain. This is the thinning the hump is known for, and it is audible as a clean low note under a driven top.
- The low crossover passes a 41 Hz note at exactly the output level (-2.94 dB = 0.7 in amplitude) with every harmonic below -80 dB. Its low band is the dry signal.
- The baseline clips the low note: at 0.3 its H3 is -10.8 dB, the square-wave value. ADR 0035's Tight shelf is the existing answer; the crossover avoids the problem instead.
- The baseline's gain of 14.7 dB at 0.1 is the clipper's gain (60^0.6 ≈ 12.5) doing its job on a low note: a clipped low note comes out louder than a dry one. That is why the crossover's low E sits about 18 dB under the baseline's. Level matching is part of the design, not of this measurement.
- The FET-biased curve has H2 and H3 within 3 dB of the baseline's: its even harmonics are of the same order, so the bias is the difference from the baseline, not a different spectrum.

**Low-end retention: fundamental gain (dB re input) for a steady note at 0.1.**

| variant | E1 41.0 Hz, drive 0.2 | E1 41.0 Hz, drive 0.6 | B1 62.5 Hz, drive 0.6 |
|---|---|---|---|
| baseline | 2.6 | 14.7 | 15.6 |
| op-amp hump | -4.3 | -4.6 | -4.1 |
| transparent | 0.4 | 5.9 | 7.1 |
| FET-biased | 2.0 | 14.0 | 14.8 |
| low crossover | -3.1 | -2.9 | -1.3 |

The crossover's low band is the dry signal at every drive (within 0.2 dB of -3.1 dB at 41 Hz). The op-amp hump is flat across drive, so the lows do not follow the drive knob. The baseline and FET gains rise by 12 dB from drive 0.2 to 0.6 because the clipper is on the low note. The B1 at 62.5 Hz reads 1.8 dB above the crossover's dry level (-1.3 against -3.1 dB). That is a leak, not a boost: the 150 Hz high-pass's skirt still reaches the clipper at 62.5 Hz, and the clipper's gain (12.5) multiplies it. So the "low band never sees the clipper" claim holds at E1 (41 Hz, within 0.2 dB of dry) but not at B1. A steeper high-pass, a higher split, or a split that moves with Drive would remove the leak; this is a design point to fix before building, not a measurement of a finished pedal.

**Chord intermodulation: 41.0 + 62.5 + 83.5 Hz at 0.1 each, drive 0.6.** The harmonic column is the partials at 2 to 5 times each chord note; the IM column is all other energy from 0.5 to 250 Hz, dB re the chord's fundamental power.

| variant | harmonics dB | intermodulation dB | 41 Hz gain dB |
|---|---|---|---|
| baseline | -30.7 | -10.5 | 10.9 |
| op-amp hump | -63.9 | -44.8 | -4.6 |
| transparent | -39.1 | -16.9 | 4.0 |
| FET-biased | -28.1 | -10.5 | 10.3 |
| low crossover | -50.2 | -52.5 | -2.9 |

The crossover has the least intermodulation and harmonic energy of the clipping variants, because the chord's low notes mostly stay out of the clipper (the leak at B1 above is the part that does not). The op-amp hump also keeps the low notes clean, but its intermodulation is higher than the crossover's (-44.8 against -52.5) because the mids and the 83.5 Hz note still hit the clipper. The baseline and FET are about 40 dB higher in intermodulation than the crossover: the "flub" that ADR 0035 describes is this number.

**Aliasing: 7.3 kHz sine at 0.3, drive 0.6 (dBc re the 7.3 kHz output).**

| variant | 26.1 kHz | 18.8 kHz | 11.5 kHz |
|---|---|---|---|
| baseline | -59.7 | -65.9 | -43.0 |
| op-amp hump | -59.3 | below -150 (numerical zero) | -41.8 |
| transparent | -61.4 | -167.3 | -50.9 |
| FET-biased | -60.4 | -61.9 | -43.4 |
| low crossover | -59.7 | -65.9 | -43.0 |

**Correction to the reading of the 26.1 kHz column.** 26.1 kHz is above the 24 kHz Nyquist of this rate, so a bin at 26.1 kHz reads the content at its mirror, 21.9 kHz: the 3rd harmonic of 7.3 kHz itself, not an alias. The aliases that actually fold back are 18.8 kHz (the 4th harmonic, 29.2 kHz, folded) and 11.5 kHz (the 5th, 36.5 kHz, folded). ADR 0036's table uses the same column labels, so its 26.1 kHz column should be read the same way.

Against that: the symmetric variants (op-amp hump and transparent) make no even harmonics, so their folded 4th is at the numerical floor. The baseline and the crossover (same clipper, ADAA) have the folded 4th at -66 dBc, which is the ADR 0025 bar's territory. The FET-biased curve's folded 4th is -62 dBc, 4 dB above the baseline, because the bias adds even harmonics. The folded 5th sits at about -41 to -51 dBc for all of them, and it is the one that lands in the audible band at 11.5 kHz.

**Not measured:** the crossover's phase at 150 Hz. An LR4 low-pass and high-pass sum to a flat magnitude, but the clipped high band and the dry low band are not in phase at the split, so the sum can notch around the crossover. Measure it with a sine sweep of the summed output before this is built. The op-amp hump's thinning relative to the mids (its low-to-mid level ratio) was not measured either: the table shows only the low notes' absolute level.

## Controls

Proposed, for a new pedal placed at the end of `Pedal`'s numbers:

- **Drive**: the gain into the clipper (60^Drive, as the amp drive).
- **Tone**: a tilt or a low-pass after the clipper (the top end), as the fuzz's Tone.
- **Level**: the output level.
- **Lows**: how much dry low band is summed under the clipped high band, 0 to 1. At 1 it is the full dry low band (the crossover as measured); at 0 the crossover is off and it is a plain clipper. This is the bass control the board's other drives lack.
- **Voice** (a switch, Thin or Full): on Thin the op-amp hump's 720 Hz high-pass is in the gain path before the clipper, so the mids are driven harder; on Full it is off, a flat gain path. It is the only control that changes the clipper's character rather than its level.

## Options

1. **Dry-lows crossover overdrive (`low crossover`)**: a crossover at 150 Hz with the clipper on the high band, Lows and Voice as above. It keeps the low end at the dry level and has the least intermodulation of the clipping variants. The cost is the crossover's phase at the split (not measured) and a slightly thinner feel at the crossover.
2. **Op-amp mid-hump overdrive (`op-amp hump`)** on its own, without the crossover: a smaller low-end cost than the baseline but more intermodulation than option 1, and a sound that is thin by design. Better as the Voice switch inside option 1 than as a pedal of its own.
3. **Transparent overdrive with a clean blend**: close to the amp drive's Blend, which the board has (ADR 0016), so it does not earn its slot on its own. Not recommended.
4. **FET-biased overdrive**: a gentler, asymmetric version of the amp drive's clipper. Its spectrum is near the baseline's (see H2 and H3 above), so it does not add much over the amp drive. Not recommended as a separate pedal.
5. **Leave it.** The amp drive with Tight and the fuzz cover drive and grit. A player who wants a clean low note under a driven top has the Blend and Tight already.

## Recommendation

Build option 1, the dry-lows crossover overdrive, with the Voice switch from option 2 and the Lows control. It is the only variant here that keeps a low E at its dry level under drive and whose low band stays out of the intermodulation: the chord's intermodulation is 52 dB below the fundamentals with the crossover, against 10 dB for the amp drive. It earns its slot because the amp drive's Blend and Tight do not do this (the Blend adds the full-band dry, so the low note is still clipped; Tight reduces the clipping, not removes it).

Conditions before it is built:

- Measure the crossover's phase sum at 150 Hz (a sweep of the summed output), and fix the crossover point or add an allpass to the dry low band if it notches.
- Listen on a real bass to the Voice switch's thin and full settings, since the hump's thinning is the change a player hears and it is not measured relative to the mids here.
- Keep ADAA for the clipper, so the new pedal adds no aliasing beyond the baseline's and no latency, and keep the folded 4th within the baseline's -66 dBc.
- A new pedal goes into `Settings`, `BassPedalboardParams`, the editor and `param_defaults_match_the_engine_defaults`, with the bit-exact bypass test (`every_pedal_off_is_a_bit_exact_bypass`) and `processing_never_allocates` kept passing.

## What was built

The dry-lows crossover overdrive is `Pedal::Overdrive` (25) in `src/bass_overdrive.rs`: option 1 with the Voice switch from option 2 and the Lows control. Its controls are Drive, Tone, Lows, Level and THIN / FULL, in a `bod` nested group of `BassPedalboardParams`, and it's in `Settings` as `overdrive`. The pedal is off by default, and every other pedal is unchanged.

- **Split:** a 4th-order Linkwitz-Riley crossover at 150 Hz. The clipper sees the high band, mixed with the full band by Lows (at 0 the clipper takes the whole bass, at 1 the high band only), and the dry low band is summed back at Lows.
- **Clipper:** the amp drive's curve (`drive_curve`) on FULL, and the op-amp's `tanh` on the gain path high-passed at 720 Hz on THIN. Both use the ADR 0025 antiderivative anti-aliasing, so there's no oversampling and no latency.
- **Tone:** a low-pass from 800 Hz to 6 kHz after the clipper, with the 6 kHz speaker-like low-pass and a 30 Hz high-pass as the amp drive has.
- **Level:** 0.7 at 0 dB, as the amp drive's output.

### Measured (`src/bass_overdrive.rs`, `print_measurements`, release)

41.0 Hz sine at 0.1, drive 0.6, Lows 1: the full voice's low E is at -2.93 dB (the dry level is -3.1 dB), with every harmonic below -90 dB. The thin voice is at -3.13 dB. With Lows at 0 the same note is at +14.7 dB with H3 at -20.7 dB, the clipped note the split avoids.

The crossover's phase, a condition in this ADR: the LR4 low and high bands sum to an allpass, so the magnitude is flat through the split (the test `the_crossover_sum_has_no_notch_around_its_split` holds it within 1 dB from 60 to 400 Hz), and the phase turns through 360 degrees across the band. The phase is not measured by ear; listen on a real bass.

### Known limits (not fixed)

- **Leak at the top of Drive:** the high band's skirt below 150 Hz reaches the clipper, and the clipper's gain multiplies it. At drive 0.6 the low E is within 1 dB of dry, but at drive 1.0 it reads about +1.2 dB (-1.9 dB against -3.1). The ADR's B1 leak (62.5 Hz) is the same effect. A steeper split or one that moves with Drive would cut it; not built.
- **Thin's mids:** the thin voice's mids are measured only as different from the full voice's, not as a level or tone against the mids of a real op-amp. The ear decides.
- The aliasing is the clipper's own (ADAA, as the amp drive); the folded 4th at 18.8 kHz sits at -94 dBc on FULL for a 7.3 kHz sine at drive 0.6, within the -60 dBc bar in the tests.

