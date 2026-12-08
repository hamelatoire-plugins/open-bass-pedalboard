---
status: accepted
---

# Making the flanger sound more like an analogue flanger, for bass

The board's flanger (ADR 0018) is the simplest flanger that works: a sine-swept delay of 0.5 to 7.5 ms, read with linear interpolation, with a clean regen (0 to 90 %), the flanged copy high-passed at 150 Hz, and a dry/wet mix. This ADR researches what the analogue flangers do that it doesn't, measures the candidates in test-only prototypes, and recommends a design to approve. The prototypes were test-only in `src/flanger_research.rs`; they are removed now that the pedal has the chosen changes (see "What was built").

The rules stay the same: zero added latency, allocation-free `process`, a bit-exact bypass when off, no renamed or reused parameter ids, and every effect voiced for bass (keep the low end, track to 25 Hz).

## What the classics do

Sources are listed at the end. I read the search results and the summaries, not the full papers, so the numbers below that come from a source are marked as such, and the rest are my derivations.

- **Bucket-brigade (BBD) flangers** (Electric Mistress and other designs built on 1024-stage BBD chips of the MN3207 family). The delay is set by the clock: a 1024-stage chip gives a delay of 1024 / (2 × clock frequency). The forum threads and Electric Druid's MN3207 page give clock ranges of about 10 kHz to 500 kHz, which is roughly 1 ms to 51 ms ([Electric Druid](https://electricdruid.net/product/mn3207-1024-stage-delay-line/), [DIY Stompboxes](https://www.diystompboxes.com/smfforum/index.php?msg=926619)). A clock set by a voltage-controlled oscillator makes the sweep's law the clock's: delay is proportional to 1/clock, so a sine LFO on the clock is not a sine on the delay (the bottom of the sweep is compressed and the top is stretched). The clock's transfer rate is also the BBD's sample rate, which is `stages / delay`.
- **BBD signal path.** A BBD is a sampled delay line. Before it sits an anti-alias low-pass, whose cutoff the references describe as tracking the clock (not checked in the full papers); after it a reconstruction low-pass rounds off the stepped output. Real units add a compander (NE570-type) with its noise and its level-dependent tilt, and clock feedthrough. Raffel and Smith ([DAFx 2010](https://dafx.de/paper-archive/details/JhVfAOFXD1lAtctkMTUODg)) model these circuits and note that the filters and compander matter as much as the chip. Mačák ([DAFx 2016](https://dafx.de/paper-archive/details/nVqNstXotIgbz1cjWBgj8g)) simulates an Electric Mistress's LFO, clock generator and BBD stages as a whole, and stresses that the LFO must be modelled accurately. Holters and Parker's combined BBD and filter model ([DAFx](https://dafx.de/paper-archive/details/KbFTgvcTMmHQ2bHZvOUekw)) is the reference for the reconstruction and input filters.
- **BBD gain falls at high clock rates**, which shifts the wet/dry balance across the sweep ([DIY Stompboxes](https://www.diystompboxes.com/smfforum/index.php?msg=923378)). This is forum-reported, not measured here.
- **Regen (feedback) in a BBD loop** runs through the chip and the filters, so each lap loses top end and gains saturation. That is why BBD repeats darken and why high regen stays musical rather than hard-edged.
- **Tape flanging** ([Sound On Sound](https://www.soundonsound.com/node/4934612), [Sweetwater](https://www.sweetwater.com/insync/through-zero-flanging/)): two tape machines play the same material, one varied in speed until the delay passes through zero against the other, and the sum of the two is the output. The classic tape flanger had no regen, and its sweep was irregular because the capstan motors have inertia.
- **Through-zero** is the tape effect in digital form: the relative delay between the two copies crosses zero, and the notch sweeps through the whole band, cancelling at the zero point ([Sweetwater](https://www.sweetwater.com/insync/through-zero-flanging/)).
- **Negative regen** flips the comb: the notches become peaks at the half-odd multiples and the sound goes hollow ([Sound On Sound](https://www.soundonsound.com/node/4904778)).
- **The flanger/chorus distinction** is the minimum delay: a flanger's delay goes from near zero up, a chorus's from a longer base ([Dattorro, JAES 1997](https://ccrma.stanford.edu/%7Edattorro/EffectDesignPart2.pdf), via a secondary summary). The Dattorro summary I found also disagrees with itself about the sign of the flanger's feedback, so I didn't use it for the sign.

## The board and Open Flanger

| | Board (`effects::Flanger`) | Open Flanger (`flanger.rs`, `delay.rs`) |
|---|---|---|
| Sweep | sine LFO, linear in delay, 0.5 to 7.5 ms | triangle or sine, linear in delay, 0.1 to 10 ms with a manual |
| Interpolation | linear (`dsp::DelayLine::read`) | 4-point Hermite (`delay.rs`) |
| Regen | 0 to 0.9, positive only, **no filter and no saturation in the loop** | -0.9 to 0.9, a 12 kHz one-pole and a soft clip in the loop |
| Through-zero | no | yes: the swept tap against a fixed tap in the middle of the sweep, zero latency |
| Bass | the flanged copy is high-passed at 150 Hz, outside the loop | no low cut |
| Sync | no | yes (tempo divisions) |

Open Flanger has the fuller design (through-zero, negative regen, a loop filter, Hermite), but it has no low cut, so it would let the lows of a bass into the comb. Its design can be copied; its low end cannot.

## The gaps that matter on a bass

Each one is measured below (`cargo test --lib flanger_research -- --nocapture`), with the prototype the measurement uses.

1. **A sterile loop.** The board's regen goes straight back into the delay with nothing in the loop. At 0.9 regen the feedback rings for 166 ms and its response peaks 21 dB above its mean, and nothing darkens the repeats. A BBD-style loop (a 4.5 kHz one-pole and a soft clip) rings for 85 ms with the same peak height, and its repeats lose their top end as they go.
2. **Linear interpolation at short delays.** At 1.26 ms the linear read's error against the ideal sine at 12 kHz is -10.7 dB, against -18.7 dB for Hermite and -26.1 dB for 6-point Lagrange (more negative is closer). At 8 kHz it's -17.5 dB linear against -31.8 dB Hermite. The error changes with the fraction of a sample, so the top end moves through the sweep: a slow, high-frequency amplitude wobble that sounds like a dull, uneven sweep. At 1 kHz all three are close to exact.
3. **The 150 Hz wet high-pass moves the notches up.** The phase of the high-pass shifts the comb, so the lowest notch doesn't sit where the delay says. At 5.07 ms it should be at 99 Hz and is at 149 Hz; at 1.01 ms, 495 Hz and 557 Hz. On a bass this is the real sound of the comb, so it's a design choice, not a bug, but it's a choice to make on purpose.
4. **No through-zero.** The sweep never crosses zero, which is the classic "whoosh". Measured in the prototype: the two-tap wet is silent at the zero point (the test `through_zero_cancels_at_the_zero_point`), but at mix 1 its low end falls to 1.5 % of the wet energy from 8.7 % for the board's flanger, because two nearly equal taps cancel the lows near the zero point. Through-zero needs the 150 Hz high-pass to be a bass guard, not an afterthought.
5. **Only positive regen.** Negative regen lowers the comb's peak height (3.2 dB peak over mean at -0.5 against 9.6 dB at +0.5) and gives the hollow sound. It can't be reached today.
6. **A linear sweep.** The notches move through log frequency at a rate that depends on where the sweep is: at LFO 0.1 (0.9 ms) the linear sweep moves 6.6 octaves per LFO unit, at 0.5 (2.6 ms) 2.3, at 0.9 (4.3 ms) 1.4. The short end is nearly five times faster than the long end. A log-time sweep (`min × (max/min)^lfo`) moves at 3.2 octaves per unit everywhere, which is how the BBD's clock-to-delay law and a musical sweep both behave.
7. **The BBD's clock-dependent bandwidth is out of range here.** A 1024-stage chip's sample rate is `1024 / delay`: 2.0 MHz at 0.5 ms, 410 kHz at 2.5 ms, 137 kHz at 7.5 ms, 41 kHz at 25 ms, and 20 kHz at 51 ms. Over the board's range the sampling never steps the signal (the sample-and-hold is transparent above 48 kHz), so modelling the clock's bandwidth or its aliasing would add cost for no audible effect. The BBD's audible character in this range comes from the fixed filters, the loop, and the compander's noise, not the clock. This depends on the 1024-stage number and the `stages / delay` relation, which I took from the forum threads; it should be checked against the MN3207 datasheet before anything is built on it.

## The prototypes

All in `src/flanger_research.rs`, one `Proto` struct with the options below. The board copy (the default) is checked against `effects::Flanger` to 1e-4 after the fade (`the_board_copy_matches_effects_flanger`), so the comparisons start from the board's real behaviour.

- **BBD path** (`bbd: true`): the input passes a 9 kHz anti-alias low-pass, the delay is sampled and held at the BBD's clock (`stages / delay`, so the hold is transparent in this range, see gap 7), a reconstruction low-pass at `BBD_TONE_HZ` (6.5 kHz, as the chorus uses), and the loop is a 4.5 kHz one-pole and a `tanh` soft clip. Feedback goes back into the BBD's input.
- **Exponential sweep** (`exp: true`): `min × (max/min)^lfo`.
- **Through-zero** (`through_zero: Some(-1.0)`): the swept tap against a fixed reference tap at the middle of the sweep, with polarity -1, then the 150 Hz high-pass. The output is `(1 - mix) × dry + mix × wet`: the dry signal never enters the comb, so nothing is delayed (both taps are in the past), and no latency is added.
- **Negative regen** (`feedback: -0.5`): the board's loop with its sign flipped.
- **Interpolators** (`Interp::Linear`, `Hermite`, `Lagrange6`): the delay line's read, with the same fractional-delay convention as the board.

## Measurements

From the test run (debug build for the tables; the CPU figures are from release, below). Fixed delays, impulse responses, full wet, unless stated.

**Comb responses.** `null` is the deepest point between 40 Hz and 1 kHz, `mean` the average level from 100 Hz to 2 kHz, `dB@` the level at the frequency, and `notches` the first four.

| delay | regen | interp | null (dB @ Hz) | mean 100–2k | 1 kHz | 5 kHz | 8 kHz | 12 kHz | first notches (Hz) |
|---|---|---|---|---|---|---|---|---|---|
| 1.01 ms | 0 | linear | -49.2 @ 557 | 0.0 | 6.0 | 5.7 | 5.2 | 4.1 | 557, 1507 |
| 1.01 ms | 0 | Hermite | -51.0 @ 557 | 0.0 | 6.0 | 5.9 | 5.7 | 4.9 | 557, 1507 |
| 2.53 ms | 0 | linear | -46.4 @ 615 | 0.0 | -30.8 | -1.4 | 2.8 | -1.9 | 255, 615, 1001, 1393 |
| 2.53 ms | 0 | Hermite | -47.1 @ 615 | 0.0 | -30.8 | -1.2 | 3.3 | -1.5 | 255, 615, 1001, 1393 |
| 5.07 ms | 0 | linear | -51.5 @ 895 | 0.0 | 6.0 | -0.7 | -9.2 | 3.5 | 149, 318, 507, 700 |
| 5.07 ms | 0 | Hermite | -54.7 @ 895 | 0.0 | 6.0 | -0.6 | -9.3 | 4.3 | 149, 318, 507, 700 |
| 7.49 ms | 0 | linear | -53.9 @ 740 | 0.0 | -10.9 | -9.5 | 5.1 | 4.0 | 223, 347, 477, 609 |
| 7.49 ms | 0 | Hermite | -61.5 @ 873 | 0.0 | -10.8 | -9.4 | 5.6 | 4.9 | 223, 347, 477, 609 |
| 2.53 ms | 0.7 | linear | -11.7 @ 292 | 0.1 | -7.6 | -5.1 | -0.5 | -3.7 | 292, 640, 1019, 1406 |
| 2.53 ms | 0.7 | Hermite | -11.7 @ 292 | 0.1 | -7.6 | -5.3 | -0.7 | -4.5 | 292, 640, 1019, 1406 |

The first notches are not at odd multiples of 1 / (2 delay) (100, 300 Hz at 5 ms) because of the 150 Hz high-pass (gap 3).

**Feedback tail and peak height** (2.5 ms, fixed). `-60 dB` is the time for the envelope to fall 60 dB; `peak` is the highest response point over 100 Hz to 2 kHz above the mean.

| regen | loop | -60 dB after | peak over mean |
|---|---|---|---|
| 0.5 | linear (board) | 26 ms | 9.6 dB |
| 0.5 | BBD (4.5 kHz, tanh) | 18 ms | 9.2 dB |
| 0.7 | linear | 51 ms | 12.8 dB |
| 0.7 | BBD | 31 ms | 12.2 dB |
| 0.9 | linear | 166 ms | 20.9 dB |
| 0.9 | BBD | 85 ms | 19.9 dB |
| -0.5 | linear | 26 ms | 3.2 dB |
| -0.7 | linear | 51 ms | 5.0 dB |

**Interpolation error** for a fractional delay (dB against the ideal sine; more negative is better):

| delay | 1 kHz (lin / Hermite / Lagrange6) | 4 kHz | 8 kHz | 12 kHz |
|---|---|---|---|---|
| 0.51 ms | -55.9 / -89.0 / -106.5 | -31.9 / -52.1 / -82.8 | -20.0 / -32.5 / -48.2 | -13.2 / -20.7 / -28.9 |
| 1.26 ms | -53.4 / -101.2 / -105.0 | -29.4 / -55.3 / -80.1 | -17.5 / -31.8 / -45.3 | -10.7 / -18.7 / -26.1 |
| 2.51 ms | -54.0 / -92.9 / -109.3 | -30.0 / -53.5 / -80.9 | -18.1 / -31.8 / -46.0 | -11.3 / -19.2 / -26.8 |

**Sweep speed**, in octaves of delay per unit of the LFO's range (board's range, 0.5 to 4.7 ms):

| LFO | delay | linear | log-time |
|---|---|---|---|
| 0.1 | 0.92 ms | 6.59 | 3.23 |
| 0.5 | 2.60 ms | 2.33 | 3.23 |
| 0.9 | 4.28 ms | 1.42 | 3.23 |

**Wet spectrum** on a 41.2 Hz band-limited sawtooth (2.7 s, board default knobs; each band's share of the energy, dry → wet, in %):

| prototype | < 100 Hz | 100–400 | 400–1k | 1k–5k | > 5k |
|---|---|---|---|---|---|
| dry | 76.2 | 17.7 | 3.9 | 2.0 | 0.2 |
| board default | 8.7 | 54.2 | 23.8 | 12.3 | 1.0 |
| BBD loop + exp sweep | 11.4 | 54.4 | 22.5 | 11.4 | 0.4 |
| through-zero (mix 1) | 1.5 | 62.9 | 22.7 | 11.8 | 1.0 |
| negative regen -0.5 | 6.3 | 62.8 | 20.2 | 9.8 | 0.8 |

**Tests** that pass with the prototypes (`cargo test --lib flanger_research`): the board copy matches `effects::Flanger`; through-zero is silent at the zero point; Hermite and 6-point Lagrange have less error than linear at 1 kHz; the BBD path stays finite and bounded at 0.95 regen.

**CPU** (release build, 20 s of mono audio per prototype, `cargo test --release --lib flanger_research_cpu -- --ignored --nocapture`): see the results below.

| prototype | ms of CPU per second of audio |
|---|---|
| board copy (linear sweep, linear read) | 2.05 |
| Hermite read | 2.04 |
| through-zero (two taps, linear read) | 2.18 |
| BBD stages and loop | 4.86 (inflated: it recomputes the anti-alias coefficients every sample, which a real build would not do) |

The release build of the whole plugin is not measured here; these are the prototype's own per-sample costs on one core.

**Renders** for listening (not committed): `RENDER_DIR=<folder> cargo test --release --lib flanger_research_render -- --ignored` writes `00_dry_bass.wav` (four plucked notes, E1 to E2) and five flanger renders with the board's default knobs (min 0.5 ms, max 4.7 ms, 0.25 Hz, regen 0.5, mix 0.6): `01_board_flanger`, `02_bbd_exp_sweep_loop`, `03_through_zero_two_tap`, `04_negative_regen`, `05_hermite_instead_of_linear`. They were written to my scratchpad, not the repo; they need a listen on a real bass, DI and amped, at the low strings, before any of this is built (ADR 0004).

## Options

1. **Loop filter and saturation** (gap 1): a 4.5 kHz one-pole and a soft clip in the loop. No new parameter; it changes the sound of every session with regen above zero, which is the point, so it needs the listen above.
2. **Hermite interpolation** (gap 2): replaces `dsp::DelayLine::read` in the flanger. No new parameter. It makes the top end steadier and brighter at short delays (up to about 8 dB at 12 kHz at 1.3 ms, per the table), and it costs about the same. Old sessions sound slightly different.
3. **A log-time sweep** (gap 6): a new `flanger_sweep` choice of Linear or Log, with a new id. Its default must be Linear, so an old session, which has no value for it, sounds as it did.
4. **Through-zero** (gap 4): a new `flanger_through_zero` switch, default off, using the two-tap wet with the dry crossfade (the prototype). It adds no latency because the dry signal is not delayed. Its low end is the one that needs care (gap 4): the 150 Hz high-pass stays on the wet pair, and the design needs a listen at the low strings.
5. **Negative regen** (gap 5): a new `flanger_regen_invert` switch, default off. Extending the Regen knob's range instead would change the meaning of every saved regen value, so it stays a switch.
6. **Clock modelling** (gap 7): not recommended. The board's delay range is outside the range where a clock would change the sound.
7. **Clock noise and compander** (the BBD's hiss and its level-dependent tilt): not measured, not recommended for a bass. Hiss under a bass is noise a player hears as a fault.

## Recommendation

Build options 1 and 2 first: they fix the two measured faults (a sterile loop, and a dull top end that wobbles through the sweep), add no parameter, and cost about the same. Then build 3 and 4 as the two new choices, each with a new id and a default that keeps old sessions as they were. Option 5 is a small extra, and can wait for the listen. None of them adds latency, none changes an existing parameter id or its meaning, and each stays under `#[cfg(test)]` until it passes a listen on a real bass.

## Consequences

- **Parameter ids:** unchanged. Three new parameters would be added beside `flanger_*` (`flanger_sweep`, `flanger_through_zero`, `flanger_regen_invert`), with the defaults above, plus a `param_defaults_match_the_engine_defaults` entry for each (AGENTS.md).
- **Latency:** none. Every option reads past samples only; the through-zero reference is a past tap, and the dry path is not delayed.
- **CPU:** the loop filter and the soft clip are a few operations per sample; Hermite is about the cost of the linear read. The prototypes allocate nothing in their per-sample path, but the BBD prototype makes a new filter's coefficients every sample, which the real build would not do.
- **Bass:** every option keeps the 150 Hz guard on the wet signal. Through-zero is the one that removes the most low end (gap 4); it stays off by default.
- **Not decided here:** whether Hermite should change old sessions' sound, which is a call for the user (option 2). The default of a new switch is set so old sessions don't change, not because the new sound is worse.

## What was built

Accepted and built into the flanger (`src/effects.rs`), as the user asked for the researched sound to become the default:

- **Option 1 (loop filter and saturation):** the regen loop goes through a 4.5 kHz one-pole and a `tanh` soft clip (`FLANGER_LOOP_LP_HZ`). This is on for every session with regen above zero. Built loop-only: the prototype's BBD sample-and-hold, anti-alias and reconstruction filter were not built (gap 7).
- **Option 2 (Hermite interpolation):** the flanger's tap and the through-zero reference use `DelayLine::read_hermite` (new, in `src/dsp.rs`). `DelayLine::read` is unchanged for the other pedals.
- **Option 3 (log-time sweep):** new `flanger_sweep` (a switch, LIN or LOG). Default off, which is the linear sweep old sessions had.
- **Option 4 (through-zero):** new `flanger_through_zero`. Default off. When on: the swept tap against a fixed tap at the middle of the sweep, with the 150 Hz high-pass on the wet pair, and the output is `(1 - mix) × dry + mix × wet`.
- **Option 5 (negative regen):** new `flanger_regen_invert`. Default off.
- **Not built:** options 6 (clock modelling) and 7 (clock noise and compander), which the ADR says not to build.

The new switches are in `Settings`, `FlangerParams` (the flanger's nested group, with the ids above, beside the old `flanger_*` ids), the editor (footer switches LIN/LOG, NO THRU/THRU 0, REGEN +/-) and `param_defaults_match_the_engine_defaults`. Old sessions load with the new switches off; their sound changes only through Hermite and the loop filter, which is what the user chose.

Still to check: the listen on a real bass (ADR 0004), especially the through-zero low end at the low strings, which the tests only check at 40 Hz.

## Sources

- Raffel & Smith, *Practical Modeling of Bucket-Brigade Device Circuits*, DAFx 2010: https://dafx.de/paper-archive/details/JhVfAOFXD1lAtctkMTUODg
- Mačák, *Simulation of Analog Flanger Effect Using BBD Circuit*, DAFx 2016: https://dafx.de/paper-archive/details/nVqNstXotIgbz1cjWBgj8g
- Holters & Parker, *A Combined Model for a Bucket Brigade Device and its Input and Output Filters*, DAFx: https://dafx.de/paper-archive/details/KbFTgvcTMmHQ2bHZvOUekw
- Dattorro, *Effect Design, Part 2: Delay-Line Modulation and Chorus*, JAES 1997: https://ccrma.stanford.edu/%7Edattorro/EffectDesignPart2.pdf (read as a secondary summary only)
- Electric Druid, MN3207 1024-stage delay line: https://electricdruid.net/product/mn3207-1024-stage-delay-line/
- Electric Druid, Flangelicious: https://electricdruid.net/flangelicious-a-super-dooper-flanger
- DIY Stompboxes forum, EM3207 (clock and bias): https://www.diystompboxes.com/smfforum/index.php?msg=803956
- DIY Stompboxes forum, clock range: https://www.diystompboxes.com/smfforum/index.php?msg=926619
- DIY Stompboxes forum, BBD gain at high clock: https://www.diystompboxes.com/smfforum/index.php?msg=923378
- Sound On Sound, vintage flanging: https://www.soundonsound.com/sound-advice/vintage-flanging
- Sound On Sound, negative flanging: https://www.soundonsound.com/node/4904778
- Sound On Sound, tape flanging: https://www.soundonsound.com/node/4934612
- Sweetwater InSync, through-zero flanging: https://www.sweetwater.com/insync/through-zero-flanging/

Not read in full, and so to check before building on them: the Raffel & Smith, Mačák and Holters & Parker papers (their numerical results), and the MN3207 datasheet (the 1024-stage and clock figures, and whether the anti-alias filter is clock-dependent in the chip itself).
