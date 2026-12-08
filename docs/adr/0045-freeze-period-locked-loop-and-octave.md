---
status: accepted
---

# A period-locked freeze loop and an octave layer for bass

The **Freeze** pedal holds the last quarter-second and loops it with two sine-squared heads half a loop apart (`effects::Freeze`). On a bass that loop is usually not a whole number of the note's cycles, so the two heads meet out of phase and the held sound ripples, buzzes and clicks, most of all on the low notes. This ADR measures the plugin's freeze, then prototypes the alternatives on sustained notes from 30 to 110 Hz, and recommends a design to approve. The prototypes were test-only in `src/freeze_research.rs`, which is removed now that the design is built (see "What was built").

The rules stay the same: zero added latency, allocation-free `process`, a bit-exact bypass when off, no renamed or reused parameter ids, and every effect voiced for bass (keep the low end, track to 25 Hz).

I did not consult the hardware freeze pedals' sources this session, so the section on them is general knowledge, not checked. Nothing in the numbers below depends on it.

## What was measured

`cargo test --lib freeze_research::report -- --ignored --nocapture` (the prototype, now removed) feeds 2.5 s of a bass note (harmonics 1/k^1.3, k = 1..8) into each engine, switches it to hold, and measures the held sound from 0.5 s to 2.5 s:

- **resid**: what is left after a least-squares fit of the target's 16 harmonics, in dB relative to the held sound. It counts ripple, seams, clicks and inharmonic colour together. A perfect steady tone would read far below -60 dB.
- **ripple**: the spread of one-cycle RMS, in dB.
- **click**: the largest sample step of that residual (absolute, full scale 1).
- **level**: the held sound against the input note, in dB (0 is unity).
- **off**: the largest sample step in the 0.2 s after the switch-off, against the largest step before it. At or below 1 means the switch-off adds no step.

The plugin's engine is run as it is in `effects::Freeze` (dry 0, level 1, the default 300 ms swell). `plugin_hold_is_reproduced_by_the_prototype` checks that the test-only Hann prototype matches it sample for sample (under 1e-4), so the prototype's numbers stand for the plugin's.

### The plugin today (`effects::Freeze`)

| Note | Ripple | Residual | Click | Level |
|---|---|---|---|---|
| 30 Hz | **3.8 dB** | -0.2 dB | 0.0023 | -1.4 dB |
| 41.2 Hz | 1.8 dB | -0.1 dB | 0.0041 | -0.8 dB |
| 55 Hz | 1.4 dB | -0.0 dB | 0.0049 | -0.6 dB |
| 110 Hz | 3.7 dB | -0.2 dB | 0.0086 | -1.4 dB |

The residual is near 0 dB at every note: the held sound is always a loud, bass-like tone with the right harmonics. What is wrong is the ripple. The loop is 12000 samples, so at 30 Hz it holds 7.5 cycles, and the two heads, 6000 samples apart, arrive 270 degrees out of step. Their sum then swells and dips at the loop's rate (a 4 Hz beat). At 110 Hz the loop holds 27.3 cycles, and the mismatch is similar. The step numbers are small: the click is in the ripple, not in a sample-level pop.

## Options measured

### Longer fixed loops

Hann 0.5 s, 1 s and 2 s, the same two-head design with a longer loop:

| Note | Hann 0.5 s | Hann 1 s | Hann 2 s |
|---|---|---|---|
| 30 Hz | ripple 7.4 dB, resid -1.4 dB | resid **-94 dB** | resid **-97 dB** |
| 41.2 Hz | ripple 4.9 dB, resid -0.1 dB | ripple 7.2 dB, resid -0.2 dB | ripple 2.6 dB, resid -3.4 dB |
| 55 Hz | ripple 3.7 dB, resid -0.2 dB | resid -1.4 dB, ripple 7.9 dB | resid **-91 dB** |
| 110 Hz | ripple 8.3 dB, resid -1.4 dB | ripple 0.0 dB, resid -82 dB | resid -85 dB |

The 1 s and 2 s loops look perfect at 30, 55 and 110 Hz, and that is coincidence: those loops hold a whole number of cycles of those notes (30, 60, 55, 110 cycles). At 41.2 Hz, the same length is out of step and ripples. A fixed length cannot be right for every note, so it is not a fix. A 0.5 s loop is worse than the plugin's 0.25 s. Memory grows: 2 s is 375 KB per channel against 47 KB.

### A period-locked loop (recommended)

The loop is `k` whole periods of the note, with `k` chosen so the loop is about a quarter-second (0.25 to 0.27 s). The period is found at switch-on by autocorrelation (`estimate_period`: a 4x decimated normalised autocorrelation over 25 to 400 Hz, the first peak at least 90 % of the highest, then a parabola at full rate). The cycle's first 10 ms is crossfaded into the samples that follow it with sum-to-one weights (cos², sin²). It is read by one head.

| Note | Locked, detected period | Locked, true period (oracle) | Plugin ripple |
|---|---|---|---|
| 30 Hz | ripple 0.0 dB, resid **-91 dB** | -91 dB | 3.8 dB |
| 41.2 Hz | ripple 0.0 dB, resid **-59 dB** | -89 dB | 1.8 dB |
| 55 Hz | ripple 0.0 dB, resid **-54 dB** | -88 dB | 1.4 dB |
| 110 Hz | ripple 0.0 dB, resid **-80 dB** | -80 dB | 3.7 dB |

The ripple is gone at every note. The detector's error costs residual at fractional periods: at 41.2 Hz the period is 1165.05 samples, and a detected period a fraction of a sample off gives -59 dB against -89 dB with the true period. That is still far below anything audible against the held sound, and the true period is not available in the plugin, so the detector's figure is the one to plan for. The level is unity (0.0 dB) against the input, and the switch-off is clean (ratio 0.12 to 0.95).

The loop holds the cycle (12800 to 13300 samples, about 52 KB per channel) and, in this prototype, a 1 s capture ring (192 KB per channel). The plugin only needs the cycle plus enough capture to find the period, so the ring can shrink to about 0.5 s (96 KB).

**The sum-to-one rule matters.** The first version of this prototype used equal-power weights (cos + sin) for the seam. For a periodic loop the tail and the head are the same sound, so those weights swell the seam by up to 3 dB and the ripple came back at 1.2 to 1.8 dB. Sum-to-one weights remove it. Any later change to the seam must keep the weights summing to one.

### Octave layer

The octave reads the same period-locked cycle at 0.5x (an octave down) or 2x (an octave up). Because the cycle is whole periods, the read wraps without a step at any speed.

| Note → target | Locked at 0.5x or 2x (recommended) | Grain 50 ms on the plugin's loop | Grain 100 ms on the plugin's loop |
|---|---|---|---|
| 30 → 15 Hz | ripple 0.0 dB, resid -92 dB | ripple 3.6 dB, resid -0.1 dB | ripple 2.7 dB, resid -0.2 dB |
| 41.2 → 20.6 Hz | ripple 0.0 dB, resid -65 dB | ripple 11.1 dB, click 0.0015 | ripple 2.6 dB, click 0.0021 |
| 55 → 27.5 Hz | ripple 0.0 dB, resid -60 dB | ripple 4.5 dB | ripple 8.1 dB |
| 110 → 55 Hz | ripple 0.0 dB, resid -80 dB | ripple 7.8 dB | ripple 3.8 dB |
| 30 → 60 Hz (up) | ripple 0.0 dB, resid -91 dB | ripple 5.6 dB | — |
| 41.2 → 82.4 Hz (up) | ripple 0.0 dB, resid -53 dB | ripple 3.2 dB, **click 0.091** | — |
| 55 → 110 Hz (up) | ripple 0.0 dB, resid -48 dB | ripple 8.1 dB, **click 0.112** | — |
| 110 → 220 Hz (up) | ripple 0.0 dB, resid -80 dB | ripple 5.8 dB, click 0.018 | — |

The grain octave is the one a designer would reach for first, and it fails: 2 to 11 dB of ripple, and at 2x the grains' phase jumps give clicks of 0.09 to 0.11 (a full-scale pop is 1.0, so these are loud). The period-locked octave is clean in every case, and the lower notes come out no worse than the upper ones.

### Fade-in and fade-out

The swell is the plugin's linear 300 ms, and it is kept. The footswitch's 10 ms ramp is kept too. The switch-off step ratio stays at or below 1 for every design measured, so no design adds a click on the way out. These are steps in samples, not a listening test, and I did not measure a swell curve other than the plugin's.

### Layering

Not prototyped in this round. Layering means capturing again while the loop plays and adding the new capture to the held one, which needs a second loop and its own period lock. I'd treat it as a follow-up ADR once the period-locked loop is built, because it doubles the memory and needs its own tests for the seam.

## Costs

Release build, 48 kHz, one channel, `cargo test --release --lib freeze_research::timing -- --ignored --nocapture`:

| Engine | ns per sample | Switch-on | Held memory per channel |
|---|---|---|---|
| Plugin (`effects::Freeze`) | 19.6 | 1.9 µs | 47 KB |
| Hann 0.5 s / 1 s / 2 s | 16.4 | 32 / 64 / 128 µs | 94 / 188 / 375 KB |
| Locked (oracle period) | 12.4 | 116 µs | 52 KB cycle + 192 KB capture ring (prototype) |
| Locked (detected period) | 12.2 | **2.0 ms** | same |
| Grain (octave) | 43 | 16 µs | 47 KB |

`estimate_period` alone takes 1.9 ms per call on 0.5 s. The prototype's switch-on allocates (the copies and the decimated buffers), which `AGENTS.md` forbids inside `process`. So the detector needs an allocation-free version with scratch buffers made when the pedal is built, and its 2 ms cost has to be checked on a real host. Per sample, the locked loop is cheaper than the plugin's, and the octave costs about the same as the plugin's current loop (12 ns against 43 for the grain octave), so the per-sample cost goes down, not up.

## Recommendation

Approve these changes, to be built in the plugin later:

1. **Period-locked loop.** Replace the fixed 0.25 s loop with `k` whole periods, found at switch-on by the autocorrelation in `estimate_period`, with a 10 ms sum-to-one seam. Fixes the 30 Hz ripple (3.8 dB to 0.0) and the same ripple at every other note. Keep the length near 0.25 s, so the freeze's character does not change.
2. **Octave layer from the same cycle.** Read the period-locked cycle at 0.5x or 2x. It is clean where the grain octave clicks, and cheaper per sample. Offer it as a new control on the Freeze pedal (new parameter ids, added beside the old ones).
3. **Keep** the 300 ms linear swell, the 10 ms footswitch ramp, the dry and level controls, and the bit-exact bypass when off.
4. **Do first, before the switch-on code goes in:** an allocation-free `estimate_period` with its scratch buffers built with the pedal, and a check of the 2 ms switch-on cost in the standalone on a real bass. If that is too slow, compute the period on the editor thread at the moment the user switches on and pass it across (as the NAM engines are passed, ADR 0021), and hold the old loop until it arrives.

Not recommended: a longer fixed loop (it only works for notes whose length happens to fit), and the grain octave (clicks on up-octave and ripple on the rest).

## Limits

- Sustained synthetic notes only: harmonics 1/k^1.3, no pick attack, no decay, no string noise, no fret buzz. A real bass note decays, and a decaying note captured over a loop repeats the decay as a sawtooth in level. The seam crossfade hides most of that, but the note that matters most is a plucked one, and the plugin's behaviour with a decaying note must be listened to on a real bass before the change is approved.
- The residual is measured against a harmonic fit, so it doesn't say how the held sound sounds. The tests check the numbers, not the sound (AGENTS.md).
- The octave is measured on a steady note only; a real octave layer also has to track a changing pitch, which none of these designs does.
- Layering is not measured (see above).

## Next steps

- Approve the recommendation, then build the period-locked loop and the octave in `effects::Freeze`, with the prototype's tests moved into `effects`' test module and the research module removed.
- Listen to the octave and the loop on a real bass, with a plucked note as well as a sustained one.
- Write a follow-up ADR for layering if it is wanted.

## What was built

- **`estimate_period` is allocation-free.** `effects::PeriodFinder` owns its window, decimated and autocorrelation buffers, made when the pedal is built. The decimation follows the sample rate (about 12 kHz for the search), so the cost is the same at 44.1, 48 or 96 kHz. In release on this machine a search takes 0.52 ms (4.6 ms before the inner loop was rewritten with independent lanes). That is inside a buffer, so the ADR's editor-thread fallback is not needed. It has not been timed in a real host on a real bass; check the switch-on in the standalone before release.
- **The period-locked loop.** `effects::Freeze` finds the period at the switch and copies a whole number of periods, about 0.25 s, as the loop. The first 10 ms are crossfaded with sum-to-one weights. The listening ring is 0.5 s per channel, the loop's cycle is copied from it at the switch, and both are made when the pedal is.
- **The octave layer.** A second read head reads the same loop at 0.5x (down) or 2x (up). Two new controls: `freeze_octave` (level, 0 = off) and `freeze_octave_up` (direction). The editor shows an OCTAVE knob and an UP/DOWN footer switch.
- **Kept:** the 300 ms linear swell, the 10 ms footswitch ramp, dry and level, and the bit-exact bypass when off. Nothing is replaced, so no hidden parameter was needed. The grain octave and a longer fixed loop were not built.
- **Tests** moved into `effects`' test module: the period finder on each bass note, the held loop's one-cycle ripple at 30, 41.2, 55 and 110 Hz (under 0.5 dB), the octave layers' periods (down and up), no seam clicks in the octave, and a timing check that prints the search cost (run it with `--nocapture`). The prototype file and its `mod` line are removed.
- **Not measured:** how it sounds on a plucked note, the octave on a changing pitch, and layering. These need listening on a real bass, as the Next steps above say.
