---
status: accepted
---

# A bass chorus with bucket-brigade sampling, a low end kept dry, and stereo spread

The chorus (ADR 0017, ADR 0025) is a modulated delay at 14 ms, with the wet copy high-passed at the Low Filter corner (190 Hz by default) and rolled off at 6.5 kHz. This ADR measures it through the real `Board`, prototypes the options a bass chorus pedal is judged on, and recommends what to build next. Nothing in the plugin changes: the prototypes are test-only in `src/chorus_research.rs`, registered as `#[cfg(test)] mod chorus_research;`, and the measurements below come from `cargo test --lib chorus_research -- --nocapture` (release timing: `--release ... -- --ignored`).

The numbers are about the design. They say how each option behaves and what it costs, not how it sounds on a bass. The targets are design values, not a fitted model of a measured chorus, so they need a listen and a measured sweep before any of this is built (AGENTS.md, ADR 0004).

## What the measurements say about the current chorus

Measured with 40 ms windows, steady state after one second, at mix 1, rate 0.8 Hz, depth 0.5 (3 ms), Low Filter 0.3 (190.4 Hz). "Ripple" is the range of the output level across the LFO sweep, in dB; "lowest" is the smallest level in that range.

- **Tone:** the wet copy at 10 kHz sits 10.8 dB below 500 Hz.
- **Low end:** the output at 40 Hz ripples by 0.3 dB and at 110 Hz by 4.9 dB (lowest -2.6 dB). Low end is kept dry as intended. Its 190 Hz corner, a 2nd-order filter, still lets some wet through at 110 Hz.
- **Mid-band comb:** the mono sum (L+R)/2 at 1 kHz ripples by 12.7 dB. The dry and the 14 ms wet add and cancel as the delay moves. This is inherent to any additive chorus and is the price of the sound, not a bug.
- **Stereo:** the side signal (L minus R) at 1 kHz is -4.2 dB and at 60 Hz -28.0 dB, so the lows are already mono.
- **Level:** wet gain at 500 Hz is the same at 0.05 and 0.3 amplitude (0.00 dB difference). The plugin's chorus is linear.
- **Noise:** silence in, silence out. There is no hiss, no clock noise and no companding.
- **Latency:** zero, and the 14 ms delay is part of the sound, not reported latency.

## Options measured

Each option changes one thing from A, the bucket-brigade sampling, so the effects can be read separately. All are in `src/chorus_research.rs`.

- **A, bucket-brigade sampling:** the delay is 512 buckets of a clock that moves with the LFO (a 1024-stage chip on two clock phases; 36.6 kHz clock at 14 ms). The input is anti-aliased at 9 kHz, sampled and held, then reconstructed at 7 kHz. The delay is the chip's clock, so the sample rate moves with the sweep.
- **B, A plus a compander:** a 2:1 compression in dB before the brigade and the matching expansion after, with the expander's envelope taken before reconstruction (as a companding chip does). Attack 2 ms, release 30 ms.
- **C, B plus hiss at -90 dBFS:** a white noise floor after the brigade.
- **D, A with a 4th-order low cut:** the Low Filter corner as two cascaded 2nd-order stages at 190 Hz.
- **E, A with a mono low band:** the wet's low band below 190 Hz (4th order) summed to mono and added to both channels, so the chorus keeps its lows but without stereo.
- **F, A with centre delays of 12 and 16 ms** on left and right, instead of 14 ms on both.
- **G, A with the LFO in antiphase** (left and right 180 degrees apart), instead of 90 degrees.

### Results

| Option | Tone 10k vs 500 Hz | 40 Hz ripple | 82 Hz ripple (lowest) | 110 Hz ripple | Mono 1 kHz ripple | Side 60 Hz | Silence noise |
|---|---|---|---|---|---|---|---|
| Plugin (Board) | -10.8 dB | 0.3 dB | 2.9 dB (-1.5) | 4.9 dB | 12.7 dB | -28.0 dB | none |
| Replicated baseline | -10.8 dB | 0.3 dB | 2.9 dB (-1.5) | 4.9 dB | 12.7 dB | -28.0 dB | none |
| A: BBD sampling | -11.1 dB | 0.3 dB | 2.8 dB (-1.5) | 4.9 dB | 12.4 dB | -28.0 dB | none |
| B: A + compander | -15.5 dB | 0.3 dB | 2.8 dB (-1.5) | 4.9 dB | 12.4 dB | -27.9 dB | none |
| C: B + hiss -90 dBFS | -15.5 dB | 0.3 dB | 2.8 dB (-1.5) | 4.9 dB | 12.4 dB | -27.9 dB | -90 dBFS |
| D: A + 4th-order low cut | -11.1 dB | 0.0 dB | 0.4 dB (-0.3) | 1.5 dB | 13.5 dB | -46.9 dB | none |
| E: A + mono low band | -11.1 dB | **10.5 dB** (-7.4) | **22.5 dB** (-17.8) | 10.8 dB | 13.5 dB | -46.9 dB | none |
| F: A + centres 12/16 ms | -11.2 dB | 0.3 dB | 2.4 dB (-1.2) | 4.7 dB | 11.9 dB | -28.8 dB | none |
| G: A + antiphase LFO | -11.1 dB | 0.1 dB | 0.3 dB (0.0) | 1.8 dB | 18.7 dB | -25.5 dB | none |

The level test is not in the table: every option gives 0.00 dB of difference between 0.05 and 0.3 amplitude at 500 Hz, so the compander is transparent on a steady tone. Its effect is level-dependent in the top end, not in the mid-band gain (see the notes below).

CPU, release build, 20 seconds of stereo audio, one chorus, single run on this machine (timing noise is roughly ±0.5 ms per second):

- Plugin (Board, chorus alone, with the other slots off): 3.88 ms of CPU per second of audio (0.39 % of one core).
- Replicated baseline (no Board): 2.46 ms (0.25 %).
- A: 2.74 ms (0.27 %).
- B: 3.60 ms (0.36 %).
- C: 3.40 ms (0.34 %).

Latency is zero for every option: the brigade delay is the sound, not a reported latency, and nothing is added on the dry path (ADR 0021).

## What the numbers mean

1. **The low cut is what keeps a bass chorus solid, and it works.** At 40 Hz the plugin's chorus moves the level by 0.3 dB. With the wet's low band mixed back as mono (E), it moves by 10.5 dB at 40 Hz and 22.5 dB at 82 Hz, because the 14 ms wet adds to the dry at a phase that changes across the sweep. The mono low band is the wrong approach for a bass chorus and should not be built. Any "low end in the chorus" option needs a much shorter delay below the corner, which is a different effect.
2. **A 4th-order low cut (D) is the cheapest real gain.** It removes almost all the wet below 110 Hz (ripple 1.5 dB at 110 Hz, against 4.9 dB), and it makes the lows fully mono (side at 60 Hz -46.9 dB, against -28.0 dB). The cost is a steeper slope in the upper bass, which the Low Filter's CUT and FLAT settings already cover.
3. **The bucket brigade (A) is close to the current tone.** Its top end is -11.1 dB at 10 kHz against the current -10.8 dB, so A keeps the tone and adds the brigade's character: a sample-and-hold stair and a clock that moves with the sweep. So on these measurements A's difference from the delay line is small: the stair's images are removed by the reconstruction filter, and the character that remains (the clock tracking the sweep, the sampling) is not captured by a steady-tone number. Whether it is audible is a listening question.
4. **The compander (B) deepens the top end when the level changes.** The expander sees the brigade's output before reconstruction, so its gain is set by the level at the brigade. On a steady tone the output is linear (0.00 dB), but the 10 kHz wet drops to -15.5 dB (4.7 dB more than A). That is the level-dependent top end a companding chorus has, and it is the part a listen must judge: whether it sounds like the hardware or like a dull chorus. It costs 31 % more CPU than A.
5. **Hiss (C) is cheap and is noise.** -90 dBFS is far below the bass, and it adds nothing measurable to the cost. Whether a bass player wants it at all is a taste question. It should be a control, not a default.
6. **Antiphase LFO (G) is a bad idea for a bass chorus.** It deepens the mid-band comb (mono 1 kHz ripple 18.7 dB, against 12.4 dB), so the chorus sounds thinner in mono and turns the lows the wrong way. Offsetting the centres (F) helps a little: the mono ripple drops to 11.9 dB and the side at 60 Hz to -28.8 dB. This is a small stereo gain at no cost, not a feature.
7. **Stereo:** the chorus's width comes from the 90 degree LFO phase and the mid-band comb. Centre offsets (F) move the side at 60 Hz from -28.0 to -28.8 dB and the mono ripple at 1 kHz from 12.4 to 11.9 dB, so they help mono compatibility slightly and widen very little (the side at 1 kHz moves 0.1 dB). Anything wider than F sounds the same as the comb in mono, so there is nothing more to gain from the measurements.

## Options considered and not chosen

- **Mono low band (E):** the comb in the bass is 10 to 22 dB. Rejected.
- **Antiphase LFO (G):** the thinnest mono sum of the set. Rejected.
- **Oversampling the brigade:** not needed. The brigade's own stair is removed by its reconstruction filter, and any linear-phase oversampler would add latency this board can't report (ADR 0025).
- **Clock feedthrough (the audible whine of a real BBD):** not modelled. Its frequency is above the audible band and it is removed by the reconstruction filter, so it only matters as a fixed whine, which needs a listen before it is added.

## Recommendation

Build, in this order, after a listen on a real bass:

1. **A 4th-order low cut on the wet (D)**, behind the Low Filter knob, keeping the same corner range (500 Hz at CUT to 20 Hz at FLAT). A new control with its own id, defaulting to the current 2nd order, keeps old sessions bit-identical (ADR 0010, ADR 0017). Changing the slope of the existing Low Filter would change old sessions' sound, so it is not done that way.
2. **The bucket-brigade sampling (A) as the chorus's delay**, replacing the delay line with the brigade model. Its cost is 11 % more CPU than the current chorus, with the same tone and latency. Build it only if a listen finds the brigade's character better than the delay line's.
3. **Centre offsets of 12 and 16 ms (F)** as the stereo default, at no cost.

Not recommended for now: the compander (B). It adds 31 % CPU to the brigade and a level-dependent top end, so it needs a listen before anyone builds it. Hiss (C) can wait for a control. The mono low band (E) and antiphase LFO (G) are rejected.

## Consequences

- No plugin code changes: `src/chorus_research.rs` is test-only, and the registration is `#[cfg(test)]` after `pub mod analogue;`.
- The tests are `replicated_baseline_matches_the_board` (the replicated baseline matches the Board to 4e-5), `chorus_research_measures_the_plugin_and_the_options`, `the_default_low_cut_is_about_190_hz`, `the_brigade_clock_sets_the_delay` and the ignored `cpu_of_each_chorus`.
- Any built option needs its tests in `pedals.rs`, a new id per control (the chorus's existing ids are kept), and `param_defaults_match_the_engine_defaults`.
- The numbers were measured on one machine in one run; the CPU figures are a rough guide.
- The next step is a listen on a real bass, DI and amped, at the low open strings, comparing the plugin's chorus against options A, B and D.

## What was built

Accepted and built on `next`, replacing the old chorus sound with no switch back (the old delay line and 2nd-order low cut are gone):

- **D, 4th-order low cut:** the Low Filter is now a 4th-order high-pass on the wet (two stages at the same corner, 500 Hz at Cut down to 20 Hz at flat). No new control: the slope is part of the Low Filter.
- **A, bucket-brigade delay:** `analogue::BucketBrigade` (512 buckets, anti-alias at 9 kHz, reconstruction at 7 kHz) replaces the chorus's delay line. Its clock sets the delay, and the ring is allocated once, so `process` still allocates nothing. The brigade's reconstruction filter replaces the old 6.5 kHz tone filter on the wet.
- **F, centre offsets:** the centres are 12 ms left and 16 ms right (`CHORUS_CENTRE_MS`), the LFO phase stays 90 degrees apart.
- **Not built:** the compander (B), hiss (C), the mono low band (E) and the antiphase LFO (G), as the ADR recommends.

No parameter was added or replaced, so there are no new ids or hidden parameters. Tests: `the_brigade_delays_each_channel_by_its_centre` and `the_brigade_delay_follows_the_clock` in `pedals.rs` (moved from the prototype's clock check and its measurements), with the existing chorus roll-off and low-filter tests still passing. The prototype `src/chorus_research.rs` and its `mod` line are removed. The measurements above were taken on the prototype before it was removed; a listen on a real bass is still the next step.
