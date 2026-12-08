---
status: accepted
---

# Split and Merge: crossover, phase and bi-amping for bass

ADR 0019 built the Split and Merge with a fourth-order Linkwitz-Riley crossover at 120 Hz, a flat sum, a phase flip on path B, and no latency except what the NAM pedal adds. This ADR asks whether that is the right split for a bass, measures it against the alternatives, and recommends one. It is research only: the prototypes are test-only (`src/split_research.rs`), and nothing in the plugin changes. Measured with `cargo test --lib split_research -- --nocapture`.

## Findings

### What today's split does (measured on the board)

| Measure | Result |
|---|---|
| Sum at 0 dB, 25 to 2000 Hz | ripple 0.005 dB (flat) |
| Group delay of the sum at 41, 120, 250 Hz | 4.14, 3.74, 1.01 ms |
| Latency with the split on, no NAM | 0 samples |
| B flipped, sum at 41 / 80 / 120 / 180 / 250 Hz | -0.2 / -3.5 / **-92.5** / -3.5 / -0.9 dB |
| Both mode, B flipped, 41 Hz | output 0 (the two half-level paths cancel completely) |

The crossover sum is flat in level and only shifts phase. The group delay is a few milliseconds at bass frequencies, which is a time shift, not smear.

**The phase flip is a notch in crossover mode.** At the crossover the two bands are equal and in phase, so flipping B cancels them at 120 Hz: -92 dB there, and -3.5 dB at 80 and 180 Hz. That is what the flip does, not a bug, but it is a deep dip in the middle of the bass and should be known. In **Both** mode the flip removes the signal entirely, since both paths carry the same thing at equal level.

### Bi-amping: clean lows, dirty highs

Measured with a 0.3 input at 41 Hz and the real Drive pedal (its defaults, including its own clean-bass blend), the THD of the output:

| Route | 41 Hz | 82 Hz | 220 Hz |
|---|---|---|---|
| Drive on the whole signal | 14.29 % | 12.18 % | 11.91 % |
| LR4 split, drive on A (lows) | 14.05 % | 9.23 % | 0.22 % |
| LR4 split, drive on B (highs) | **0.01 %** | **0.89 %** | 10.57 % |
| Both mode, drive on B (dry/wet) | 5.42 % | 4.46 % | 4.32 % |

So the crossover does what the bass player wants: with the drive on B, the 41 Hz fundamental stays clean (0.01 % against 14 % with the drive on the whole signal), and the highs take the distortion. A dry/wet blend (Both mode) puts the lows through the drive, and they come out at 5.4 % THD, roughly 500 times the crossover's figure. For bass, a crossover is the right split; the dry/wet blend is right only for effects that are meant to be full-band.

### The options

Each option is a split of the same signal at the same 120 Hz. The table is from the prototype's measurements; path B is the one that gets the drive.

| Option | Sum ripple | GD at 41 Hz | B at 41 Hz | THD at 41 Hz (drive on B) | THD at 220 Hz | Latency | Multiply-adds per sample, per channel |
|---|---|---|---|---|---|---|---|
| **LR4 (today)** | 0.005 dB | 4.14 ms | -37 dB | **0.00 %** | 12.18 % | 0 | 20 |
| LR2 (12 dB/oct) | **100 dB (null at 120 Hz)** | 2.37 ms | -20 dB | 0.04 % | 19.06 % | 0 | 10 |
| Subtractive, 2nd order (`b = x - a`) | exact (0 dB) | 0 | -6 dB | 2.34 % | 27.03 % | 0 | 6 |
| Subtractive, LR4 lows | exact | 0 | -0.4 dB | 9.77 % | 15.80 % | 0 | 11 |
| Linear-phase FIR, 255 taps | exact (delayed 127) | 2.65 ms | -34 dB | 0.00 % | 2.15 %* | **127 samples (2.6 ms)** | 256 |
| Both (dry/wet, half level) | exact | 0 | -6 dB | 2.57 % | 2.57 % | 0 | 2 |

\* The FIR's low THD at 220 Hz is not a cleaner split. Its transition band is about 1 kHz wide, so at 220 Hz its B path is only -7 dB and the drive sees a quieter signal. The band table below shows this.

Band gains (A/B, dB), from `split_research_band_gains`:

| Option | 41 Hz | 120 Hz | 180 Hz | 220 Hz | 300 Hz | 500 Hz |
|---|---|---|---|---|---|---|
| LR4 (today) | -0/-37 | -6/-6 | -16/-2 | -22/-1 | -32/-0 | -50/-0 |
| LR2 | -1/-20 | -6/-6 | -10/-3 | -13/-2 | -17/-1 | -25/-0 |
| Subtractive 2nd order | -0/-6 | -3/+2 | -8/+2 | -11/+2 | -16/+1 | -25/+0 |
| Linear-phase FIR 255 | -0/-34 | -2/-16 | -4/-9 | -5/-7 | -10/-3 | -34/-0 |

Reading the table:

- **LR2 is not a flat sum.** Its two bands are in opposite phase at the crossover, so they cancel there: a null of more than 100 dB at 120 Hz. Its group delay at 120 Hz is meaningless for the same reason. Rejected.
- **The subtractive split sums exactly** (worst error 3e-8, and no group delay on the sum). But its B path carries the lows: -6 dB at 41 Hz for the second-order version, which puts 2.3 % THD on the bass when the drive is on B, and -0.4 dB for the LR4 version, which gives 9.8 %. The subtraction trades the sum's exactness for a leaky crossover. Rejected for bass, though it is cheap (6 multiply-adds).
- **The linear-phase FIR sums exactly, to a delay of 127 samples** (worst error 1.5e-8). Its lows are clean (0.00 % THD at 41 Hz), but its 255 taps give a transition band about 1 kHz wide, so the bands overlap from 120 to 300 Hz. It costs 256 multiply-adds per sample per channel (about 13 times LR4) and adds 2.6 ms of latency, which the host must be told about and the other path must be delayed to match.

### Phase alignment when one path has latency

A 127-sample delay on path A (what any linear-phase effect there would add), merged with an undelayed path B, comb-filters the bass:

| Frequency | Unaligned | Aligned (B delayed by 127) |
|---|---|---|
| 41 Hz | +5.5 dB | +6.0 dB |
| 120 Hz | +0.7 dB | +6.0 dB |
| 189 Hz | **-68 dB** | +6.0 dB |
| 250 Hz | -0.3 dB | +6.0 dB |
| 567 Hz | **-59 dB** | +6.0 dB |

The first null is at 48000 / (2 × 127) = 189 Hz, and the nulls repeat at its odd multiples. Today the only latency is the NAM's, and `Board::join` already delays the other path to match it (ADR 0021), so this is handled. Any future latency on a path (a FIR crossover, or a linear-phase effect) must go through the same compensation, or the bass will notch. The mechanism exists; the test `split_research_latency_needs_alignment` locks in the comb so that a future change can't remove the compensation silently.

### Costs

- **CPU:** the LR4 split is 20 multiply-adds per channel per sample (four biquads), the subtractive 2nd-order is 6, and the FIR is 256. At 48 kHz stereo the FIR costs about 24.6 million multiply-adds per second against 1.9 million for LR4. These are counts, not timings; the tests run in debug, so I did not time them.
- **Latency:** the crossovers are zero-latency; only the FIR adds latency (127 samples, 2.6 ms). ADR 0019 chose zero latency for the split, and nothing in the research argues against that.

## Options considered

1. **Keep LR4 at 120 Hz (today).** Flat sum, clean lows (0.00 % THD at 41 Hz with the drive on B), zero latency, 20 multiply-adds. The sum's phase is a 4 ms shift, which matters only for transients that cross the split, and no test here shows that as a problem.
2. **LR2.** Rejected: the sum has a null at the crossover.
3. **Subtractive split.** Exact sum, but leaks the lows into the drive path. Rejected for bass.
4. **Linear-phase FIR.** Exact, and clean lows, but a wide transition, 2.6 ms of latency and 13 times the cost. Worth revisiting only if a player needs exact phase through the crossover (for example to keep a transient intact across a parallel split), and then with more taps (about 1000 for a 270 Hz transition) and the latency compensation above.
5. **Dry/wet (Both mode) instead of a crossover.** Dirties the lows (5.4 % THD on the board at 41 Hz against 0.01 % for the crossover). Keep it for full-band effects only; the crossover is the bass split.

## Recommendation

- **Keep the LR4 crossover at 120 Hz** as the split for bass. The measurements support ADR 0019's choices: the sum is flat, the lows stay clean, and no latency is added.
- **Document the flip in crossover mode as a notch** (-92 dB at 120 Hz, -3.5 dB at 80 and 180 Hz), and say so in the Merge's tooltip or help. Consider making the flip act only in Both mode, but only if players find the notch surprising on a real bass, which this research cannot settle.
- **Keep the latency compensation in `join`** for any future latency on a path, and extend the test that locks in the comb.
- **Do not build the FIR crossover now.** Record it as the option for exact phase, with about 1000 taps and latency compensation, if a player asks for it.
- **Listen before building.** The tests check the sums, nulls and distortion on sines; they do not say whether a 4 ms phase shift through the crossover is audible on a transient, or whether the 120 Hz split is right for every bass. A player with a real bass should check it.

## Consequences

- None for the plugin. This ADR only records the measurements and the recommendation. If accepted, the code stays as it is, and the notch and the compensation become documented constraints.
- If the FIR option is later built, its latency must be reported through `Board::latency` and the join must delay the other path, as ADR 0021 does for the NAM pedal.

## What was built

- The split stays the fourth-order Linkwitz-Riley crossover at 120 Hz. No FIR crossover was built, and no crossover, flat sum or latency changed.
- The Merge's FLIP switch tooltip (`src/editor.rs`) now says that with the crossover on, the flip makes a notch at the crossover, about 120 Hz, and thins the bass around it.
- `src/pedals.rs`: the latency test is now `a_latency_on_one_path_needs_the_other_delayed_to_match`. It checks the comb with the path A delay of 127 samples: nulls at 189 Hz and 567 Hz unaligned, and +6 dB at every tested frequency once the other path is delayed to match. The latency compensation in `join` is what it guards.
- The prototypes (`src/split_research.rs`, test-only) are deleted and their `mod` line removed. Their measurements are the record above; the code is in git history from before this change.
- Not done: a listening check on a real bass, as the Recommendation asks.
