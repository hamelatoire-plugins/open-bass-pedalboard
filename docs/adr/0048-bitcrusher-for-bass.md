---
status: accepted
---

# A bitcrusher that keeps the bass, controls its aliasing, and ends its decays cleanly

The **Bitcrusher** (ADR 0025, copied from Open Bitcrusher) crushes everything above a 2nd-order split at 200 Hz, holds samples through a 4th-order anti-alias low pass, and quantizes mid-tread with no dither. Its Lows control (ADR 0025) puts the bass back clean, and at the default 50 % it keeps half of it. This ADR asks what would make it better for bass: a clean low end that really is clean, less aliasing from the sample-rate reduction, a closer look at how the retro converters sounded, and what happens to the noise floor when a note decays. It is researched and prototyped, not built. The prototype is test-only (`src/crusher_research.rs`), it rebuilds the shipped chain and checks that it matches the shipped `Bitcrusher` (relative mismatch 1e-10), and nothing in the plugin changes.

## Findings

### What the shipped pedal does to a bass

Measured with the prototype's `fit` (a best-fit sine at each tone's frequency: the gain, the phase, and the residual, which is everything the crusher adds that a sine at that frequency doesn't explain). The tone is 0.5 amplitude, 6 bits, 6 kHz hold, mid-tread, 48 kHz host.

| Shipped, Lows 1 | 41 Hz residual | 100 Hz residual | 110 Hz residual |
|---|---|---|---|
| 200 Hz, 2nd-order subtractive split | **-31.2 dB** | -29.3 dB | -28.6 dB |

- **The bass leaks into the crushed path.** At Lows 1 the bass below 200 Hz should pass untouched, but the crushed band is the input minus a 2nd-order low pass. A 2nd-order low pass is flat at DC with a quadratic deviation, so the difference carries about (f/200 Hz)² of the bass: at 41 Hz that's roughly -27 dB, and the crusher then quantizes it. The residual -31 dB at 41 Hz is that leaked fundamental being crushed. It is the one place the "clean low end" promise breaks, and the default 50 % Lows hides it by half.
- **Alias.** A 4.7 kHz tone held at 6 kHz folds to 1.3 kHz at **-20.7 dB** re the input (16 bits, so the quantizer doesn't mask it). That is an inharmonic tone a bass player hears on any harmonic above about 3 kHz.
- **The tail.** At 6 bits the mid-tread quantizer rounds everything below half a step to exact zero. Half a step at 6 bits is 1/64, or -36 dBFS. A 41 Hz note decaying 70 dB over two seconds, at Lows 0, goes to exact zero at **0.86 s**, 1.1 s before the note has finished. That is a hard cut, not a fade. The cut level is -6 dB per bit (about -36 dBFS at 6 bits, about -72 dBFS at 12).
- **Lows 0.5 keeps the tail alive.** With the clean low band on, the decaying note keeps a smooth tail (the last 0.3 s sits at -79 dBFS RMS), so the cut only shows when Lows is down.

### How retro converters sounded

Summarised from the two sources below, and from what I could confirm; where a figure is not confirmed it is marked.

- **E-mu SP-1200** (1987): 12-bit linear, 26.04 kHz. Its character is usually put down to the low rate, the 12 bits, and its analogue filter stages. A CCRMA student project notes that the rate is well below the roughly 40 kHz normally needed to avoid aliasing, and that the input has an anti-aliasing circuit. Users describe the aliasing and imaging as audible, part of the sound ([Wikipedia](https://en.wikipedia.org/wiki/E-mu_SP-1200); [CCRMA](https://ccrma.stanford.edu/~nolting/220c)). The grit is the aliasing that the rate lets through, and that is the opposite of what the shipped pedal does.
- **Akai S950** (1988): variable rate from about 7.5 kHz to 48 kHz, with the filter cutoff set by the record and playback bandwidth to reduce aliasing ([MusicRadar review](https://musicradar.com/news/akai-s950-review)). Sources disagree on the filter: one manual calls it a non-resonant 6th-order Butterworth, another a 2-pole switched-capacitor filter. The 9.5 kHz and 39 kHz rates I was given could not be confirmed, so they are not used here.

Two points carry over. The retro sound is in the **aliasing** the low rate lets through, and in the **filter** that sits after the converter. The shipped pedal does the opposite of both: it filters the alias away. A "retro" setting would have to switch the anti-alias off or move it, and that is a sound choice to judge by ear, which these tests cannot do (see Next steps).

## The prototype

`src/crusher_research.rs` rebuilds the shipped chain as a small mono `Line` with the knobs under study. Each option is run against the shipped one with the same tones:

- **Split:** the shipped subtraction (`Subtract2`), a true 2nd-order high pass on the crushed band (`Highpass2`, its clean band a 2nd-order low pass), or a 4th-order Linkwitz-Riley pair (`Highpass4`: two Butterworth Q 0.707 sections each side). Each at 100, 200 and 300 Hz, and at Lows 0, 0.5 and 1.
- **Aliasing:** an extra 8th-order Butterworth anti-alias (four sections) ahead of the crusher's own 4th-order one, both at 0.45 of the hold rate.
- **Decays:** mid-rise, mid-rise with the DC blocker, TPDF dither, and a gate on the input's envelope (2 ms ramps, 50 ms release, closes at -50 dBFS).
- **Mix:** the dry signal either plain, or taken from the split's own allpass sum (`Highpass4` only, since its low and high bands sum to an allpass).

Run the tables with `cargo test --lib crusher_research -- --nocapture`. The timing is an ignored test, run with `--release --ignored`.

### Split (Lows 1, residual in dB below a pure tone)

| Split, cross | 41 Hz | 100 Hz | 110 Hz | Notes |
|---|---|---|---|---|
| Shipped subtraction, 100 Hz | -31.0 | -27.3 | -26.3 | |
| Shipped subtraction, 200 Hz | -31.2 | -29.3 | -28.6 | the shipped pedal |
| Shipped subtraction, 300 Hz | -32.7 | -30.2 | -30.2 | |
| HP 2nd, 200 Hz | -30.9 | -31.8 | -30.7 | sum of LP and HP is a notch at the split (see Lows 0 below) |
| **LR4 HP, 100 Hz** | **-86.0** | -30.8 | -29.6 | 110 Hz is crushed, 41 Hz is clean |
| **LR4 HP, 200 Hz** | **-95.1** | -33.4 | -33.3 | 41 Hz clean, the split at the bass fundamental's top |
| LR4 HP, 300 Hz | -99.9 | -103.1 | -100.5 | everything under 300 Hz clean |

Going to a true high pass (the HP 2nd rows) doesn't help: its low-frequency leak is still second order. Only the 4th order removes the leak (about 60 dB at 41 Hz). The 100 Hz residual of around -30 dB under the 200 Hz split is the crusher's own quantization noise on the tone, not leakage, so the 4th-order split helps the fundamental far more than the octave above it.

Lows 0 (the whole bass crushed) gives the same residual at every split (about -31 dB at 41 Hz), as it should: the split only matters where some of the bass is kept.

### Phase and the Mix knob

The 4th-order split is an allpass in magnitude but not in phase. At Lows 1, 200 Hz, the output's phase against the input is -177° at 100 Hz (the clean low band is 4th order, and a 4th-order low pass is about -173° at half its cutoff). Mixing that wet signal with a plain dry at 50 % cancels the fundamental:

| Mix 50 %, Lows 1 | 41 Hz gain | 100 Hz gain |
|---|---|---|
| Shipped subtraction, plain dry | +0.1 dB | +0.4 dB |
| LR4 200 Hz, plain dry | -0.4 dB | **-2.8 dB** |
| LR4 200 Hz, dry from the split's allpass | -0.0 dB | **+0.0 dB** |

Taking the dry signal from the split's own allpass sum (low band plus high band, which share that phase) removes the comb. So the 4th-order split is only safe with that change.

### Aliasing

| 4.7 kHz held at 6 kHz, 16 bits | Alias at 1.3 kHz, dB re input |
|---|---|
| Shipped (4th-order anti-alias) | -20.7 dB |
| Plus an extra 8th-order anti-alias at the same cutoff | **-60.8 dB** |

The extra 8th-order section buys 40 dB against the alias at the same cutoff. It also darkens the crushed band above about 2.7 kHz (the cutoff), so this is a trade of top end against the alias, and that trade needs ears.

### Decays (a 41 Hz note falling 70 dB in 2 s, tail = last 0.3 s)

| Option | Tail floor, dBFS | Zero samples | Distinct levels | Last nonzero |
|---|---|---|---|---|
| Lows 0.5, shipped (clean low band on) | -78.7 | 0 % | 14 396 | 2.00 s |
| Lows 0, shipped | -180 (silent) | 100 % | 1 | 0.86 s |
| Lows 0, mid-rise | -36.1 | 0 % | 2 | 2.00 s |
| Lows 0, mid-rise + DC blocker | -36.2 | 0 % | 9 834 | 2.00 s |
| Lows 0, TPDF dither | -36.0 | 74 % | 3 | 2.00 s |
| Lows 0, gate at -50 dBFS | -180 (silent) | 100 % | 1 | 0.86 s |
| Lows 0, TPDF + gate at -50 dBFS | -180 (silent) | 100 % | 2 | 1.25 s |

- The shipped mid-tread cut is a real hard stop, and the gate doesn't change it, since the crusher has already gone to zero by then.
- Mid-rise and dither keep the tail alive, but at a floor of about -36 dBFS, a hiss the same size as the cut level. That is audible on a quiet passage, so it is a trade rather than a fix.
- The DC blocker removes the mid-rise offset (the 2-level DC of the 2-level output), but the floor is still -36 dBFS. The floor is the quantizer's own step noise, not DC.
- A gate with dither ends the tail cleanly at -50 dBFS, after about 1.25 s, instead of letting a hiss run on. It is an end-of-decay control, not a floor fix.

## CPU and latency

- **Latency:** zero for every option. Each is causal (IIR filters, an envelope follower with no look-ahead), so the board reports nothing new. Only the NAM pedal may add latency (ADR 0021).
- **CPU:** the LR4 split adds three biquads per channel (the shipped split is one); the 8th-order anti-alias adds four. The gate adds one envelope and one ramp per sample. Measured timing (release, host, one second of mono, `time_options`) is in the table below.
- **Allocation:** none; everything is fixed arrays of biquads and the existing `Crusher`.

| Option (one second of mono, release build) | ms per second of audio |
|---|---|
| Shipped | 4.96 |
| LR4 split | 6.13 |
| 8th-order anti-alias | 5.52 |
| LR4 + anti-alias + gate | 6.67 |

On this host the shipped chain costs about 0.5 % of one core per channel, and all three options together add about a third more. These are release-build numbers from one machine, so read them as relative.

## Recommendation

1. **Adopt the 4th-order split at 200 Hz, with the dry taken from the split's allpass.** It takes the bass's leak from -31 dB to -95 dB at Lows 1, and a 50 % Mix no longer combs the fundamental. This is the one change that makes "keep the low end solid" true at every Lows setting. It changes the sound of any saved session with Lows below 1, so it needs a listening test on a real bass, and it should either become the new default with the change noted in the release, or go behind a new parameter that keeps the shipped split as the default for saved sessions (AGENTS.md: new controls get new ids).
2. **Adopt the extra 8th-order anti-alias as an option, not a default.** It takes 40 dB off the alias, but at the cost of top end above about 2.7 kHz, which is the crusher's character. Let a listener decide.
3. **Keep the mid-tread quantizer and the tail as it is.** The hard cut at -6 dB per bit is the pedal's real crush character. Dither and mid-rise move the cut into a -36 dBFS hiss, which is a different sound and not an improvement for decays. If a tail control is wanted later, a gate after dither is the least-damaging version.
4. **Retro converters: treat them as a sound to listen for, not to measure.** The SP-1200's grit is the aliasing it lets through, which a bitcrusher with the anti-alias off reproduces. That is a choice of taste and would be a "retro" switch on the anti-alias, not a fix. Not built.

## Next steps

- Listen to the 4th-order split and the extra anti-alias on a real bass, through the standalone, at a few Bits and Rate settings and at Lows 0, 0.5 and 1 (AGENTS.md: the tests check levels and pitch, not how it sounds).
- Decide the default for the split and whether it is a new parameter.
- Test the aligned dry with the Mix knob in the standalone, to check that the allpass is the only phase shift in the path.
- If the retro switch is wanted, prototype the anti-alias as a cutoff knob before deciding.

## What was built

Recommendations 1 and 2 are built in `next`, and recommendation 3 is kept as it was. The prototype is gone: its useful tests are in `src/effects.rs`, and `src/crusher.rs`, `src/quantize.rs` and `src/filter.rs` are unchanged.

- **The split (recommendation 1):** the crush band is now a 4th-order split at 200 Hz (two Butterworth Q 0.707 sections each side), not the 2nd-order subtraction. The new sound replaces the old one, with no switch back, as the release asked. Saved sessions with Lows below 1 sound different, and the release notes should say so.
- **The dry for Mix:** taken from the split's own allpass sum (low band plus high band), so a Mix below 100 % doesn't comb the fundamental. Mix 0 is now the allpass of the input rather than the input itself, which is a phase shift with the same level. It isn't a bypass: Off still is, through the footswitch fade.
- **The 8th-order anti-alias (recommendation 2):** a new control, `alias`, shown as `AA 4TH` / `AA 8TH` on the pedal's footer and off by default. It runs ahead of the crusher's own 4th-order filter at 0.45 of the held rate, and it follows the Rate knob. Its id is `crush_alias`, a new id beside the others.
- **Not changed (recommendation 3):** the mid-tread quantizer and the tail. No gate, dither or mid-rise was added.
- **No control was replaced,** so there is no hidden parameter: the Bits, Rate, Lows, Mix and Level ids are the same, and their meaning is the same.
- **Latency and CPU:** still zero latency. The split adds two biquads per channel over the old single one, and the anti-alias adds four per channel when it is on (the prototype's timing put the split and the anti-alias together at about a third more CPU than the shipped chain, on one host).

The tests are `the_bass_below_the_split_is_clean_at_full_lows`, `the_dry_at_half_mix_keeps_the_fundamental_level`, and `the_extra_anti_alias_cuts_the_alias`, with `lows_keep_a_low_e_through_the_crush` now compared against the same 4th-order split. `cargo test --lib` passes (304 tests), including the bit-exact bypass, the no-allocation check and the no-NaN check at the extremes.

Not done: listening on a real bass, through the standalone, at a few Bits and Rate settings and at Lows 0, 0.5 and 1. The tests check levels and pitch, not how it sounds (AGENTS.md). The editor's footer switch is also not yet checked at the minimum size.

## Sources

- [E-mu SP-1200, Wikipedia](https://en.wikipedia.org/wiki/E-mu_SP-1200): 12-bit, 26.04 kHz, and the production history.
- [CCRMA student project on the SP-1200 (nolting/220c)](https://ccrma.stanford.edu/~nolting/220c): the rate against the 40 kHz aliasing requirement, and the input's anti-aliasing circuit.
- [Akai S950 review, MusicRadar](https://musicradar.com/news/akai-s950-review): the variable rate range, and the filter's aliasing behaviour.
- The Linkwitz-Riley and Butterworth section Qs are standard filter design (the Butterworth Qs for 4th and 8th order, and two Q 0.707 sections for the LR4 pair), and the tables above are the prototype's own measurements.
