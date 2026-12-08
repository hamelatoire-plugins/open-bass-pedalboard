---
status: accepted
---

# Making the amp drive respond more like a bass preamp

Research and measurements. The change below is built and is the default: the Drive pedal's Tight control (option 1). The prototypes in `src/amp_research.rs` were removed once their useful tests moved into the pedal's tests. Options 2 to 4 are not built. ADR 0025 and ADR 0016 are the ones this builds on.

## What was built

- **Option 1, as `drive_tight` (the Tight knob, id `tight` in `DriveParams`).** A low shelf at 200 Hz, cut by up to 6 dB before the clipper and the matching shelf boosted after it (after the DC block and the 6 kHz cab low-pass, before the tone stack). Tight at 0 makes both shelves exact pass-throughs, so the drive is the old one at 0.
- **Default on, at 1.0.** The user asked for the researched sound to be the default, so this departs from the ADR's proposed default of 0. Existing saved sessions that have no `drive_tight` load at the default and sound as the new drive; the older ids and preset keys are unchanged.
- **Makeup gain: a fixed -5 dB at full Tight** (`DRIVE_TIGHT_MAKEUP_DB`), the simplest compensation for the 55 Hz lift measured at drive 0.7. It is a first guess and needs a real bass to tune.
- **Tests moved from the prototype**: the linear cancel (leaves only the makeup), the low intermodulation drop (more than 1.5 dB), and the aliasing unchanged (within 1 dB), in `pedals.rs`.

Not built: option 2 (bias and sag, held until a listen and an aliasing fix), option 3 (interstage, not recommended as built), option 4 (tone-stack split, not prototyped).

## The target: how bass preamps shape a note

These are the mechanisms the amp drive (`Overdrive`, ADR 0016) leaves out. Summarised in my own words from the sources at the end.

- **Frequency-dependent clipping.** In a tube or transistor preamp, the gain stage clips the signal that reaches it, so what it clips depends on what came before. A pre-gain tone stack (many guitar amps put it before the gain stage) changes which frequencies get clipped and how hard. A post-clip stack changes only the tone of the clipped signal. A bass note's low fundamental, clipped hard, makes intermodulation products that smear the note: the "flub". Cutting the bass before the clipper reduces the bass that drives it.
- **Asymmetry and even harmonics.** A triode's transfer curve is not symmetric. Its grid starts to conduct on positive peaks, which clips that side sharply, and its plate cuts off more softly on the negative side. Biasing the operating point off centre adds even harmonics (2nd, 4th), the "warm" part of the sound. Odd harmonics dominate a symmetric clipper, the "hard" part.
- **Dynamic bias and sag.** The bias moves with the signal: a hard peak pushes the grid further into conduction and shifts the operating point, and a loud passage pulls the supply voltage down (sag, from the rectifier and the power transformer's impedance). Both recover over tens to hundreds of milliseconds. The effect is that a hard pluck compresses on the attack and then "blooms" as the sag relaxes. Players describe this as bloom or bounce. (Pittman, *The Tube Amp Book*, on sag.)
- **Interstage filtering.** Coupling capacitors and the interstage networks between gain stages high-pass the signal so each stage clips a band-limited input. A stage's own output has its harmonics attenuated before the next one clips, so fizz from the first stage does not reach the second at full strength.
- **Presence.** In a power amp, presence is a frequency-dependent negative feedback loop. Changing it changes how hard the power stage works at the top end, so presence is partly a drive control, not only a tone control.
- **Blend and DI.** A blend mixes the clean signal back, so the bass keeps its fundamental. A DI output takes the preamp's signal before the cabinet. Both are already in `Overdrive` (Blend, and the 6 kHz low-pass that stands in for the cab).
- **Input level and pickups.** The pickup's output and the input gain set how hard a stage is driven, and the pickup's own top-end roll-off reaches the preamp, so the same amp responds differently to different basses. A real preamp's touch response is the harmonic content changing with the player's attack, not only with the gain knob.

Solid-state "tube" emulations (the Tech 21 SansAmp Bass Driver DI is the well-known example) mostly stop at a biased diode or transistor clipper with a tone stack, which is the Overdrive's structure.

## The gaps in `Overdrive` that matter on a bass

Measured below on the prototype's equivalent chain (the same clipper, 30 Hz DC block and 6 kHz cab, tone stack flat).

1. **Fizz versus warmth.** The clipper's fixed bias of 0.15 is small, so at hard drive the odd harmonics dominate (at input 0.3, H3 sits at -10 dBc against H2's -31). That sounds gritty rather than warm. The top harmonics are the fizz; ADR 0025's anti-aliasing already cut the worst of their fold-back.
2. **Flub under drive.** Bass is driven at full level into the clipper, so the low fundamental's intermodulation lands on the low strings (27 and 28 Hz, the sub region, and 109 Hz).
3. **Touch.** The clipper is memoryless: the harmonics depend only on the instantaneous input. A preamp also changes with the recent past (sag and bias), so a hard pluck and a sustained note sound different at the same level. `Overdrive` cannot do this.
4. **Tone-stack placement.** The stack sits after the clipper. A bass cut there does not reduce what drives the clipper, so the drive still flubs. A bass cut before the clipper does.

## Prototypes and measurements

Mono, 48 kHz, `cargo test --lib amp_research -- --nocapture`. All numbers are from that run. Harmonics and intermodulation are relative to the fundamental, so they compare shape and not level. The tone stack is left out of every variant, so that only the clipper's structure is tested.

- **baseline**: `Overdrive`'s clipper, ADAA, the 30 Hz DC block and the 6 kHz cab.
- **naive**: the same without ADAA.
- **tilt**: 6 dB low shelf at 200 Hz before the clipper and the inverse after it (idea 1).
- **bias_only**: the clipper's bias moves with the input's envelope (0.5 per unit of envelope), no sag (idea 2 without sag).
- **dynamic**: bias and sag. The gain falls by `1 / (1 + 2 · env)`, with a 3 ms attack and a 150 ms release (idea 2).
- **dynamic_naive**: `dynamic` without ADAA (a reference for ADAA's effect on a moving bias).
- **interstage**: two clipping stages with a DC block and a 4.5 kHz low-pass between them (idea 3).

### Harmonics and fizz (55 Hz sine, drive 0.7)

| input | variant | H2 | H3 | H4 | fizz above 3 kHz |
|---|---|---|---|---|---|
| 0.03 | baseline | -28.6 | -34.1 | -54.2 | -68.9 |
| 0.03 | tilt | -34.3 | -50.3 | -58.8 | -69.2 |
| 0.03 | bias_only | -27.9 | -34.2 | -53.7 | -68.9 |
| 0.03 | dynamic | -28.2 | -35.1 | -54.8 | -68.9 |
| 0.03 | interstage | -27.7 | -34.5 | -51.7 | -69.0 |
| 0.10 | baseline | -24.6 | -16.6 | -34.2 | -63.8 |
| 0.10 | tilt | -26.2 | -27.5 | -47.6 | -68.4 |
| 0.10 | bias_only | -22.2 | -16.8 | -31.9 | -63.8 |
| 0.10 | dynamic | -22.1 | -18.7 | -34.0 | -65.1 |
| 0.10 | interstage | -22.9 | -18.1 | -33.0 | -64.9 |
| 0.30 | baseline | -30.7 | -10.2 | -32.4 | -51.2 |
| 0.30 | tilt | -26.5 | -15.0 | -34.8 | -62.1 |
| 0.30 | bias_only | -25.0 | -10.3 | -26.6 | -51.2 |
| 0.30 | dynamic | -21.6 | -11.9 | -25.4 | -56.5 |
| 0.30 | interstage | -24.2 | -12.1 | -27.0 | -57.2 |

Reading it: at a hard input (0.3) the baseline's fizz sits at -51 dBc. The bias and sag variant brings H2 up 9 dB (warmer) and cuts fizz about 5 dB. The pre-clip tilt cuts fizz by 11 dB, but mostly because it drives the clipper less on the bass; its harmonics are quieter overall, not reshaped.

### Intermodulation on a two-note interval (55 and 82 Hz at 0.15 each, drive 0.7)

| variant | 27 Hz | 28 Hz | 109 Hz | 137 Hz | low IM sum |
|---|---|---|---|---|---|
| baseline | -30.3 | -14.4 | -11.2 | -25.0 | -14.3 |
| tilt | -27.9 | -17.7 | -14.9 | -23.9 | -17.3 |
| bias_only | -24.5 | -14.5 | -11.3 | -19.9 | -14.1 |
| dynamic | -23.1 | -16.2 | -13.1 | -18.4 | -15.4 |
| interstage | -33.6 | -15.8 | -10.7 | -20.3 | -15.7 |

The pre-clip tilt cuts the low IM sum by 3 dB, and its 28 Hz and 109 Hz products by 3 to 4 dB. The bias and sag variant raises the 27 Hz product by 7 dB and the 137 Hz one by 7 dB, lowers 109 Hz by 2 dB, and ends only 1 dB better in the sum, so its gain is not in the low end. Interstage is 1.4 dB better in the sum: its 27 Hz product is 3 dB lower, its 137 Hz product 5 dB higher.

### Hard pluck (55 Hz, 0.35 peak, 0.6 s decay), 20 ms RMS difference from the baseline

Drive 0.3:

| variant | 0 ms | 20 ms | 50 ms | 100 ms | 200 ms | 400 ms |
|---|---|---|---|---|---|---|
| tilt | +1.5 | +1.5 | +1.4 | +1.2 | +0.9 | +0.5 |
| bias_only | -0.1 | -0.3 | -0.2 | -0.3 | -0.2 | -0.2 |
| dynamic | -2.6 | -3.4 | -3.5 | -3.4 | -3.1 | -2.5 |
| interstage | -1.1 | -1.3 | -0.8 | -0.7 | -0.8 | -0.7 |

Drive 0.7: tilt is +5 dB at every point, dynamic -0.3 to -0.6 dB, interstage -0.3 to -1.0 dB.

Reading it: the sag dips the level by about 3.5 dB on the attack and recovers about 1 dB over the next 350 ms, so it blooms, but only just with a 150 ms release. The clipper is saturated at drive 0.7, so the gain change barely shows in its output RMS there, and the sag matters at moderate drive. Tilt's +5 dB at drive 0.7 is not a bug. The 55 Hz fundamental no longer compresses against the clipper (the shelf keeps it out of the clipper), and the +6 dB post shelf then restores it. It needs makeup gain before it can ship.

### Aliasing (7.3 kHz sine at drive 1, the fold-back at 18.8 kHz, dBc re its own fundamental)

| variant | cab off | cab on | cab-on level vs baseline |
|---|---|---|---|
| baseline (ADAA) | -51.5 | -78.8 | 0.0 dB |
| naive | -46.1 | -74.8 | 0.4 dB |
| tilt | -51.5 | -78.8 | 0.0 dB |
| bias_only | -43.3 | -71.0 | -0.0 dB |
| dynamic | -37.7 | -65.5 | -0.0 dB |
| dynamic_naive | -32.2 | -60.4 | 0.3 dB |
| interstage | -37.9 | -65.7 | -0.6 dB |

Aliasing is not as low as today's for either the bias-based idea or the interstage idea, by 8 to 13 dB (cab on). Tilt is unchanged, since a low shelf does not move the 7.3 kHz sine. The bias costs about 8 dB, because an offset bias raises the 4th harmonic that folds back. Sag costs about 5 dB more, probably because it lowers the drive and leaves a less saturated, harmonically richer signal (not separately tested). Interstage costs about 13 dB; my guess is that its second stage is driven less hard, where first-order ADAA suppresses less, but I did not isolate this. With the cab on, ADAA helps the baseline by 4 dB and the moving-bias variant by 5 dB, against its naive form.

### A bug the measurements caught

The first version of the dynamic bias changed the clipper's bias directly, `tanh(x + b(env)) − tanh(b(env))`. ADAA's antiderivative assumes a fixed curve. With a moving bias, ADAA's `(F(x_n) − F(x_{n−1})) / dx` picks up a `Δb · x / dx` term, which blows up when `dx` is small: peaks reached 17.6 and 12.6 instead of the clipper's 2.2 with `dynamic_naive`. The fix is to write the same curve as an input offset: `tanh(x + b) − tanh(b) = clip(x + d) − clip(d)` with `d = 0.5 · env`. The clipper stays fixed, so ADAA is exact for the moving input. This is in `dynamic` now, and it is the form to build.

### Timing

Every variant has zero latency: ADAA, the biquads and the envelope are all causal and one sample at most. The tilt adds two shelves per channel; the bias adds one envelope follower and one offset; interstage adds a second ADAA stage and two biquads.

## Options

1. **Pre-clip bass tilt with a matching shelf after the clipper** ("tight"). Measured: low IM down 3 dB, fizz down up to 11 dB at hard drive, aliasing unchanged, linear response exactly flat (`tilt_and_its_matching_shelf_cancel_when_linear`), zero latency, two biquads per channel. The cost is 5 dB more 55 Hz level at drive 0.7, which needs makeup gain. Low risk, and the new control defaults to off, so existing sessions do not change.
2. **Bias and sag, with the offset form of the clipper.** Measured: H2 up 9 dB at a hard input (warm), bloom of about 3.5 dB that recovers 1 dB over 350 ms, IM sum 1 dB better. Costs 8 to 13 dB of alias margin at drive 1 (cab on, -65 to -71 dBc against today's -79). The sag constants are a guess and need a listen. This is the most "tube" of the ideas, but it cannot ship until the aliasing is fixed or accepted.
3. **Interstage filtering** (two stages with a 4.5 kHz low-pass between). Measured: fizz down 6 dB at hard drive, H2 up, but aliasing 13 dB worse. Not recommended as built. It would need the second stage to be oversampled, which ADR 0025 rules out.
4. **Splitting the tone stack around the clipper** (bass cut before the clipper, mid and treble after it). Partly measured through option 1, which moves only the bass. The mid and treble halves were not prototyped.

## Recommendation

Build option 1 next. It is the one change the prototypes show clearly helps on a bass (the low IM products and the fizz), with no change to aliasing and no latency, and it can default to off. Hold option 2 until the user has listened to the renders on a real bass, and then build it behind a control with a fix for its aliasing: a smaller bias rise, or measuring the fold-back on a real signal rather than a sine. Do not build option 3 as it stands.

Parameter ids and saved identities: the new controls get new ids beside the old ones (`drive_tight` for option 1; `drive_sag` for option 2 if built). Existing ids, the `Settings` defaults and preset keys do not change. The new controls default to 0, which is the shelf at 0 dB and the sag at 0, so `Overdrive` at its defaults is bit-exact as it is now. Add the new fields to `Settings`, `DriveSettings`, `BassPedalboardParams`, the editor, and `param_defaults_match_the_engine_defaults`, as AGENTS.md requires. Keep `process` allocation-free, and keep `every_pedal_off_is_a_bit_exact_bypass` passing.

## Not decided

- Makeup gain for the tilt. The +5 dB at 55 Hz needs a level that does not jump when the control moves. A fixed compensation is the simplest; the right one needs a real bass.
- The sag's time constants (3 ms attack, 150 ms release, 2.0 sag) and the bias rise (0.5) were chosen by hand for the measurements. They need tuning by ear.
- Whether 8 to 13 dB of extra aliasing at drive 1 with the cab on (-65 to -71 dBc against today's -79) is audible on a real bass. The sine test is the worst case, and the cab low-pass already removes most of it. This is a listening question.
- The renders are not committed. They were written to the research session's scratchpad (folder `renders`): `dry_*`, `baseline_*` (before) and `tilt_*`, `dynamic_*`, `interstage_*`, `bias_only_*` (after), as `phrase` and `pluck`. The render test is `RENDER_DIR=<folder> cargo test --release --lib amp_research::render_wavs -- --ignored`.

## Sources

- D. T. Yeh, J. S. Abel and J. O. Smith III, "Automated physical modeling of nonlinear audio circuits for real-time audio effects, Part I: Theoretical development", *IEEE Transactions on Speech and Audio Processing* 18(4), 2010, [PDF](https://ccrma.stanford.edu/~dtyeh/papers/yeh10_taslp.pdf). Part II (Yeh alone) applies the method to BJT and tube preamp circuits, per its abstract. I did not read the full text.
- D. T. Yeh, PhD thesis, Stanford, 2009, [PDF](https://ccrma.stanford.edu/~dtyeh/papers/DavidYehThesisdoublesided.pdf): the digital implementation of distortion circuits by analysis and simulation. Cited for its general method; I did not read it for this ADR.
- J. Pakarinen and D. T. Yeh, "A Review of Digital Techniques for Modeling Vacuum-Tube Guitar Amplifiers", *Computer Music Journal* 33(2), 2009, pp. 85–100, [abstract](https://muse.jhu.edu/article/266412). A survey of digital tube-amp modelling; cited from its abstract only.
- S. Bilbao, F. Esqueda, J. D. Parker and V. Välimäki, "Antiderivative antialiasing for memoryless nonlinearities", *IEEE Signal Processing Letters* 24(7), 2017, pp. 1049–1053, DOI 10.1109/LSP.2017.2675541: the method behind `Adaa` (first order, as ADR 0025 uses it).
- J. D. Parker, V. Zavalishin and E. Le Bivic, "Reducing the aliasing of nonlinear waveshaping using continuous-time convolution", DAFx 2016, [paper page](https://dafx.de/paper-archive/details/vem_XXF5qBbfiWOH2RVVAA): the first antiderivative approach.
- A. Pittman, *The Tube Amp Book* (Aspen Pittman): on sag, the rectifier and bias. A book I have not re-checked for this ADR; the description of sag is general and the constants are my own.
- Tech 21 SansAmp Bass Driver DI, the solid-state tube emulation: a product, cited as the example of the form, not analysed.
- Triode and tube datasheets (for example the 12AX7 / ECC83): the grid-conduction and plate curves. Not consulted directly for this ADR; the asymmetry described above is general.

The DAFx and TASLP papers' numbers are not quoted here: nothing above is a figure taken from them.
