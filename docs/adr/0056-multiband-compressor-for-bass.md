---
status: accepted
---

# Multiband compressor for bass: crossover, controls and detection

The compressor is one band (ADR 0011, ADR 0026): a bass note's low fundamental and a slap's top click drive the same gain reduction, so a slap pumps the lows. This ADR asks whether a multiband compressor fixes that without adding latency, and what its controls should be. It is research only. The prototype is test-only (`src/multiband_research.rs`); the plugin's code and sound don't change. Measured with `cargo test --lib multiband_research -- --nocapture`.

## What was built

The two-band layout (option B) is built as the Multiband pedal, number 23 (`Pedal::Multiband`), beside the compressor, which is unchanged. Its code is in `src/multiband.rs`, and the prototype `src/multiband_research.rs` is removed. Its checks moved into that module's tests: the flat two-band crossover, the zero-amount and off bypasses, the steady lows through a slap, the balance, and no NaNs at the extremes.

- **Crossover:** the Split's fourth-order Linkwitz-Riley filter at 150 Hz (`MB_CROSSOVER_HZ`), two bands, zero latency, flat at unity. Three bands were not built.
- **Detection:** one detector per band, each a 20 ms mean square with the compressor's calibration (`COMP_RMS_CAL_DB`). Each band's gain reduction has the compressor's two-stage release, with fixed times: a 5 ms attack, a 50 ms fast stage and a 400 ms build into a 200 ms slow stage. These are not the compressor's Attack and Release knobs.
- **Comp** (`multiband_amount`, 0 to 24 dB, default 6): how far over the fixed threshold the bass goes, added to both bands' detector levels. At 0 the pedal is a bit-exact bypass, whatever the footswitch says.
- **Balance** (`multiband_balance`, -1 to 1, default 0): the low band's threshold moves 3 dB up and the high band's 3 dB down at 1, the other way at -1. So the spread is up to 6 dB.
- **Blend** (`multiband_blend`, default 100 %) and **Output** (`multiband_output`, default 6 dB) work as the compressor's do. The ratio is fixed at 4:1.
- **Meter:** each band's applied gain reduction is read back (`multiband_reduction_db`), so the display matches what the listener hears.
- **Saved identities:** the pedal is number 23, and its parameters are the new nested group `multiband_*`. Number 22 is held by a placeholder, `Pedal::Reserved22`, for the DI preamp (ADR 0055), which takes it when it lands. It's never offered in a slot, like the Tuner.

**Still open:** the crossover dip with unequal gains, and whether the slap pump is audible on a real bass. Both need listening, not the tests. The release-mode timings were not recorded.

## Findings

### Crossovers (measured)

Each layout is built from fourth-order Linkwitz-Riley (LR4) crossovers, the same family as today's Split (ADR 0046). The three-band layouts split at 150 Hz and 1.5 kHz.

| Layout | Biquads per channel | Sum ripple, 25 Hz to 4 kHz | Group delay at 41, 82, 150, 500, 1500 Hz (ms) |
|---|---|---|---|
| Two bands at 150 Hz (today's Split shape) | 4 | 0.000 dB | 3.21, 3.58, 3.00, 0.29, 0.03 |
| Three bands, naive (low band not phase-corrected) | 10 | 0.114 dB | 3.22, 3.70, 3.45, 0.63, 0.33 |
| **Three bands, corrected** (low band through the upper crossover's allpass) | 11 | **0.000 dB** | 3.51, 3.88, 3.30, 0.62, 0.33 |

- **The LR4 sum is an allpass.** Low plus high at one crossover has flat magnitude; only the phase moves. The group delays are a few milliseconds at bass, a time shift, not smear.
- **The naive three-band sum is nearly flat, but its phase is not.** Low plus the high branch's sum misses the allpass by 0.11 dB of ripple, and its phase differs from the other bands'. The corrected layout passes the low band through one extra biquad (the LR4 allpass at 1.5 kHz, which equals the sum of that crossover's lowpass and highpass). That is the cheapest way to make the three bands add up flat, so the corrected layout is the one to build if three bands are chosen.
- **Latency is zero in all layouts.** The filters have no lookahead. The group delays above are frequency-dependent time shifts that the host doesn't see.
- **Crossover points.** 150 Hz keeps the low E and B fundamentals (41 and 62 Hz) and their first harmonics in one band, so the lows never see the detector of the top. 1.5 kHz sits above the bass's body and below the pick and slap click (2 to 4 kHz), which is the energy that makes the top "breathe". Both points are inside the Split's range (50 to 400 Hz for the low point). The high point is new and needs its own range if built.
- **Not measured:** how the crossover sum behaves when the bands are compressed by different amounts. The sum above is at unity. Different gains per band can leave a dip at a crossover; that is the main open risk and needs a measurement before any build (see Questions).

### Detection: linked or separate (measured, three bands, same signal)

Signal: a steady E1 (41.2 Hz, three harmonics) with a 3 kHz slap burst (30 ms decay) every 500 ms from 1 s on. Each band's detector is the compressor's 20 ms RMS (ADR 0026); the reduction is smoothed in dB (5 ms attack, 200 ms release) and the curve is the plugin's `comp_gain_db` at 4:1 with the plugin's input gain and RMS calibration.

| Detection | Low GR p2p (dB) | Low GR mean (dB) | High GR p2p (dB) | High GR mean (dB) |
|---|---|---|---|---|
| Linked (one detector on the full signal) | 5.35 | -11.08 | 5.35 | -11.08 |
| **Separate (one detector per band)** | **0.15** | **-8.38** | **11.58** | **-6.59** |

- **Linked moves the lows with the slap.** With one detector, every slap drives the low band's reduction, so the lows swing by 5.35 dB and sit 2.7 dB deeper on average. That is the pumping the ADR is about.
- **Separate keeps the lows steady** (0.15 dB, which is the 20 ms window's ripple on a held note, as in ADR 0026) while the top breathes (11.6 dB).
- **The steady low is also less squashed** (mean -8.4 dB against -11.1), so it keeps more body through a slap.

### Cost

- **Filters:** 4 biquads per channel for two bands, 11 for three bands corrected. Multiplies and adds per sample per channel: 20 and 16 for two bands, 55 and 44 for three.
- **Detectors and gain computers:** one per band. Each is a one-pole and a curve evaluation per sample, so the three-band compressor costs about three single compressors.
- **Timing (debug build, best of three, 10 s of audio):** two bands 149 ms (linked) and 144 ms (separate); three bands corrected 219 ms and 234 ms. The debug ratio is about 1.5 times the two-band cost. These are not release timings: a release run of the same test is the figure to use, and it was not run in this pass. The cost is small either way at 48 kHz.
- **Latency:** zero for every layout (see above). Only the NAM pedal reports latency, so this adds none to the host.

## Options compared

- **A. Keep one band (today).** No change to sound or CPU. The slap pumps the lows (the linked case above), and nothing in the controls can stop it.
- **B. Two bands at 150 Hz, separate detection (recommended for the first build).** Reuses the Split's LR4 crossover (4 biquads, flat, no new filter design). The lows keep their steady reduction; the top band takes the slap. Its Balance control can move the split of the reduction between the two bands. Cost is roughly two single compressors.
- **C. Three bands, 150 Hz and 1.5 kHz, corrected, separate detection.** Adds a lower-mid band, where the slap's thump and the muddy "boom" sit. Costs 11 biquads and three detectors, and needs a new crossover range. The measurements don't show a gain for the slap that B doesn't have; the extra band is a tone choice. Defer until B is heard on a real bass.
- **D. Per-band controls (threshold, ratio, attack, release, output for each band).** Fifteen or more knobs on a stompbox of this size, most of them rarely useful on bass. Rejected for the first build.
- **E. Linked detection only.** Simplest, and the measurements show it moves the lows with the slap. Rejected as the default; a Link control (0 to 100 %, blending the two detectors) could be offered later.

## Recommended design

1. **Two bands at 150 Hz** with the LR4 crossover (the Split's filter, reused), zero latency and a flat sum at unity. Three bands are deferred (option C).
2. **Separate detection per band**, each with the compressor's 20 ms RMS and the two-stage release (ADR 0026) on its own detector, so the lows stay steady and the top breathes. A later Link control can blend in linked detection (option E).
3. **Macro controls, not per-band controls:**
   - **Comp:** one amount that moves both bands' threshold together, with the ratio fixed to the compressor's (ADR 0011). Zero is bit-exact bypass, like every pedal (ADR 0003).
   - **Lows/Highs:** a balance that shifts the threshold of one band against the other (for example up to ±6 dB), so the player decides how much the top is squashed against the lows without a second set of knobs.
   - **Blend and Output** stay as the single compressor has them (ADR 0026).
4. **Keep the bass rules.** The low band's crossover and detector keep the low E's fundamental at 41 Hz in the lows; the low band never sees the top's transients (the detector is separate), and the 25 Hz track rule applies.
5. **Keep the meter rule (ADR 0026).** The meter reads the applied gain of each band, not the detector level, so the display matches what the listener hears. The display can show two readouts (lows and highs).

## Questions to settle before a build

- **Crossover dip with unequal gains.** Measure the sum of the two bands with different reductions (for example low -2 dB, high -9 dB) in the crossover region. If there is a dip, decide whether to accept it or to match the two bands' reductions near 150 Hz.
- **Is the slap an audible pump?** Listen on a real bass, DI and amped, with the linked and separate versions. The tests check numbers, not taste (AGENTS.md).
- **Release-mode timings.** Run the CPU test with `--release` and record the figures in this ADR before the build.
- **Three bands later?** Only if the lower-mid band is wanted in listening tests.

## Sources and method

- Crossover and sum: the prototype's own f64 biquads (RBJ cookbook, Butterworth Q) in `src/multiband_research.rs`, with the responses computed on the complex unit circle and group delay as the phase derivative.
- Compressor: the plugin's `comp_gain_db` and `COMP_RMS_CAL_DB` (`src/pedals.rs`), the 20 ms RMS of ADR 0026, a 5 ms attack and 200 ms release in dB, ratio 4:1, input +6 dB. The release is one stage in the prototype; the two-stage release (ADR 0026) was not added to the three-band runs.
- Signals are synthetic (a harmonic E1 stack and a decaying 3 kHz burst), mono, 48 kHz, 5 s. They show the detector behaviour; they don't show how it sounds.
