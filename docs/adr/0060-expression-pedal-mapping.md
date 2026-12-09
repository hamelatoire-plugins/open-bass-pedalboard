---
status: accepted
---

# Expression pedal mapping: one calibrated source, targeted per pedal

This records a research pass on what an expression pedal should control in the board, how one pedal reaches several effects, how a stepped control is smoothed so it doesn't zipper, and how heel and toe calibration fits. The measurements come from a test-only prototype, `src/expression_research.rs`, registered in `src/lib.rs` under `#[cfg(test)]`. Nothing in the plugin changed. Run them with `cargo test --lib expression_research -- --nocapture`. This is a proposal: it isn't built on `main`. MIDI routing (ADR 0059) is being researched in parallel; this ADR assumes the expression value arrives as a normal host-automatable parameter and doesn't depend on how ADR 0059 gets there.

## Result in one paragraph

Use **one expression source** on the board: a single parameter from 0 to 1, calibrated by its own min, max, curve and invert, glided once by whichever target receives it, plus a **target** that says which pedal control it drives and that control's own min and max. Don't give each pedal its own expression automation. The shipped wah already glides its position internally with a 10 ms one-pole, so the sweep is already protected from the worst zipper; what a stepped control still costs is **lag**, and the prototype puts that at about the smoother's time constant times the sweep speed. A 7-bit CC (128 steps) covers the bass wah in about **30 cents per step**, which is audible as steps on a slow sweep; a 14-bit CC covers it in **0.23 cents**. Recommend the 14-bit path where the pedal and host send it, and state the 7-bit limit in the UI. The calibration (heel and toe) belongs to the sender: the plugin only sees the scaled value, so the plugin's job is min, max, curve and invert, not capture.

## What was measured

All figures are from `src/expression_research.rs`. The wah's frequency map is `wah_hz`, exponential in position, so a control step covers the same cents anywhere on the sweep. The bass range is 180 to 1 600 Hz (3.15 octaves, 3 782 cents); the guitar range is 350 to 2 200 Hz (2.65 octaves, 3 184 cents).

### Cents per control step

| Range | Steps | Cents per step |
|---|---|---|
| Bass | 128 (7-bit CC) | 29.78 |
| Bass | 1 024 (10-bit ADC) | 3.70 |
| Bass | 16 384 (14-bit CC) | 0.23 |
| Guitar | 128 | 25.06 |
| Guitar | 1 024 | 3.11 |
| Guitar | 16 384 | 0.19 |

The test asserts the spacing is constant across the sweep, at the middle and at both ends.

### Smoothing: zipper against lag

A 2-second sweep from 0 to 1 on the bass range, delivered as stepped control values. "Max cents/ms" is the largest jump between samples, a zipper measure. "Max dev" is the largest gap in cents from the ideal continuous sweep after the first 0.2 s. Most of that gap is lag, not quantisation.

| Smoother | Steps | Max cents/ms | Max dev (cents) |
|---|---|---|---|
| Raw (no smoother) | 128 | 1 429.6 | 29.8 |
| Wah one-pole 10 ms (shipped) | 128 | 3.8 | 37.6 |
| Linear 30 ms | 128 | 1.9 | 56.7 |
| Raw (no smoother) | 16 384 | 11.1 | 0.2 |
| Wah one-pole 10 ms (shipped) | 16 384 | 1.9 | 19.0 |
| Linear 30 ms | 16 384 | 1.9 | 56.7 |

Reading the table:

- **A raw step is a zipper.** A 7-bit step lands as a 30-cent jump in one sample (1 430 cents/ms). Either smoother removes that, by about 375 to 750 times.
- **The shipped one-pole already does the job.** At a steady sweep its lag is the time constant times the sweep speed: at 1.9 cents/ms and 10 ms it lags about 19 cents, which the 16 384-step row shows. So the 10 ms one-pole is the zipper fix and costs about 19 cents of lag on this sweep.
- **Linear 30 ms lags about three times as much.** Each control event restarts the ramp, so the sweep trails by about its full 30 ms length (about 57 cents here). It is also no smoother in zipper terms than the one-pole. Don't add it on top of the one-pole: the two lags add.
- **The 7-bit grid is the real limit.** Even with the best smoother, a 128-step control leaves a 30-cent staircase under the smoothed curve (the 128-step rows). The steps are below the audible threshold only when the sweep is slow; pitch-JND figures of about 5 cents are commonly quoted, but this prototype didn't measure hearing, so treat that as an assumption.

Settling to 95% of one jump: a 10 ms one-pole takes 30.0 ms (three time constants); a linear 30 ms ramp takes 28.5 ms. Both are a noticeable but usual expression lag.

### Heel and toe calibration

`calibrate(raw, heel, toe, curve)` maps a raw reading onto 0..1 between the two points, clamps outside them, and applies a power curve. It handles an inverted pedal (heel above toe) and a degenerate pair (heel equal to toe, which returns 0, not NaN). The tests cover the ends, the midpoint, clamping, the inverted case, and a curve of 2 giving 0.25 at the midpoint.

## Which parameter on each pedal

The plugin's own ranges come from `Settings` and the parameter definitions. For each candidate, "primary" means the best first target; "avoid" means it causes a problem.

| Pedal | Target | Range under the pedal | Verdict |
|---|---|---|---|
| Wah | Position | 0 to 1 (the existing position) | **Primary.** The classic expression target. Position is already glided internally. |
| Envelope filter | Sweep (its frequency, not its sensitivity) | Its own range, low to high | Good. Check the parameter's name and range when built. |
| Synth | Blend (dry/synth) | 0 to 1 | Good. A smooth crossfade; no zipper beyond the mix smoother. |
| Octaver | Sub level | 0 to 1 | Good. Sub level is a level, so lag is inaudible. |
| Reverb | Mix | 0 to 1 | Good. Keep the duck interaction in mind. |
| Delay | Feedback | 0 to a safe cap (for example 0.8) | Good, but cap it: a pedal at the toe must not run away. |
| Delay | Time | Its range | **Avoid.** A changing delay time shifts the repeats' pitch and smears them; that reads as tape wow, not expression. |
| Pitch shifter (future, research-pitch-shifter) | Whammy | 0 to +1 octave | Later. Needs a longer smoother and a pitch-glide check before it ships. |

The shipped wah's position `SmoothingStyle::None` (in `src/lib.rs`) is deliberate: the internal one-pole does the smoothing, so a second parameter smoother would only add lag.

## Options

**A. One global expression source with a target.** One parameter (0 to 1, after calibration), a target enum saved as variant ids that add at the end, and the target's own min and max. Pros: one control to learn and one calibration; a single smoother for every target; and new targets are cheap. Cons: the pedal's own knob is overridden while a target is set, so the editor needs to show that clearly.

**B. Per-pedal automation.** Each pedal's control gets its own host-automatable parameter and the user maps the host's expression to each one. Pros: no new concept; host automation already works. Cons: every mapping needs its own calibration, curve and smoother; the user repeats the setup per pedal; and a heel-and-toe change has to be applied to every mapping.

**C. Hybrid (recommended).** Option A's source and target, with each target still a normal host-automatable parameter, so the host's own lanes keep working. The source has one calibration set; each target's glide (the wah's own, or a 10 ms one-pole at the source) is applied once. The target chooses which pedal control it drives and that control's min and max.

The recommendation is **C**, built as a single source and a target enum, not per-pedal calibration.

## Smoothing recommendation

- Smooth **once**, at the point the value lands. For the wah, that is the wah's own 10 ms one-pole, which is the configuration measured above; the source adds no smoother of its own for that target, so the sweep isn't smoothed twice. The one-pole's lag at 1.9 cents/ms is about 19 cents, which is acceptable for an expression sweep.
- For targets that have no internal glide (sub level, blend, mix, feedback), the source applies the same 10 ms one-pole.
- Don't use the linear 30 ms smoother for expression. It lags about three times as much and buys no zipper protection over the one-pole.
- Targets that are levels (sub level, mix, blend, feedback) can use the same source smoother; their lag is inaudible.

## Heel and toe, and what the plugin sees

The pedal (or the host's mapping) turns the physical sweep into a 7-bit or 14-bit value, and the plugin receives only that scaled value. So:

- **The sender calibrates.** The pedal's own heel and toe calibration, or the host's MIDI mapping, makes the value run 0 at the heel and 127 (or 16 383) at the toe.
- **The plugin offers min, max, curve and invert.** It can narrow the value, bend it, or flip it for a pedal that sends the other way. These are cheap, saved in the session, and don't need the raw ADC.
- **Capturing a heel or toe inside the plugin needs MIDI learn**, which belongs to ADR 0059. Don't build a capture button here.

## Interaction with MIDI (ADR 0059)

This ADR assumes the expression value reaches the plugin as a normal parameter, whether from host automation, a MIDI CC mapped to it, or a 14-bit CC pair (CC 11 with CC 43 as the low byte, the common expression pair). The plugin's job is the source, the target, the calibration and the smoother; how the CC gets to the source is ADR 0059's. Nothing here depends on ADR 0059 being built first, but the target enum and the source parameter should be named so that a MIDI mapping can point at them.

## Trade-offs and risks

- **Knob override.** A targeted pedal's knob is overridden by the expression value between its min and max. The editor should show that (for example a marker on the knob) so the user doesn't wonder why a knob doesn't respond.
- **Saved identities.** The source and its target enum are new parameters, so they need new `#[id]`s and enum variant ids that only add at the end (AGENTS.md, saved identities). `param_defaults_match_the_engine_defaults` must cover them.
- **Sound.** The tests check the mapping and the lag, not how a sweep feels. Listen on a real bass to the 7-bit staircase and the 10 ms lag before shipping.
- **Lag versus steps.** A faster smoother reduces lag but lets more of the 7-bit staircase through; a slower one hides the steps but feels sluggish. The 10 ms one-pole is the compromise measured here.

## Recommendation

1. Build option C: one expression source (calibrated by min, max, curve and invert), a target enum that adds at the end, and each target's own min and max.
2. Smooth once: the wah keeps its existing 10 ms one-pole as the only glide for its position, and the other targets get a 10 ms one-pole at the source.
3. Start with the wah position, the envelope filter sweep, the synth blend, the octaver sub level, the reverb mix and the delay feedback (capped). Leave delay time out.
4. Treat 14-bit input as the target path; state the 7-bit limit in the docs.
5. Leave MIDI learn and any heel-and-toe capture to ADR 0059.
6. Before shipping, listen to the wah on a real bass with a 7-bit control and with a 14-bit one.

## What was built

Built as recommended (option C), in `src/expression.rs`; the prototype (`src/expression_research.rs`) is deleted and its tests moved there.

- **One source:** `ExpressionParams` (`expr_value`, `expr_target`, `expr_heel`, `expr_toe`, `expr_curve`, `expr_invert`). A learned MIDI CC (ADR 0059) replaces `expr_value`.
- **Calibration:** `calibrate` (heel, toe, curve, clamped, degenerate pair gives 0) and `shape` (adds invert).
- **Targets as data:** `expression::TARGETS` is a table of name, range, whether the control already glides, and a setter. Built: wah position (glides, so no source smoother), synth blend, octaver sub, reverb mix, delay feedback (capped at 0.8). The target index is saved as the parameter's value: add new targets at the end only. Pedals 22 to 25 are added by appending an entry.
- **Smoothing:** one 10 ms one-pole at the source, per block, for targets that don't glide.

Differences from the ADR: the envelope filter's sweep isn't a setting in the code (it has sensitivity), so it isn't a target yet. The per-target min and max are fixed in the table, not parameters. Delay time is not a target, as the ADR says.

Not verified: the sound, on a real bass, with a 7-bit and a 14-bit controller.

## Caveats

- The prototype measures the mapping, the zipper, and the lag, but not the sound. Whether 30-cent steps are audible on a bass wah is an assumption until someone listens.
- The per-pedal targets come from the current parameter ranges as read in `src/lib.rs` and `src/effects.rs`; the envelope filter's sweep parameter was not checked in code and needs confirming when built.
- The one-pole lag is the time constant times the sweep speed, which holds for a steady sweep; a fast sweep lags more, and the prototype's 2-second sweep is a middle case.
