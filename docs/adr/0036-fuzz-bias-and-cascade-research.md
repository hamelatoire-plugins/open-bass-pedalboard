---
status: accepted
---

# Making the fuzz respond like a bass fuzz: bias drift, cascade and gating research

`Fuzz` (ADR 0018, anti-aliased by ADR 0025) is a memoryless asymmetric clipper after a gain stage, with an 8 Hz DC block, a low-pass Tone and a Lows blend that brings back the clean bass below 250 Hz. It is static: the same input always gives the same output, whatever came before. The circuits it stands for are not. This ADR records what the classic fuzzes do on bass, what the current `Fuzz` lacks, and what three prototypes measure against it. Option 1 below is built into the plugin, as the `fuzz_bias` control (see "What was built"). The prototypes were removed once their tests moved into `effects.rs`.

The rules stay the same: allocation-free `process`, a bit-exact bypass with the pedal off, zero added latency, and no renamed or reused parameter ids. Any new control gets a new id.

## What the classic fuzzes do

Sources are listed at the end. The points below are my summary of them, not quotations, and the circuit values I did not check against the schematics.

- **Fuzz Face (two-transistor feedback).** Two germanium PNP stages with a feedback path between them, so the second stage's clipping is fed back into the first. Each stage's operating point is set by the bias resistors and the transistors' own leakage, and germanium leakage varies a lot from part to part and with temperature, so no one bias point is "correct". The coupling capacitors pass the signal but hold a DC charge: after a loud note the charge has to bleed back through the bias network before the stage returns to its quiescent point. That recharge is slow (on the order of a fraction of a second with the usual values), and it is the main source of the Fuzz Face's sputter. The bias control on later builds exists because the bias point moves the clipping character a lot. Turning the volume knob down cleans the fuzz because the input impedance of the stage changes the drive the pickup sees, not because a clean path opens.
- **Input impedance interaction.** A fuzz's input impedance sits in series with the pickup's source impedance and forms a high-pass with the input capacitor. On a bass the pickup's inductance and the stage's low input impedance together cut the low end and change the response with the volume and tone settings. This is why a fuzz "loses the bass" with some pickups and not others.
- **Big Muff Pi (cascaded clipping).** Four common-emitter gain stages in a row. Two of them clip, with diodes to ground or in feedback, and the clipping is close to symmetric. A passive tone stack after the clipping takes out the mids (the "scoop"), and a recovery stage makes up the level lost in the stack. Its interstage coupling capacitors are the main bass control, so a bass version keeps the lows by making those capacitors bigger or by putting a clean path around the stack.
- **Octave fuzzes.** Full-wave rectification folds the negative half of the wave up, which doubles the fundamental. The result is a strong second harmonic and a strong octave-up tone; on bass that sits at the octave and needs a low-pass to keep it musical. I have not checked a source for this section beyond general knowledge.
- **Modern bass fuzzes.** A clean blend that keeps the fundamental under the fuzz, a gate or a noise gate that cuts the fuzz's hiss when the note stops, and a tone stack with the mid scoop removed. The blend is the same idea as this board's Lows control, so the gap is the gate and the dynamic response, not the blend.
- **Starved or gated fuzz.** A fuzz whose supply voltage or bias is lowered so the transistors cannot swing fully. Clipping gets uneven, notes stutter and break up as they decay, and the note can "gate" into silence. Some players call the sticky tail of a decaying note "velcro"; that is a community term, not a measured property.
- **Splatter.** Heavy clipping that folds a lot of high-order harmonics into a harsh, sizzling top. On a bass this is the "buzzy" sound the current clipper already has, and it is the first thing a fuzz player turns down.

### What happens to a low E

A 41.2 Hz note is a 24 ms period. A hard clipper turns it into something close to a square wave whose fundamental keeps most of the level, because the clipper flattens the peaks and keeps the period. So clipping does not remove the fundamental. What removes it is the coupling and input high-pass (the input-impedance interaction above), the Lows blend, and any bias drift that makes successive half-cycles differ in shape. A low E through a fuzz with no bias drift becomes a symmetric square wave, which sounds buzzy and static (see the measurements).

## The gaps in `Fuzz`

Each gap is what the code does, what the circuits do, and whether a bass hears it.

1. **Static, buzzy clipping.** `fuzz_curve` has no memory, so a held note sounds the same from the first sample to the last. A bass hears this as the fuzz never sagging or breaking up. *Matters most.*
2. **Almost no even harmonics on a steady note.** The clipper is asymmetric in level (soft positive, hard negative at -0.75), but a level asymmetry is a DC offset, which the 8 Hz DC block removes. What is left is symmetric in time, so a steady note gets odd harmonics only. The Fuzz Face's character is mostly its even harmonics, which come from time asymmetry: the bias drifting. *Matters: this is the main reason it sounds like a square wave.*
3. **No decay character.** The note's level falls, the clipper's character does not change, so a decaying note just gets quieter and smaller. The sputter of a real fuzz is the bias recharging. *Matters on every note.*
4. **Fundamental loss.** The high-pass and input behaviour of real fuzzes take the low end, but this board keeps it: the DC block is 8 Hz and the Lows blend brings the clean fundamental back. So the fundamental is not lost here; the gap is the reverse, that nothing ties the fundamental's level to the clip. *Low priority.*
5. **Lows blend interaction.** Blend adds the clean signal below 250 Hz after the Fuzz's output level, so at high fuzz it gives a clean low E under a buzzy top. A real modern bass fuzz blends the clean low end in the same way, so this is right. It does not interact with any dynamic behaviour, because the fuzz has none. *Fine as it is; it becomes more important once bias drift exists, because the blend would then sit under a note that changes character.*
6. **Clipping aliasing.** ADR 0025's ADAA handles the static curve. A drifting bias changes the clipper's operating point, which the ADAA is not designed for (see the measurements). *Matters for any change that adds bias drift.*

## The prototypes

All three run at fuzz = 1, tone = 1, blend = 0 and the baseline's output level (0.6), with an 8 Hz DC block and an 8 kHz tone low-pass, so they compare with the current `Fuzz` like for like.

- **`FaceBias`** (`face_bias`, bias_k 0.5; `face_bias_small`, bias_k 0.15). One stage with gain 300 (the baseline's gain at fuzz = 1). Its operating point is `u = x·gain − bias_k·charge`, where `charge` follows the rectified output with a 5 ms charge and a 250 ms recharge. This is a heuristic model of the coupling capacitor, not a circuit solve.
- **`Cascade`**. Two symmetric `tanh` clipping stages (gains 12 and 25, each with ADAA), a 25 Hz high-pass between them so the fundamental passes both, and the baseline's DC block and tone low-pass. It is the Big Muff idea in its simplest form: cascaded clipping that keeps the bass.

Not prototyped, so not measured: a gate (the gate pedal already exists, so a gated fuzz could be a chain of Fuzz then Gate, with no new DSP), and a separate starve control. Both are options below.

## Measurements

From `cargo test --lib fuzz_research -- --nocapture --include-ignored` (`print_measurements`). Harmonics are amplitudes relative to the fundamental, in dB, from a Hann-windowed DFT, 1 s after a 0.3 s warm-up. The "fund" column is the output fundamental. Single runs, not averaged; the numbers are for comparing the variants with each other.

**Level sweep (41.2 Hz sine, H2 to H8 relative to the fundamental).** Input 0.02, 0.1 and 0.4 (peak).

| variant | level | H2 | H3 | H4 | H5 | H6 | H7 | H8 |
|---|---|---|---|---|---|---|---|---|
| baseline | 0.02 | -33 | -10 | -34 | -14 | -35 | -19 | -38 |
| baseline | 0.1 | -47 | -10 | -47 | -14 | -47 | -17 | -47 |
| baseline | 0.4 | -59 | -10 | -59 | -14 | -59 | -17 | -59 |
| face_bias | 0.02 | -20 | -10 | -20 | -16 | -22 | -21 | -23 |
| face_bias | 0.1 | -33 | -10 | -34 | -14 | -34 | -17 | -34 |
| face_bias | 0.4 | -46 | -10 | -46 | -14 | -46 | -17 | -46 |
| face_bias_small | 0.02 | -27 | -10 | -27 | -15 | -28 | -19 | -30 |
| face_bias_small | 0.1 | -40 | -10 | -40 | -14 | -40 | -17 | -41 |
| face_bias_small | 0.4 | -52 | -10 | -52 | -14 | -52 | -17 | -52 |
| cascade | 0.02 | -84 | -10 | -85 | -14 | -86 | -18 | -86 |
| cascade | 0.1 | -83 | -10 | -83 | -14 | -83 | -17 | -83 |
| cascade | 0.4 | -91 | -10 | -93 | -14 | -93 | -18 | -93 |

The output fundamental is -3.5 dB for baseline and both bias variants and -2.4 dB for cascade, at every level. The baseline's H3 is -10 dB, a square wave's value, at every level. That is the finding from gap 2: the baseline's even harmonics are close to nothing once the DC is removed, and only the bias moves them.

**Plucked low E (41.2 Hz, decay 0.6 s).** Each 0.25 s window: output fundamental (dB), harmonics 2 to 8 in total power relative to the fundamental (dB), and the share of that power in even harmonics.

| window | baseline | face_bias | face_bias_small | cascade |
|---|---|---|---|---|
| 0.25 s | -3.5, -7.6, even 0.00 | -3.5, -7.6, 0.00 | -3.5, -7.6, 0.00 | -2.4, -7.8, 0.00 |
| 0.75 s | -3.5, -7.7, 0.00 | -3.5, -7.7, 0.02 | -3.5, -7.7, 0.00 | -2.4, -7.7, 0.00 |
| 1.25 s | -3.5, -7.9, 0.00 | -3.6, -7.8, 0.10 | -3.5, -7.9, 0.02 | -2.4, -7.8, 0.00 |
| 1.50 s | -3.6, -8.2, 0.01 | -3.6, -7.9, 0.20 | -3.6, -8.1, 0.04 | -2.4, -7.9, 0.00 |
| 1.75 s | -3.6, -8.8, 0.02 | -3.7, -8.3, 0.36 | -3.6, -8.7, 0.08 | -2.4, -8.3, 0.00 |

This is the dynamic response the baseline lacks. With `FaceBias` the even share climbs from 0 to 0.36 as the note decays through the last 0.75 s, so the note changes character as it dies, which is the sputter. With bias_k 0.15 the same shift is smaller (0.08). The baseline and the cascade stay put.

**Intermodulation of a fifth (41.2 Hz and 61.8 Hz, 0.15 each).** Level relative to the two fundamentals' output, in dB.

| product | baseline | face_bias | face_bias_small | cascade |
|---|---|---|---|---|
| 20.6 Hz (difference) | -20.85 | -20.80 | -20.84 | -22.41 |
| 82.4 Hz (2·f1) | -13.11 | -13.12 | -13.11 | -11.36 |
| 103.0 Hz (sum) | -16.02 | -16.03 | -16.02 | -15.88 |
| 123.6 Hz (2·f2) | -16.64 | -16.65 | -16.64 | -24.03 |

The bias variants do not change the intermodulation measurably at this level; the steady two-tone input gives the bias a steady charge, which only shifts the operating point. The cascade lowers the 2·f2 product by about 7 dB. None of these is a bass-audible difference on its own; the intermodulation is high for all four because the clipper is driven hard on purpose.

**Aliasing (7.3 kHz sine at 0.3, fuzz 1).** dBc of what lands at each folded frequency, relative to the 7.3 kHz fundamental, on the full chain. This is the test ADR 0025 requires. ADR 0025 quotes -61.5 to -66.4 dBc for the bare curve, which has no tone filter; the full chain adds the 8 kHz low-pass, which is why the baseline reads lower here.

| variant | 26.1 kHz (folded 3rd) | 18.8 kHz (folded 4th) | 11.5 kHz (folded 5th) |
|---|---|---|---|
| baseline | -54.4 | -87.2 | -32.6 |
| face_bias | -54.4 | -73.9 | -32.6 |
| face_bias_small | -54.4 | -80.8 | -32.6 |
| cascade | -55.2 | -159.9 | -40.1 |

Two findings. First, the drifting bias raises the folded 4th by 6 dB (small bias) and 13 dB (bias_k 0.5): the even harmonics it creates fold back, and ADAA is not enough for a moving operating point. This is a fail against ADR 0025's bar as built, and the test records it rather than asserting it. Second, the cascade's folded 4th is essentially zero because a symmetric clipper makes no even harmonics; its folded 5th, the one that lands in the audible band at 11.5 kHz, is 7.5 dB lower than the baseline's. The folded 5th is the same for baseline and both bias variants, so the bias adds no in-band aliasing, only the folded 4th.

**Renders.** `render_wavs` writes 16-bit mono 48 kHz WAVs for each variant (`pluck_*`, `fifth_*`, `levels_*`) to the folder named by the `FUZZ_RENDER_DIR` environment variable. They are not committed. Twelve files: four variants times three signals. Run with the variable set to listen to them.

## Options

1. **Bias drift as an opt-in control (`FaceBias`).** Adds the sputter and the even-harmonic growth on decay. It costs one multiply and one one-pole per sample, adds no latency, and needs a new parameter. It also adds the 4th-harmonic alias (+6 to +13 dB), so it needs the bias limited or an extra filter after the clip before it can be the default. Recommended, with the limit.
2. **Two-stage cascade (`Cascade`).** Big Muff in spirit. It is the cleanest-sounding of the three and the most aliasing-safe, but it is symmetric, so it adds no decay character and no even harmonics; it is a different fuzz, not a more dynamic one. Worth keeping as a voicing choice rather than a replacement.
3. **Gated fuzz from the existing Gate.** No new DSP: a chain of Fuzz then Gate on the board already does it, and the gate's release is what makes the fuzz stop cleanly. Not prototyped here, so not measured. Could be documented as a patch rather than a new control.
4. **A starve control (supply sag).** Lowers the clip headroom with level, which is a second way to get sputter. Not prototyped. Would overlap with option 1; it is a second control for the same effect, so I would not build both.
5. **Leave it.** The current fuzz is a clean, predictable clipper with a bass-safe blend. Its gaps are real but a bass player may prefer the static fuzz.

## Recommendation

Build option 1, with two conditions:

- The bias is opt-in through a **new** parameter, `fuzz_bias`, default 0. At 0 the curve is exactly the current `Fuzz`, so `every_pedal_off_is_a_bit_exact_bypass` and the existing fuzz tests hold and old sessions sound the same. Its id is new; no existing id changes.
- The bias is capped so the folded 4th stays within a set budget of the baseline (the measured cost is 6 dB at bias 0.15 and 13 dB at 0.5, so the cap sits near the small value), or an anti-alias filter is added after the clip before the bias is allowed past that cap. The test for this is `prototypes_do_not_alias_more_than_the_baseline`, which must pass for the built version and not only for the prototype.

Option 2 can be a later voicing mode, but only once a mode enum exists with its own saved variant ids. Option 3 needs no code and can be tried first on a real bass. Option 4 is not recommended.

Before any of this is built, it needs listening on a real bass: the tests show the even-harmonic growth and the alias cost, but not whether the sputter sounds like a fuzz or like a broken signal. The render folder above is for that.

## Consequences

- No parameter id, preset key or saved identity changes. The `fuzz_bias` control is new, and `param_defaults_match_the_engine_defaults` covers it when built.
- No latency; `process` stays allocation-free. The prototypes are test-only.
- The prototypes are heuristic models of the bias, not a circuit solve. A Yeh-style wave-digital model of the actual Fuzz Face stage would give the bias's real shape and values. That is a larger follow-up if the heuristic sounds right.
- The test module adds four tests, two of them `#[ignore]`d (the printed measurements and the WAV renders). `cargo test --lib` passes 197 tests with 4 ignored.

## Sources

Read through web search results and the article summaries they returned; I did not read the full texts, so the specific values in them are unverified.

- ElectroSmash, Fuzz Face analysis: <https://electrosmash.com/fuzz-face>
- ElectroSmash, germanium fuzz: <https://electrosmash.com/germanium-fuzz>
- ElectroSmash, Big Muff Pi analysis: <https://electrosmash.com/big-muff-pi-analysis> (only the outline was returned)
- Amplified Parts, Fuzz Face with bias trimmer (on the bias range and germanium variation): <https://www.amplifiedparts.com/pedal-guides/build-project-fuzz-face-with-bias>
- Yeh and Smith, "Simulating guitar distortion circuits using wave digital and nonlinear state-space formulations", DAFx 2008: <https://dafx.de/paper-archive/details/gZvqz8Bk39w9LqNNr1SDlg>
- Yeh, "Digital Implementation of Musical Distortion Circuits by Analysis and Simulation", Stanford dissertation, 2009: <https://ccrma.stanford.edu/~dtyeh/papers/DavidYehThesisdoublesided.pdf>
- Yeh, Abel and Smith, "Automated Physical Modeling of Nonlinear Audio Circuits", IEEE TASLP 2010: <https://ccrma.stanford.edu/~dtyeh/papers/yeh10_taslp.pdf>
- Yeh, Abel and Smith, "Simplified, Physically-Informed Models of Distortion and Overdrive Guitar Effects Pedals", DAFx 2007: <https://dafx.de/paper-archive/details/mIq7vlQKu6pUlF467vvhgw>
- Bogason, McGill thesis on wave digital modelling with the Arbiter Fuzz Face as a case: <https://escholarship.mcgill.ca/downloads/9g54xm04t>
- Hagensen, Aalborg master's thesis on a fuzz emulation: <https://projekter.aau.dk/projekter/files/259990799/Analog_Emulation_of_the_Black_Arts_Toneworks_Pharaoh_Fuzz_Guitar_Effect_Pedal___Troels_Lunde_Hagensen.pdf>

Related: [ADR 0018](0018-seventeen-effects-in-seven-slots.md) (the fuzz), [ADR 0025](0025-analogue-realism-audit.md) (its anti-aliasing), [ADR 0003](0003-a-fixed-chain-of-seven-pedals.md) (bit-exact bypass).

## What was built

Option 1, with the cap and the anti-alias filter the recommendation asks for. The user asked for the researched sound to be the default, so the bias defaults to full, which differs from the ADR's original default of 0.

- **`fuzz_bias`** (new id, `Fuzz bias` in the host, `BIAS` on the pedal, 0 to 100 %). The clipper's input is `x·gain − bias_k·charge`, where `bias_k = FUZZ_BIAS_MAX · bias` with `FUZZ_BIAS_MAX = 0.15` (the ADR's small prototype value, the largest measured here). `charge` follows the clipper's rectified output with a 5 ms rise and a 250 ms fall, as in `FaceBias`. Default 1.0 (full). At 0 the clipper's input is exactly `x·gain`, so the curve is the static fuzz.
- **Anti-alias low-pass** (`FUZZ_ANTIALIAS_HZ = 9 kHz`, 2nd order, after the clip and the 8 Hz DC block, before the tone's effect on the output). This is the ADR's alternative to a lower cap. It applies to the whole fuzz, so the static sound at default settings also loses a little top end above 9 kHz. Measured on the 7.3 kHz sine at fuzz 1: the folded 4th of the full bias is -104.5 dBc (-110.9 for the static fuzz with the filter). Without the filter it was -80.8 dBc for the full bias and -87.2 dBc for the static fuzz (`bias 0` before this change).
- **Why not a lower cap.** At a cap that keeps the folded 4th within 1 dB of the static fuzz with no filter (about bias_k 0.02), the even share at the end of a plucked note is about 0.01, against 0.009 for the static fuzz. That is no sputter. The filter is what lets the bias reach a useful size.
- **Not built.** Option 2 (the cascade) is a later voicing mode, and the ADR says it needs a mode enum first. Option 3 (Fuzz then Gate) needs no code and is for a patch. Option 4 is not recommended.

### Measurements after the change

From `cargo test --lib print_fuzz_bias -- --nocapture --ignored`:

| bias | folded 3rd (26.1 kHz) | folded 4th (18.8 kHz) | folded 5th (11.5 kHz) | even share, late pluck |
|---|---|---|---|---|
| 0 | -94.4 | -110.9 | -38.1 | 0.009 |
| 0.25 | -94.4 | -108.8 | -38.1 | 0.015 |
| 0.5 | -94.4 | -107.1 | -38.1 | 0.023 |
| 1 | -94.4 | -104.5 | -38.1 | 0.043 |

The 4th-harmonic absolute level stays under the static fuzz's pre-change -87.2 dBc at every bias (test `fuzz_bias_does_not_alias_more_than_the_clean_fuzz`). The filter is part of the default sound, so it applies even at bias 0.

### Tests

- `fuzz_bias_stays_bounded_and_finite`
- `fuzz_bias_does_not_alias_more_than_the_clean_fuzz`
- `fuzz_bias_makes_a_decaying_note_break_up`
- `print_fuzz_bias_measurements` (ignored; prints the table above)

The WAV renders are not carried over; they were for listening, and a listening pass on a real bass is still open (see Before any of this is built above).

### Not yet listened to

The tests show the even-harmonic growth and the alias cost, not whether the sputter sounds like a fuzz. Listen on a bass before treating the default as settled.

