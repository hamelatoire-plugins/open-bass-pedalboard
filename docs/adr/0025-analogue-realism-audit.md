---
status: accepted (built)
---

# Making the effects sound more like the analogue pedals

The effects were written to be simple, bass-safe and cheap (ADR 0003, ADR 0004). This ADR audits each effect against the hardware it stands for, ranks what is missing by how much a bass would hear it against what it costs, and records the three changes built now. The rules stay the same: zero added latency (only the NAM pedal's resampled capture may add some), allocation-free `process`, a bit-exact bypass with everything off, no renamed or reused parameter ids (new controls get new ids, and changed defaults still load old sessions), and every effect voiced for bass.

## What the audit found

Each line is what the code does, what the hardware does, and what is missing. "Family" names the open-* plugin that already has tested DSP for it.

- **Overdrive** (`src/pedals.rs`, `drive_curve`): a biased `tanh` at the host rate, with no oversampling. The hardware clips smoothly and its harmonics fall off well before the Nyquist frequency, so the digital clipper folds its top harmonics back as inharmonic grit. *Missing:* anti-aliasing. Family: `open-saturator` and `open-lofi` both have a 2x to 8x half-band oversampler, but it is linear-phase and adds latency, which this board cannot report (ADR 0021 only lets the NAM pedal have latency).
- **Fuzz** (`src/effects.rs`, `fuzz_curve`): the same, with a soft positive side and a hard negative side. *Missing:* the same anti-aliasing. The fuzz has no frequency-dependent clipping either.
- **Envelope filter**: the cutoff already sweeps on a log curve (`powf`), so the premise that it is linear does not hold here. *Missing:* the resonant low-pass is a state-variable filter, while a hardware envelope filter's peak is set by an OTA ladder that saturates as it resonates. Small effect on a bass; not built.
- **Chorus** (`Chorus`): a modulated delay of 14 ms ± 6 ms, with the wet signal high-passed at 180 Hz. *Missing:* the bucket-brigade's top-end roll-off and its clock noise. The wet copy keeps every harmonic up to Nyquist, which sounds too clean and digital on a bright chorus. Family: `open-chorus` has a BBD model in `delay.rs`, but its clock noise and companding are part of a larger, separately tested design. *Built here:* the roll-off. *Not built:* the noise.
- **Delay** (`Delay`): a clean line with a 3.5 kHz damping filter in the feedback only, and no wobble. *Missing:* the tape transport's wow and flutter, and the loop's saturation. Family: `open-delay/src/tape.rs` has both, with a 6 ms wow that is too much for a bass (the pitch moves by about 10 cents at full wow); the same ideas are scaled here to a fraction of the delay time. *Built here:* both.
- **Compressor** (`Compressor`): a feed-forward design with a soft knee already (ADR 0011), so the knee premise does not hold. *Missing:* a program-dependent release. A hardware optical or FET compressor releases faster on a loud, dense signal than on a single note, and this one releases on one fixed time. Family: `open-compressor` may have a release-curve design to copy. *Not built.*
- **Octaver** (ADR 0012): one note at a time, a square-wave divider and a 260 Hz low-pass, which is how the hardware works. Not audited further: a tracking or glitch comparison needs a real bass to judge. *Not built.*
- **Reverb** (`Reverb`): a small Schroeder-Moorer network with a few combs and allpasses, so the echo density is low and the tail sounds metallic on sustained notes. *Missing:* echo density and diffusion. Family: `open-reverb` has `reverb.rs`, `space.rs` and `plate.rs`, which are far larger and tested. Copying them is a whole effect's worth of work, so this is the first follow-up, not part of this change.
- **Phaser** (`Phaser`): ideal allpasses. A JFET phaser's stages are nonlinear, which gives it a richer, slightly gritty sweep. *Missing:* the nonlinearity. Family: `open-phaser/src/phaser.rs` has a model. *Not built.*
- **Flanger**, **tremolo**, **wah**, **gate**, **freeze**, **tuner**, **synth**: no realism gap a bass would hear more than a plain copy of the family plugin. *Not built.*
- **NAM Amp and Cab IR** (ADR 0021): copied from Open NAM Player, which already models the real thing from captures. Nothing to add.

## Ranking

Ranked by how much a bass would hear it against its CPU and complexity:

1. **Clipper anti-aliasing (overdrive and fuzz).** Heard as harsh top-end grit on hard drive. First-order antiderivative anti-aliasing (ADAA) costs one `ln` and one `exp` per sample and adds no latency. **Built.**
2. **Tape wow and flutter and loop saturation (delay).** Heard on every repeat: the echoes drift in pitch and round off as they stack. Cheap: one wobble oscillator and one `tanh`. **Built.**
3. **Bucket-brigade roll-off (chorus).** Heard as the chorus losing its digital edge. One biquad on the wet path. **Built.**
4. Program-dependent release (compressor). Heard on dense playing. A few lines in the envelope follower, but it needs tuning on a real bass. *Follow-up.*
5. Reverb density (reverb). Heard on every tail. Large: a network of many more lines, copied from `open-reverb`. *Follow-up.*
6. Nonlinear phaser stages. Heard on sweeps. Medium, copied from `open-phaser`. *Follow-up.*
7. Chorus clock noise. Heard as hiss under the chorus. Cheap but it is noise, which a bass player may not want. *Follow-up.*

## Why the clipper does not oversample

Oversampling is the textbook fix, and the family's `open-saturator` does it. Here it doesn't fit: any linear-phase half-band filter delays the signal by tens of samples, which the board would have to report as latency and compensate on the dry path (ADR 0021 only allows that for the NAM pedal). A minimum-phase or IIR half-band has no fixed delay to report, but its phase is not linear, so the dry and wet paths would comb-filter when Blend mixes them. Oversampling with zero latency therefore can't be done cleanly here, so ADAA is used, which gives less alias suppression. The clipper's output also goes through the cab low-pass (6 kHz), which already removes most of what folds back into the audible band, so the audible gain is smaller than the raw numbers suggest.

## What was built

- **`src/analogue.rs`** (new): `ln_cosh`, the `Adaa` anti-aliasing state, `TapeWobble`, `BBD_TONE_HZ`, and `tape_saturate`. The helpers are not shared with the family and are written here.
- **Overdrive** (`src/pedals.rs`): the clipper runs through ADAA with `drive_antiderivative`. The bias moved into the constant `DRIVE_BIAS`, so the curve and its antiderivative share it.
- **Fuzz** (`src/effects.rs`): the clipper runs through ADAA with `fuzz_antiderivative`. `fuzz_curve` is unchanged, so the editor's display is unchanged.
- **Chorus**: a 6.5 kHz low-pass on the wet path after the 180 Hz high-pass.
- **Delay**: the delay time wobbles by 0.15 % (wow, 0.55 Hz) and 0.03 % (flutter, 6.3 Hz), shared by both channels, and the loop's repeats pass through `tape_saturate`.

No parameter id, preset key, saved identity or default changed. The only test that moved is `delay_echoes_after_its_time`, whose tolerance went from 2 to 10 samples to allow for the wobble (the echo sits at 100 ms, where the wobble is ±9 samples). Nothing else in the existing tests changed.

## Measurements

Measured with `cargo test --lib` (167 tests pass; the two ignored ones are the CPU check and the WAV renders):

- Overdrive, 7.3 kHz sine at drive 1: the folded 4th harmonic at 18.8 kHz goes from -46.1 dBc to -51.8 dBc (about 5.7 dB). `anti_aliasing_cuts_the_harmonics_that_fold_back_on_the_overdrive`.
- Fuzz, same test at fuzz 1: -61.5 dBc to -66.4 dBc (about 5 dB). `anti_aliasing_cuts_the_fuzz_fold_back_too`.
- Chorus wet signal: 10 kHz sits 11 dB below 500 Hz with the BBD tone (the lows stay). `chorus_wet_signal_rolls_off_the_top_like_a_bucket_brigade`.
- Delay: the echo lands at 4800 ± 10 samples for 100 ms. `delay_echoes_after_its_time`.
- The clipper antiderivatives have the clippers as their slopes to 2e-3, and `analogue` covers the wobble depth and the saturation's transparency at low levels.
- Zero latency: `the_analogue_pedals_add_no_latency`.

CPU, release build, 20 seconds of stereo audio per setup (`cpu_with_every_effect_on`, ignored by default). Before and after on the same machine:

- The default seven (compressor, octaver, overdrive, filter, chorus, delay, EQ): 11.57 → 14.25 ms of CPU per second of audio (1.16 % → 1.42 % of one core).
- With the fuzz in place of the octaver: 10.08 → 12.24 ms (1.01 % → 1.22 %).
- Gate, phaser, flanger, tremolo, reverb, wah and fuzz: 13.87 → 13.61 ms (within noise).

So the anti-aliasing and the delay's saturation cost about 20 % of the board's CPU on the default seven. The cost is in the `ln` and `exp` of ADAA and the `tanh` of the loop, and it could be trimmed (for instance by evaluating ADAA only when the clipper is driven hard), but it is inside the budget of the rest of the board.

## Consequences

Renders for listening are not committed: `render_wavs` writes before-and-after WAVs to `RENDER_DIR`. The changes are small (the overdrive's difference is -40 dB against its own level; the delay's is -14 dB because the repeats move in time). They need a listen on a real bass, DI and amped, at the low open strings in particular, the same as every change to a pedal (ADR 0004). The tests check the numbers, not the taste.
