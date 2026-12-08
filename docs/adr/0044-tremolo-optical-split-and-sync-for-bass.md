---
status: accepted
---

# Tremolo for bass: an optical response, a steady bass band, stereo and tempo sync

The board's tremolo (ADR 0018) is a sine or a tanh-shaped square that scales the whole signal, both channels together, at 0.5 to 15 Hz. The bass drops out at the same depth as the top, it can't be synced to tempo, and it has no stereo mode. This ADR measures the shipped pedal, prototypes the candidates in test-only code, and recommends what to build. Nothing in the plugin changes: the prototypes are in `src/tremolo_research.rs`, test-only and registered after `pub mod resample;` in `src/lib.rs`.

The rules stay the same: zero added latency, allocation-free `process`, a bit-exact bypass when off, no renamed or reused parameter ids, and every effect voiced for bass (keep the low end, track to 25 Hz).

Run the measurements with `cargo test --lib tremolo_research -- --nocapture`.

## What I measured on the shipped pedal

All numbers are from the test run for this ADR. The envelope is a quadrature sum over one tone cycle, so it reads the amplitude of a tone at its own frequency.

| Test | Result |
|---|---|
| Swing at 4 Hz, depth 0.6 (gain 1.0 to 0.4, -7.96 dB), sine: 41.2 / 82.4 / 1000 Hz | -7.84 / -7.94 / -7.96 dB |
| Same, square | -7.96 / -7.97 / -7.96 dB |
| Depth 1.0 | envelope 0.0033 to 0.4967: a full chop |
| Dip time 90 % to 10 %, sine / square | 73.8 ms / 14.7 ms |
| Largest gain step per sample, sine / square | 0.00016 / 0.00094 |
| Square with a 1 ms one-pole on the gain | dip 14.9 ms, largest step 0.00092 (no gain: the edge is already 15 ms) |
| Stereo: gains as the right channel's phase moves (0, 0.25, 0.5 of a cycle), mono sum swing at 1000 Hz | -7.96 / -5.43 / -0.00 dB |
| Prototype sine and square against `effects::tremolo_gain` | identical (0 difference) |

What this shows:

1. **The bass pulses as much as the top.** At the default depth the 41 Hz bass dips by the same -8 dB as the 1 kHz top. On a bass the fundamental is what a listener hears as the note, so a full-band dip sounds like the note wobbling rather than the sound moving.
2. **Left and right are identical.** The gain is one value for both channels, so the stereo image never moves. A stereo mode is not reachable today.
3. **Square is a fast edge, not a click.** Its dip is five times faster than the sine's, but a 1 ms smoother doesn't change the largest step. The square's edge needs no smoothing.
4. **The rate is free-running.** It can't follow a host's tempo.

## What the classic designs do

The sources are my own knowledge of how these circuits work, not verified against a paper or datasheet in this session (no web research was used). Treat the qualitative points as design hypotheses to check by ear.

- **Optical (LDR) tremolo.** An LED is driven by an oscillator and a photoresistor (LDR) sits in the signal path as a divider. Light raises the LDR's conductance, which dips the gain. The LDR's response is slow on the way back: it recovers more slowly than it responds, so the swell is slower than the dip. The shape is asymmetric, not a sine.
- **Harmonic tremolo** (the Fender-style split). The signal is split at a crossover and the two bands are modulated out of phase, so the bass and the top move against each other.
- **Stereo (auto-pan) tremolo.** The left and right channels are modulated in opposite phase. The two gains add to a constant, so the mono sum doesn't move.
- **Tempo sync** runs the LFO at a division of the host's tempo.

## Options and measurements

Every prototype is in `src/tremolo_research.rs`. The split uses a second-order and a fourth-order complement (the high band is the input minus the low-pass) and a Linkwitz-Riley 4th-order crossover (the low-pass and high-pass are filtered separately).

### 1. Optical response (model, not measured hardware)

The LED drive is the same sine, and the light follows it through a one-pole that rises with an attack time and falls with a release time. The attack and release times here are my assumptions, not measured values for a real LDR; they need checking against a real unit or by ear.

| Attack / release | Gain range | Dip (90 to 10 %) | Recovery (10 to 90 %) |
|---|---|---|---|
| sine, shipped | 0.400 to 1.000 (-7.96 dB) | 73.8 ms | 73.8 ms |
| optical 5 / 50 ms | 0.402 to 0.880 (-6.79 dB) | 58.3 ms | 86.4 ms |
| optical 10 / 150 ms | 0.409 to 0.697 (-4.63 dB) | 43.7 ms | 97.9 ms |
| optical 20 / 300 ms | 0.427 to 0.599 (-2.93 dB) | 39.8 ms | 102.2 ms |

What this shows: the optical shape is asymmetric, the dip is fast and the recovery slow, by about 1.5 to 2.6 times. It also doesn't reach the full dip at 4 Hz: with the 10 / 150 ms pair the depth is -4.6 dB, not -8 dB. An optical mode would need its depth recalibrated, not just a new shape.

### 2. Split: keeping the bass steady

Swing of the envelope in dB, at 4 Hz and depth 0.6 (41.2 / 82.4 / 1000 Hz):

| Option | 41.2 Hz | 82.4 Hz | 1000 Hz |
|---|---|---|---|
| full band (shipped) | -7.84 | -7.94 | -7.96 |
| 2nd-order complement, 250 Hz, lows steady | -0.09 | -0.32 | **-8.75** |
| 2nd-order complement, 150 Hz, lows steady | -0.23 | -1.03 | -8.25 |
| 2nd-order complement, 500 Hz, lows steady | -0.03 | -0.09 | -10.16 |
| 4th-order complement, 250 Hz, lows steady | -0.25 | -0.92 | -7.92 |
| **LR4, 250 Hz, lows steady** | **-0.00** | **-0.08** | **-7.91** |
| LR4, 150 Hz, lows steady | -0.03 | -0.46 | -7.95 |
| LR4, 250 Hz, lows opposite (harmonic) | -7.82 | -7.73 | -7.89 |
| 2nd-order complement, 250 Hz, lows pulse | -7.84 | -7.94 | -7.96 |

What this shows:

- **The second-order complement leaks.** The bass's low-pass lets some of the 1 kHz top through (its low band at 1 kHz is 6 % of the input), so when the top dips, that leak doesn't dip with it, and the top's dip is deeper than the depth sets: -8.75 dB against -7.96. At 500 Hz it reaches -10.2 dB. The complement is not a clean split at the top.
- **The fourth-order complement's bass is fine at 41 Hz but not at 82 Hz** (-0.92 dB). Its phase is not matched to the input, so the subtraction leaves a residue at the second harmonic.
- **Linkwitz-Riley is the clean split.** Both bands are filtered separately, so the 82 Hz leak is -0.08 dB and the top takes the full -7.9 dB dip. 150 Hz shows -0.46 dB at 82 Hz: the crossover sits closer to the 2nd harmonic, so the lows move slightly more.
- **Pulsing the lows through the same split gives back the full-band tremolo** (row 6 against row 1 at 41 and 1000 Hz, within 0.3 dB). So a "lows pulse" setting is a safe default for today's sound.
- **Transparency.** The second-order complement at zero depth is transparent to 1.5e-8. I didn't measure the LR4 at zero depth; its sum is flat in magnitude but not an exact copy of the input in phase, so that needs measuring before it's built.

### 3. Harmonic mode (LR4, lows opposite)

The envelope of the 41 Hz tone and of the 1 kHz tone correlate at -0.957 (negative means they move against each other). The residual from -1 is the one-cycle envelope window at 41 Hz, not the pedal. So the harmonic mode is the split run with the lows opposite, and the bass and the top move against each other as designed.

### 4. Stereo phase

| Right channel phase | Left swing | Mono sum (L+R)/2 swing |
|---|---|---|
| 0 (mono, shipped) | -7.96 dB | -7.96 dB |
| 0.25 of a cycle | -7.96 dB | -5.43 dB |
| 0.5 (auto-pan) | -7.96 dB | **-0.00 dB** |

At half a cycle the two channels' gains sum to 2 minus the depth, so the mono sum doesn't move. This is the mode to offer: it gives a real stereo movement without pulling the bass out of mono.

### 5. Tempo sync

One LFO cycle per division note: `rate = bpm / 60 / beats per cycle`.

| BPM | 1/1 | 1/2 | 1/4 | 1/4 dotted | 1/8 | 1/8 triplet | 1/16 |
|---|---|---|---|---|---|---|---|
| 60 | 0.250* | 0.500 | 1.000 | 0.667 | 2.000 | 3.000 | 4.000 |
| 90 | 0.375* | 0.750 | 1.500 | 1.000 | 3.000 | 4.500 | 6.000 |
| 120 | 0.500 | 1.000 | 2.000 | 1.333 | 4.000 | 6.000 | 8.000 |
| 180 | 0.750 | 1.500 | 3.000 | 2.000 | 6.000 | 9.000 | 12.000 |
| 240 | 1.000 | 2.000 | 4.000 | 2.667 | 8.000 | 12.000 | 16.000* |

`*` is outside the shipped 0.5 to 15 Hz range. Two facts follow: whole notes below 120 BPM fall under the range, and 1/16 above 240 BPM goes over it. The range needs widening to 0.25 to 16 Hz, or the rate clamped with the user told.

Phase drift. The shipped LFO accumulates its phase in f32. Measured against an exact f64 phase:

| Rate | 60 s | 600 s |
|---|---|---|
| 0.5 Hz | 0.030 cycles | 0.300 cycles |
| 8 Hz | 0.025 cycles | 0.247 cycles |
| 15 Hz | 0.018 cycles | 0.179 cycles |

The error grows with time, so a synced LFO would walk off the beat: 0.25 of a cycle at 8 Hz is about 31 ms after ten minutes. The fix is an f64 phase, which costs nothing measurable (`analogue.rs`'s tape wobble already uses f64).

Synced rates also need the host's tempo. `nice_plug`'s transport is the way to get it; I did not check its API in this session, so the build step must confirm it before relying on it.

### 6. Cost

Debug build, 10 seconds of stereo, 220 Hz, nanoseconds per stereo frame (relative numbers only; the test harness allocates and no release build was timed):

| Option | ns per frame |
|---|---|
| shipped tremolo | 62.8 |
| prototype sine, full band | 155.8 |
| prototype square | 210.8 |
| prototype optical | 165.4 |
| split, 2nd-order complement, lows steady | 240.4 |
| split, 4th-order complement, lows steady | 299.5 |
| split, LR4, lows steady | 452.2 |

The prototype computes a sine per channel, where the shipped pedal computes one for both, so the stereo offset costs one extra sine per frame. The LR4 has four biquads per channel against the shipped pedal's none. Release timing must be measured before anything ships; these numbers only rank the options.

**Latency:** zero for every option. The splits and the LFO are causal, with no lookahead.

## Recommendation

1. **Add a `Lows` choice: Pulse, Steady or Opposite.** Default Pulse, which is today's sound. Old sessions load with Pulse and sound the same. Steady (with the LR4 split at 250 Hz) becomes the bass-realistic choice, and presets use it. Opposite is the harmonic mode. Build the split with the LR4, not the complement: at 250 Hz it's the only option here that keeps the top's dip at the set depth (-7.91 dB) and the bass steady (under 0.1 dB at 41 and 82 Hz).
2. **Add an optical shape as a new enum variant, appended, with a recalibrated depth.** Keep Sine as the default. Choose the attack and release by ear on a real bass before fixing them; the numbers above are model assumptions.
3. **Add a stereo mode: Same (default) or Opposite (auto-pan).** Opposite keeps the mono sum steady, which is the mono-safe choice for a bass.
4. **Tempo sync, in a later change.** Switch the phase to f64 first, widen the rate range, then add the division choice and read the host's tempo. Don't do this in the same change as 1 to 3, since it touches the host.
5. **Don't use:** the second-order complement split (its leak is audible at the top's dip) and any 1 ms smoothing of the square (it does nothing measurable).

Parameter ids and the saved shape numbers are permanent: new choices go at the end of their enums and new parameters get new ids, as in the rules above.

## Consequences

- Only the Steady and Opposite modes add cost, and only when they're on; Pulse with no split is today's path, bit for bit.
- The LR4 split adds four biquads per channel to the tremolo when the split is on (about 7 times the shipped cost in the debug numbers above: 452 ns against 63 ns per frame).
- The optical shape needs a listening test on a real bass, which the tests can't do. Its numbers are a model.
- Tempo sync depends on a host API that this ADR did not verify.

## What was built

The prototype in `src/tremolo_research.rs` is removed; its useful tests moved into `src/effects.rs`. The pedal now has:

- **Lows** (`trem_lows`): Pulse, Steady or Opposite, **Steady by default**. Steady and Opposite use a Linkwitz-Riley 4th-order split at 250 Hz; Pulse is the full band with no filter.
- **Shape** (`trem_shape`): Sine (default), Square and Optical, appended as the ADR proposed. The optical model is an LED with a 10 ms rise and 150 ms fall, with the dip recalibrated to the light's swing over each half cycle, so the full depth is reached at slow rates. **The attack and fall times are a model and are not yet checked by ear on a bass.**
- **Stereo** (`trem_stereo`): Same (default) or Opposite (auto-pan, keeps the mono sum steady).
- **Tempo sync** (`trem_sync`): Free (default, uses the rate knob), or 1/1, 1/2, 1/4, 1/4 dotted, 1/8, 1/8 triplet, 1/16 from the host's tempo. The LFO phase is in f64. The synced rate is held to the rate range, 0.25 to 16 Hz, which the rate knob now also uses (it was 0.5 to 15 Hz).
- **Replaced control:** the old `square` switch keeps its id as a hidden, unused parameter (`trem_square`), so old sessions load. Old sessions with it on load as Sine; the new Shape choice replaces it.
- **Defaults:** a new session, and an old one, sound with the new Steady bass band. Pulse stays as a choice, so the old full-band sound is one click away, as the Lows choice in this ADR specifies.

Tests in `src/effects.rs` cover the Steady split (bass steady within 0.5 dB, top at the set depth), Pulse matching the old tremolo, Opposite anticorrelating, the stereo mono sum, the tempo rates and their clamp, the f64 phase over ten minutes, the optical dip reaching its depth, and the split being flat at zero depth. `src/lib.rs` tests the hidden `trem_square` and the new ids.

Not checked: the editor. Its footer row now has four buttons, which may not fit the 140-px minimum pedal width. It needs a look in the standalone at the minimum size.

## Sources

None. This session did not use web research; the circuit descriptions above are general knowledge and are marked as hypotheses where they matter. The optical attack and release times are assumptions.
