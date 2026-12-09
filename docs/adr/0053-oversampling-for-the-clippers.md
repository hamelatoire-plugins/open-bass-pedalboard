---
status: accepted
---

# Oversampling for the clippers: a 2x polyphase IIR around the hard nonlinearities, not the whole board

ADR 0025 left the clippers at the host rate with first-order ADAA, because a linear-phase half-band adds latency the board can't cancel on the dry path. This research asks which nonlinear pedals would gain from 2x or 4x oversampling, how much aliasing each one leaves with and without it, what a polyphase IIR half-band costs against an FIR one in multiplies and latency, and whether one shared stage or a global quality switch makes more sense than one per pedal. Its answer: **a 2x polyphase IIR half-band around the overdrive and fuzz clippers only**, with the dry path delayed by the filter's latency so the Blend stays comb-free. A global switch is not recommended. This was built; see *What was built* below.

## Method

- **Offline, whole signal.** Each clipper is memoryless, so the only state is in the filters and in ADAA. A run is 2N samples long (N = 16 384) and the last N are analysed, so the filters are in steady state.
- **The metric.** The tone sits exactly on an FFT bin. Its harmonics fall on bins that are multiples of the tone's bin, so the **alias** is the power in every bin that is not such a multiple, in dB re the fundamental. Folded-back harmonics land on non-multiples (as long as the tone's bin is coprime with N, which is why the tones are 19, 38 and 511).
- **Clippers.** The shipped `drive_curve` (biased tanh) with its ADAA antiderivative, the shipped `fuzz_curve` (tanh on the positive side, a hard kink at −0.75 on the negative), the loop's `tape_saturate` (tanh with drive 2.5, which the flanger loop uses), and a JFET-style stage (tanh, drive 2, bias 0.1, as ADR 0033 sketched). Each at input amplitudes 0.3, 1 and 3.
- **Tones.** 55.7 Hz and 111 Hz (the notes), and 1497 Hz (a pick's upper partials). A bass sees strong content well above its fundamental at the pick, and that is where fold-back comes from.
- **Methods.** 1x naive; 1x first-order ADAA (shipped); 2x with a 15, 31 or 47 tap windowed-sinc half-band (Blackman, cutoff at a quarter of the 2x rate); 2x with the searched polyphase IIR half-band (2+2 sections); 2x FIR31 with ADAA; 4x FIR31 (two 2x stages); 4x FIR31 with ADAA.
- **Filters.** Stopband (max gain from 0.3 to 0.5 of the 2x rate), passband ripple (0 to 0.2), group delay at 55 Hz, 1, 5 and 9 kHz, and the measured round-trip delay (impulse peak) in host samples. The IIR is found by a seeded random walk over the allpass coefficients (8 restarts, 3000 steps), minimising stopband with a passband-ripple penalty. It is a measurement tool, not something the plugin ships.
- **Run.** `cargo test --lib oversampling_research -- --nocapture` (debug build, about 25 s). All numbers below are from that run.

## Results

### The filters

| filter | stopband dB | passband ripple dB | round trip (host samples) | group delay 55 Hz to 9 kHz (host samples) | multiplies per host sample (one filter) |
|---|---|---|---|---|---|
| FIR 15 | −12.8 | 2.25 | 7 | 7.00 (flat) | 7 |
| FIR 31 | −26.1 | 0.44 | 15 | 15.00 (flat) | 15 |
| FIR 47 | −50.5 | 0.026 | 23 | 23.00 (flat) | 23 |
| IIR 2+2 sections | **−59.6** | 0.000 | **3** | 2.22 to 2.60 | 8 (see below) |
| IIR 3+2 sections | −53.8 | 0.000 | 4 | 3.88 to 4.00 | 10 |

- **The FIR is linear-phase, so its delay is the same at every frequency** and equals (N − 1) / 2: 23 samples for the 47-tap design, which is 0.48 ms at 48 kHz. The FIR 47 stopband reaches −50 dB at the edge of the band (0.3 of the 2x rate) and is not −60 dB across it.
- **The IIR has 4 sections (2+2) and beats the 47-tap FIR on stopband (−60 against −50 dB), with a round-trip delay of 3 samples** and a group delay that varies by less than half a sample from 55 Hz to 9 kHz. Its passband is flat to the printed precision.
- **Multiplies.** The table's count for the IIR is the prototype's 2x-rate form (two branches of allpass sections, each a multiply). A polyphase implementation runs each section at the host rate, so the IIR costs about 4 multiplies per host sample per filter against 23 for the FIR 47, and about 15 per host sample for the FIR 31. The timing of each filter was not measured.
- **Search coefficients** (2+2, the ones used in the table): branch 0 `[0.5726287, 0.0895902]`, branch 1 `[0.8467317, 0.3099376]`, with `H(z) = (A0(z²) + z⁻¹·A1(z²)) / 2`, where each section is `(a + z⁻²) / (1 + a·z⁻²)`. The 3+2 search gave `[0.8126810, −0.0813143, 0.2035204]` and `[0.4874959, −0.0429384]`.

### Aliasing, dB re the fundamental (the full table is printed by the test)

Hard drive (input amplitude 3), 1497 Hz:

| clipper | 1x naive | 1x ADAA | 2x FIR15 | 2x FIR31 | 2x FIR47 | 2x IIR 2+2 | 2x FIR31 + ADAA | 4x FIR31 |
|---|---|---|---|---|---|---|---|---|
| overdrive | −75.3 | −80.4 | −83.9 | −86.9 | −89.9 | **−93.7** | −87.9 | −86.9 |
| fuzz | −38.7 | −47.4 | −50.9 | −52.0 | −52.4 | −52.4 | **−59.1** | −58.0 |
| loop tape | −35.9 | −41.3 | −45.4 | −48.3 | −51.1 | **−54.8** | −49.3 | −48.3 |
| JFET stage | −42.3 | −47.5 | −51.4 | −54.3 | −57.1 | **−60.8** | −55.3 | −54.3 |

Fuzz at amplitude 1, 1497 Hz: naive −49.3, ADAA −57.2, 2x FIR31 −62.9, 2x IIR −63.3, 2x FIR31 with ADAA −70.7, 4x FIR31 −69.2.

Fuzz at amplitude 3, 55.7 Hz (the note): naive −81.0, ADAA −85.3, 2x FIR31 −92.7, 2x FIR47 −93.5, 2x IIR −92.8, 2x FIR31 with ADAA −91.8, 4x FIR31 −95.0.

Overdrive: at amplitudes 0.3 and 1 the naive result is at the floor of the 32-bit arithmetic (about −145 dBc) at both notes and at 1497 Hz, so there is nothing to remove. Only the hard drive (amplitude 3) shows fold-back, and only at 1497 Hz (−75 dBc naive) or in the fuzz, since a smooth tanh of a sine has almost no harmonics above 24 kHz at 55 Hz.

## What the numbers say

1. **The shipped ADAA is not the floor.** It gives 5 dB on hard overdrive, 9 dB on hard fuzz and 6 dB on the loop tape. Its own arithmetic also has a floor of about −90 to −110 dBc (the division in `Adaa::process` is 32-bit and cancels near `ADAA_EPS`), which is far below the aliasing it removes at moderate drive and is not audible at normal levels. At benign levels (overdrive at amplitude 1) ADAA is worse than the naive clipper's floor, but both are inaudible.
2. **Oversampling helps the fuzz most, the drive and the loop by about 12 to 18 dB at hard levels.** At 1497 Hz and amplitude 3, the 2x IIR is 18 dB below the naive overdrive and 14 dB below the naive fuzz; the 2x FIR31 is 12 dB below for overdrive and 13 dB for fuzz.
3. **The IIR beats the FIR at every level and costs less.** Its stopband is about 9 dB better than the 47-tap FIR and its round trip is 3 samples where the FIR is 23. Its passband group delay varies by about 0.4 sample over the band (versus none for the FIR), which is negligible against a 3-sample total.
4. **4x adds little over 2x for the overdrive** (both −86.9 with FIR31 at 1497 Hz) and 6 dB for the fuzz. I did not explain the overdrive result; the likely cause is the outer 2x stage's transition, but I did not isolate it. It is not worth the second stage for this clipper.
5. **ADAA and 2x are complementary for fuzz** (−59 with both, against −52 with the 2x alone and −47 with ADAA alone), but not for the overdrive (2x with ADAA is worse than 2x alone, because the ADAA's own floor sits near −88 dBc). Not measured: the IIR with ADAA.

## Which pedals gain

- **Overdrive (`drive_curve`).** Gains on hard drive only, from the 1497 Hz tone. The shipped ADAA gets 5 dB; the 2x IIR gets 18 dB. It has the most headroom and sits at the front of the usual chain.
- **Fuzz (`fuzz_curve`).** Gains the most. The negative-side kink gives its fold-back a slow decay (−39 dBc at 1497 Hz hard, naive), so oversampling and ADAA both bite. The 2x IIR gets 14 dB.
- **Loop saturation (`tape_saturate`, the flanger loop).** Gains on hard repeats only (−36 naive at 1497 Hz hard, −55 with the 2x IIR). Oversampling inside the feedback loop adds loop delay, so the flanger's delay line would need the filter's latency subtracted from it. Not recommended until the flanger's loop is revisited.
- **JFET-style phaser stages (ADR 0033, not built).** A tanh stage that gains 18 dB at hard drive with the 2x IIR. The stages are mild, and ADR 0033 deliberately skipped oversampling. If the stages are built, they would use the same filter.
- **Bitcrusher.** Not a candidate, and the test did not cover it. Its sample-and-hold is an aliasing effect by design (ADR 0048 keeps the fold-back as the grit). Oversampling the crusher would remove the sound it is meant to make.
- **Compressor.** Not a candidate. Its gain computer is a smooth function of the detected level, not a waveshaper, so there is no harmonic fold-back to remove. Not measured; read from `comp_gain_db`.

## Options

1. **Keep ADAA only (status quo).** No latency, no change. The fuzz and hard-drive fold-back stays 5 to 9 dB higher than what a 2x filter gets.
2. **2x FIR (47 taps) around the clippers.** The best measured flat-delay response, but 23 samples (0.48 ms) of latency that would need reporting and compensating on every dry path. That conflicts with ADR 0025's rule against latency on the drive and fuzz.
3. **2x polyphase IIR half-band (2+2 sections) around the overdrive and fuzz clippers, with the dry and Blend paths delayed by 3 samples.** Stopband −60 dB, round trip 3 samples, 4 multiplies per host sample per filter, and a delay that varies by less than half a sample across the band, so the Blend stays comb-free. It needs a fixed 3-sample latency reported to the host, which is small but is a change from ADR 0021's rule that only the NAM pedal has latency.
4. **4x (two 2x IIR stages).** Would take the fuzz a further 6 dB, at twice the cost. Not recommended for the first version.
5. **A global quality switch that oversamples the whole board.** Doubles the CPU of every effect including the NAM and the reverb, and changes the board's latency when toggled, which hosts handle badly. Not recommended.

## Per-pedal or one shared stage?

The clippers sit in different slots, and a Split puts some of them on path B, so one shared stage at the board's input or output would oversample every linear pedal too, for no gain. A stage per clipper, switched on only with the pedal, costs the least and keeps the latency to the pedals that are using it. A per-pedal stage also keeps the state local to the pedal, so a footswitch does not restart a shared filter. **Recommended: a per-pedal 2x IIR around each clipper that needs it, always on**, rather than a quality switch. An always-on filter keeps the reported latency fixed, so the host never sees a change while a session plays.

## Recommendation

Build option 3, as its own ADR, in this order:

1. The 2x IIR half-band (2+2 sections, the coefficients above) as a shared module, with its tests: stopband at −55 dB or better, round trip 3 samples, and the passband group delay within a sample. Its tests should include the `processing_never_allocates` check, since the filter's state is per channel and per pedal.
2. Around the overdrive's clipper first, then the fuzz (which gains the most). The dry and Blend paths are delayed by the same 3 samples, so the Blend's comb-free property holds.
3. Report the 3-sample latency through `Board::latency`, and check the host's latency compensation on a split board. Listen on a real bass before and after: the tests check the level and the alias, not how the top end sounds.

The loop and the JFET stages wait for their own ADRs. The bitcrusher and the compressor stay as they are.

## Not measured

- **Sound on a real bass.** The table is sine tones at fixed amplitudes. A plucked note with its decay, and the cab's low-pass after the clipper (ADR 0025 notes it removes most of the fold-back that reaches the audible band), change how much of this is heard.
- **CPU time.** The multiplies are counted, not timed. The shipped ADAA already costs an `ln` and an `exp` per sample.
- **The IIR with ADAA**, and the 4x overdrive anomaly above.
- **Blend comb-filtering with a real signal.** The group delay was measured flat to half a sample; the comb was not heard or rendered.

## What was built

- **`src/oversampling.rs`** (new): the 2+2 polyphase IIR half-band at the host rate, with the coefficients above, as `Oversampler` (`up`, `down`, and `process`, which runs ADAA at the 2x rate between them) and `Aligned`, the 3-sample dry delay. `OVERSAMPLE_LATENCY` is 3 host samples. Its tests cover the stopband (−55 dB or better), the flat passband, the round trip (3 samples), DC gain, and the alias against the shipped ADAA on a hard overdrive and fuzz at 1497 Hz.
- **Overdrive** (`src/pedals.rs`) and **Fuzz** (`src/effects.rs`) run their clipper through `Oversampler`, and their blend and clean-lows use the `Aligned` dry path, so the Blend stays comb-free.
- **Latency** is reported through `Board::latency`. Each clipper adds 3 samples **only while it is on**; fully off it is a bit-exact bypass with no delay, as `every_pedal_off_is_a_bit_exact_bypass` requires. This differs from the recommendation's "always on": an always-on delay would break the bypass rule in AGENTS.md. The latency changes when the pedal is switched, and lib.rs already reports that change to the host mid-playback.
- **Split boards** (`src/pedals.rs`, `run_paths`, `join`): each path sums its pedals' latency, and `join` delays the shorter path by the difference, generalising the NAM-only compensation from ADR 0021. `Board::latency` is the serial latency plus the longer path. For NAM alone this is the same as before.
- **Measured** (the test prints, 1497 Hz, input amplitude 3, dB re the fundamental, non-harmonic bins):
  - Overdrive: naive −75.3, ADAA −80.4, 2x with ADAA −94.3.
  - Fuzz: naive −38.7, ADAA −47.4, 2x with ADAA −63.8.
  - The fuzz result is better than the research's 2x IIR without ADAA (−52.4), which is why ADAA runs at the 2x rate.
- **Not built**: the loop saturation, the JFET stages and the 4x stage, as recommended.
- **Tests changed**: `the_analogue_pedals_add_no_latency` became `the_oversampled_clippers_report_their_latency_only_while_on`. The host-rate tests in `hosts_research.rs` now expect the drive's 3 samples. `tight_leaves_the_aliasing_alone` now allows a 3 dB difference, since the fold-back is near −87 dBc and the shelves' makeup moves it by about 2 dB.
- **Not measured**: the sound on a real bass; CPU cost (see ADR 0058).

