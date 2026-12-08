---
status: proposed
---

# Analogue phaser character for bass

## Context

`effects::Phaser` (ADR 0018) is four ideal first-order all-pass stages, swept by a sine LFO, with Rate, Depth, Res and Mix, above a 120 Hz Linkwitz-Riley split. ADR 0025 listed nonlinear phaser stages as a follow-up and pointed at `open-phaser`. That pointer is wrong: `open-phaser` has no nonlinear model (its `src/phaser.rs` is ideal TPT all-passes like ours). The sources below are the ones to build from.

## What the classics do (sources)

- **MXR Phase 90 (1974 "script" and later "block").** Four JFET-controlled phase-shifting stages, each an RC all-pass whose resistance is the JFET's channel resistance, set by a common gate voltage from the LFO. The JFET is a voltage-controlled resistor, not an amplifier, and its pinch-off sits around -1 to -5 V. The "block" version adds a feedback resistor (R15) around the cascade that gives the resonance; the script version (1974) has none. The LFO is analytic, close to a triangle with slightly curved edges. Source: Eichas, Fink, Holters, Zölzer, *Physical Modeling of the MXR Phase 90*, DAFx-14 (the paper gives the JFET conduction equations, the four-stage notch count and the feedback path). Giampiccolo et al., *Wave Digital Model of the MXR Phase 90 Based on a Time-Varying Resistor Approximation of JFET Elements*, DAFx-24, models the same circuit with the JFETs as time-varying resistors and a triangular LFO (2 Hz, 65% duty in their test).
- **Uni-Vibe.** Four phase stages whose resistances are photocells (LDRs) lit by one incandescent lamp that the LFO drives, so the sweep is slow, lagged and non-sinusoidal (speed 0 to about 7.6 Hz). Each stage has different components, so the stages are unequal. Stage 1 is not driven by the Darlington buffer the others use. The emitter-follower pairs clip asymmetrically, modelled by a biased tanh, so the sound gets even and odd harmonics. A block capacitor makes each stage a high shelf rather than a unity all-pass, which affects the low end. Source: Darabundit, Wedelich, Bischoff, *Digital Grey Box Model of the Uni-Vibe*, DAFx-19 (Table 1 gives per-stage capacitances of 15 nF, 220 nF, 470 pF and 4.7 nF, and LDR spreads of 2.6 to 4.2 MΩ at the minimum).
- **OTA and JFET stages in general.** Huovilainen, *Enhanced Digital Models for Analog Modulation Effects*, DAFx-05. An OTA all-pass has a tanh transconductance, so its distortion is symmetric; a JFET stage has a quadratic-ish drain-current law, which is asymmetric. Its advice: oversample two to four times when the stages are nonlinear, and the symmetric distortion lowers the gain and so the centre frequency, which needs correcting.
- **Small Stone (OTA, Color switch).** Not verified. The schematic analysis I could find was not readable; I have no measured source for what Color does, so I don't rely on it here.
- **Bass phasers** (Aguilar Grape Phaser, Pigtronix Bass Envelope Phaser, EBS DPhaser, MXR Deep Phase). Reviews say the good ones keep the body of the bass, and the EBS puts a low-frequency bypass in its design. No review measures notch placement against the fundamental.

## Measured (test-only prototypes, `src/phaser_research.rs`)

The prototypes keep the plugin's split and mix law. Stages are the plugin's TPT all-passes plus three knobs: unequal corner spacing, a tanh nonlinearity inside each stage (symmetric, or with a bias for the asymmetric JFET/Uni-Vibe-style case), and a saturating feedback path. Feedback is one sample late in these prototypes, so only the feedback test uses it.

- **Validation.** The linear prototype reproduces the plugin's notches at LFO 0.5 to within 0.01%: 187.60 Hz and 1049.5 Hz.
- **Notches** (Hz, at mix 100%, LFO 0 / 0.5 / 1; from `research_report_notches_low_end_and_harmonics`):
  - 4 stages: 361 / 188, 1050 / 527, 3044.
  - 6 stages: 154, 557 / 136, 439, 1619 / 341, 1279, 4614.
  - 8 stages: 225, 757 / 293, 657, 2185 / 255, 854, 1912, 6088.
  - 12 stages: 196, 360, 1140 / 182, 337, 570, 1050, 3271 / 176, 527, 984, 1660, 3044.
  - Notches fall in the crossover-protected region. At LFO 0 the lowest 4-stage notch is 0.41 × 150 Hz = 62 Hz, below the split, so it never appears. The first audible notch is at 2.41 × corner, 361 Hz.
- **Low end** (gain at 41.2 Hz and 82.4 Hz): within ±0.1 dB for 4 stages at every LFO value, and the same for every variant. The low-end protection holds.
- **Nonlinearity at bass levels** (H2 and H3 relative to the fundamental, 165 Hz input, LFO 0.5; the H2 floor of about -46 dBc is window leakage, seen in the linear variants too):
  - Symmetric drive 2: H2 under the floor, H3 -47 dBc at -12 dBFS and -63 dBc at -20 dBFS.
  - Asymmetric drive 2, bias 0.1: H2 -25 dBc at -12 dBFS and -32 dBc at -20 dBFS; H3 -47 and -64 dBc.
  - At drive 4 (not recommended) the asymmetric H2 reached -10 dBc, too strong for a bass.
  - The nonlinearity moves the notches by about 0.5% to 3% (the top notch at 3044 → 3027 Hz for the symmetric variant).
- **Crossover ripple.** This is the clearest gap. With mix at 100%, the wet path has no lows, so near 120 Hz the phase-shifted highs add to the untouched lows. Gain from 90 to 160 Hz at LFO 0.5 dips to -8.8 dB, against -1.5 to 0 dB at LFO 0. That hole is a comb-like colouring of the crossover, and it is audible on a real bass.
- **Feedback saturation** (feedback 0.9, peak gain on the grid): linear 14.6 dB, saturated (tanh with drive 2) 8.3 dB. The saturated loop tames the resonance without touching the notches.
- **Unequal spacing** (corners × 0.8, 0.95, 1.05, 1.25): notches move less than 2% in the middle of the sweep and spread a little at the ends. A small effect; it does not sound like a Uni-Vibe on its own.

CPU: release-build numbers are pending (a background run was started). Debug timings (per 10 s of audio, 4 stages 99 ms, 12 stages 167 ms, symmetric 4-stage 126 ms) show the cost scales with stage count and roughly +25% for the nonlinearity; they are not final.

Listening: the renders are in `phaser-renders` in the session scratchpad (00 dry, 01 plugin now, 02 to 05 prototypes). They use a synthetic bass phrase. Nothing here has been heard on a real bass, which the project's rules require before a sound change is accepted.

## Options

1. **Keep the plugin as it is.** No risk, but the sweep stays sterile and the crossover hole stays.
2. **Nonlinear stages (JFET-style, mild).** Symmetric or biased tanh per stage, drive about 2, bias about 0.1. Adds the classic grit at bass levels, moves the notches little. Costs one tanh per stage. Needs 2x oversampling for the nonlinear stages, which is latency unless done with a zero-latency method; that conflicts with the no-latency rule, so the recommendation below does not oversample.
3. **Character switch (Phase 90 / Uni-Vibe style).** Stage count 4 (script) or 6 (block) or a "stages" choice, plus unequal spacing. Adds parameters, which the rules allow beside the old ones.
4. **Saturated feedback.** Tames the resonance peak. Needs a loop that is solved without delay, which the plugin already does for linear feedback; the saturated version needs a fixed-point or approximation step and is not measured with zero delay yet.
5. **Crossover fix.** Remove the hole at 120 Hz: either phase-match the lows to the chain's all-pass (so both paths add flat) or move the wet path's split so the lows are part of the sweep. Measured as the largest correction in the list.

## Decision

Recommended, to be built once approved:

- **Fix the crossover hole first (option 5).** It is a defect, not a voicing choice: a 9 dB hole at mid-sweep on every bass note near 120 Hz.
- **Add a Character control** that chooses between the current ideal stages and a mild JFET-style stage (symmetric drive 2, bias 0.1). Default to the current sound so saved sessions do not change.
- **Keep** the four-stage count as the default. Offer 6 as the "block" character only after a real-bass listen.
- **Skip** oversampling and skip the Uni-Vibe unequal stages until they are heard on a bass.

Parameter ids stay. New parameters are added beside the old ones, under a new `phaser_` id, and `param_defaults_match_the_engine_defaults` must hold. No latency is added: the crossover change is a tuned filter, and the nonlinearity is per-sample.

## Consequences

- The prototypes stay under `#[cfg(test)]` in `src/phaser_research.rs` until the user approves a build. They are not wired into the plugin.
- Until a real-bass listen, the nonlinearity levels above are measured, not judged.
- Notch placement against bass fundamentals: the first audible notch sits at 2.4 × the corner, above the split, so the lowest bass notes are never cancelled by the phaser. Notes in the 150 to 400 Hz range can be cancelled as a notch sweeps through them. That is inherent to a sweep and is shown in the table, not fixed here.
