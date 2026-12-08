---
status: accepted
---

# Bass synth tracking and sound: research and a recommendation

The synth (ADR 0018) follows a bass note from its zero crossings and plays an oscillator through a
peak-swept filter. It works on steady, clean notes. This ADR asks how it could track bass notes
better, and sound more like a bass synth pedal or a classic mono synth, and measures the options
before anything is built. The prototypes were test-only in `src/synth_research.rs`; that file is
gone now, and the built tracker is in `Synth` (`src/effects.rs`). See "What was built" below.

## What was built

- **Option 2, the hybrid tracker.** `Synth` takes its pitch from zero crossings for the first
  period, then from an MPM check (window of six periods of the zero-crossing pitch, 512 to 1024
  decimated samples, clarity 0.9) with the sub-octave guard on the MPM pick. It runs every 10 ms
  rather than 5 ms (the ADR's first option for CPU). The MPM buffers are allocated in `Synth::new`,
  and the lag energies use prefix sums, so `process` allocates nothing and adds no latency.
- **Measured CPU** (release, this machine, scalar, no SIMD or FFT): about 22 ms of CPU per second
  of audio for the MPM check, against 67 ms/s for the 5 ms version. The zero-crossing tracker
  is unchanged. An FFT-based NSDF would cut this further; not done.
- **The default sound changes**: the weak fundamental no longer plays an octave up. There is no
  switch back to the old tracker; `Synth` has no new control, and no parameter id or `Pedal`
  number changed.
- **Tests** (`effects::tests`, moved from the prototype): a weak E1 and B0 fundamental have no
  steady glitch or octave errors from 100 to 350 ms; plucks and a melody have none either; the
  first pitch of a pluck arrives within about one period. They check the tracker's pitch before
  the oscillator's glide (`Synth::tracked_hz`), as the measurements above did. The 4 ms glide
  still takes about 13 ms to slide an octave, so the audible pitch lags a little on a fix.

## Not built

- **Option 4, the ladder filter mode.** The ADR says to add it only after it has been listened to
  on a real bass, and nobody has done that yet. It is not in the plugin.
- **Option 5, oscillator drift, hard sync and envelope retrigger.** The ADR says to prototype and
  measure these first. That has not been done.
- **The first note.** As the ADR says, no faster lock is promised: the first pitch still comes
  about one period after onset.
- **Listening.** The tests check pitch and octave errors, not how it sounds on a real bass.

## What was measured

Synthetic plucks, not a real bass. Each note is eight harmonics with `1/k^tilt` levels, each
decaying faster than the one below, after a silence of 0.2 s. A "weak fundamental" note has its
first harmonic at a quarter of the second, as on a weak low string. Run with
`cargo test --release synth_research -- --nocapture --test-threads=1`.

- **Lock**: the first time the tracked pitch is within 30 cents for 10 ms, from the note's onset.
- **Error** at 10, 20, 30 and 50 ms after onset, in cents.
- **Glitch %** and **octave %**: the share of frames 100 to 350 ms into the note that are more
  than 50 cents, or more than an octave (600 cents), off.

Current tracker (`Synth`, read per sample, so it includes its 4 ms glide):

| note | lock | 10 ms | 20 ms | 30 ms | 50 ms | glitch % | octave % |
|---|---|---|---|---|---|---|---|
| E1 pluck, 41.2 Hz | 55 ms | 500 | 500 | 141 | 96 | 0 | 0 |
| A1 pluck, 55 Hz | 0 ms | 0 | 6 | 122 | 7 | 0 | 0 |
| B0 pluck, 30.87 Hz | 70 ms | 1000 | 1000 | 1000 | 47 | 0 | 0 |
| E1 harmonic-heavy | 55 ms | 500 | 500 | 138 | 103 | 0 | 0 |
| E1 slap | 55 ms | 500 | 500 | 143 | 94 | 0 | 0 |
| B0 slap | 70 ms | 1000 | 1000 | 1000 | 43 | 0 | 0 |
| **E1 weak fundamental** | **never** | 500 | 860 | 1145 | 1151 | **100** | **100** |
| **B0 weak fundamental** | **never** | 1000 | 1005 | 1013 | 1238 | **100** | **100** |

The errors at 10 to 30 ms on the plucks are the start: the tracker is at its 55 Hz default
until the first period is measured. The 1000 cents on B0 is that default against 30.87 Hz.

The weak-fundamental notes are the real failure. The second harmonic is the strongest, so the
zero crossings count two per period and the tracker plays an octave high for the whole note
(about 80 Hz for E1, about 61 Hz for B0). The melody test (E1, A1, B0, E1, 0.8 s each) gave no
octave or glitch errors on the plucked notes.

Hybrid prototype (zero crossings for the first period, then MPM when it is confident, with a
sub-octave guard on the MPM pick). Its final form has the MPM window at six periods of the
zero-crossing pitch, between 512 and 1024 samples:

| note | lock | 10 ms | 20 ms | 30 ms | 50 ms | glitch % | octave % |
|---|---|---|---|---|---|---|---|
| E1 pluck | 50 ms | 500 | 500 | 98 | 98 | 0 | 0 |
| A1 pluck | 0 ms | 0 | 132 | 132 | 1 | 0 | 0 |
| B0 pluck | 66 ms | 1000 | 1000 | 1000 | 74 | 0 | 0 |
| E1 harmonic-heavy | 50 ms | 500 | 500 | 105 | 105 | 0 | 0 |
| **E1 weak fundamental** | **75 ms** | 500 | 955 | 1253 | 1146 | **0** | **0** |
| **B0 weak fundamental** | **100 ms** | 1000 | 1013 | 1013 | 1242 | **0** | **0** |
| E1 slap | 50 ms | 500 | 500 | 95 | 95 | 0 | 0 |
| B0 slap | 66 ms | 1000 | 1000 | 1000 | 70 | 0 | 0 |

The melody gives 0 glitch and 0 octave errors for both trackers in the steady part of each note.

What this shows:

- **The first note is not improved.** Zero crossings need two upward crossings to measure a period, so
  the first pitch arrives about one period and a half after onset (about 50 to 55 ms for E1, 66 to 70 for
  B0). MPM needs a window of several periods, so it can't beat that on the first note. The first-note delay
  is set by the period, not the algorithm.
- **The octave guard fixes the weak fundamental.** A window that is too short to hold the fundamental's
  lag (an early version sized the window from the zero-crossing pitch, which was an octave high) never
  recovers. With the window fixed, MPM with the guard locks at 75 ms and has no steady octave errors.
- **The guard applied to zero-crossing candidates breaks the A1 onset** (1332 cents at 20 ms, while the
  onset is in the window), so it is applied only on the MPM path. In that version the zero-crossing octave
  error holds for the first 50 to 100 ms of a weak note.

### Ladder filter against the SVF

A four-pole ladder with per-stage `tanh` and a one-sample feedback delay (no oversampling), against
the SVF `Synth` uses, on a 55 Hz saw at 300 Hz with resonance 2.5 (the ladder's k) and 3 (the SVF's
Q). Levels are in dB relative to the first harmonic:

| drive | filter | h2 | h3 | h4 | h5 | h6 | h7 | h8 |
|---|---|---|---|---|---|---|---|---|
| 0.5 | SVF | −5.2 | −7.0 | −6.8 | −5.1 | −8.6 | −15.2 | −20.7 |
| 0.5 | ladder | −4.9 | −6.2 | −4.2 | −3.4 | −14.3 | −21.8 | −28.0 |
| 2 | ladder | −5.1 | −6.6 | −5.7 | −8.6 | −25.0 | −42.4 | −35.6 |

The ladder rolls off faster above about 300 Hz and gets darker, not brighter, as the drive rises: its
harmonics above the fifth fall well below the SVF's. It self-oscillates stably at k = 3.9 (impulse
peak 0.12, bounded over 1 s). Its level at the same cutoff is about 10 dB lower, so a fair comparison
needs a gain match. Whether it sounds more like a Moog is a listening question this measurement does not
answer.

## CPU (release, this machine, naive code, not SIMD)

| part | cost |
|---|---|
| `Synth` tracker | 3 to 6 ms of CPU per second of audio |
| hybrid (MPM every 5 ms, window 512 to 1024) | about 67 ms/s |
| ladder | about 4.8 ms/s (SVF 0.4 ms/s) |

The hybrid is the expensive part. The NSDF is O(window²) per check. An FFT-based NSDF, or a check every
10 ms, would bring it down. Neither is measured yet, so the 67 ms/s figure is the one to plan
against.

## Sources

I looked these up in this session. Where I only read a summary or a secondary page, I say so.

- de Cheveigné and Kawahara, "YIN, a fundamental frequency estimator for speech and music", JASA
  111(4), 2002: the cumulative mean normalised difference, which stops a detector choosing the
  zero-lag dip. [PDF](https://cagnazzo.wp.imt.fr/files/2013/05/2002_JASA_YIN.pdf). I read secondary
  descriptions of the equations, not the paper's text.
- McLeod and Wyvill, "A smarter way to find pitch", ICMC 2005: the normalised square difference and
  the key-maximum rule (the first peak at 93 % of the highest), which the hybrid's MPM follows. I
  read summaries. McLeod's 2008 Otago thesis covers it in depth:
  [PDF](https://www.cs.otago.ac.nz/graphics/Geoff/tartini/papers/Philip_McLeod_PhD.pdf).
- Nam, Välimäki, Abel and Smith, "Efficient antialiasing oscillator algorithms using
  digital waveguides", DAFx-09: alias-free oscillators, including BLIT and BLEP.
  [PDF](https://mac.kaist.ac.kr/pubs/jnam-dafx09.pdf). Not read in full.
- Timoney, Lazzarini, Hodgkinson, Kleimola, Pekonen and Välimäki, DAFx-12: virtual analogue hard sync
  via Fourier series; the paper notes sync was first used against the drift between analogue
  oscillators. [PDF](https://mural.maynoothuniversity.ie/id/eprint/4121/1/dafx12_submission_37.pdf). Not
  read in full.
- Kleimola, Lazzarini, Timoney and Välimäki, SMC 2010: phase shaping with single-oscillator hard sync
  and polyBLEP: [PDF](https://mural.maynoothuniversity.ie/4100/1/SMC2010.pdf). Not read in full.
- Zavalishin, "The Art of VA Filter Design", rev. 2.1.0: the zero-delay (TPT) method and a ladder
  chapter. [PDF](https://www.native-instruments.com/fileadmin/ni_media/downloads/pdf/VAFilterDesign_2.1.0.pdf).
  I read only the table of contents and forum discussion of it; the ladder derivation is not checked here.
- Boss SYB-5 and Electro-Harmonix Bass Micro Synth tracking: reviews and forum posts only, no measurements.
  They say the SYB-5 is weak on the low E and lower strings and the Micro Synth is the benchmark. I found
  no manufacturer specification or measured latency.

**Not sourced here:** the sound of the classic voices (303-style squelch, a Minimoog bass, sub-octave
stacks) and oscillator drift as used in those synths are from my own knowledge, not from a source
checked in this session. Treat them as hypotheses to listen to.

## Options

1. **Keep `Synth`'s tracker and add a sub-octave check** (the guard, without MPM). Cheap, but needs a
   guard that works from zero-crossing data, and the one version tried broke the onset.
2. **Hybrid tracker, MPM when confident, guard on the MPM pick.** Fixes the weak-fundamental octave
   error (100 % to 0 % in the steady note) and keeps the first-period behaviour of zero crossings. Costs
   about 67 ms/s CPU as written, and about 50 to 100 ms to settle on a weak note.
3. **A better pitch detector everywhere (YIN or MPM only).** Simpler, but every option measured above
   needs the period first, so it is no faster on the first note and it costs more than the zero crossings.
4. **Tanh ladder as an extra filter mode.** Measured darker, stable at self-oscillation, about 10x the
   SVF's CPU. Its sound has to be judged by ear. Only as a new parameter beside the SVF.
5. **Oscillator drift and hard sync, envelope retrigger on note change.** Not prototyped in this
   session; see the next steps.

## Recommendation

- **Build option 2**, with the MPM window and guard as measured, and with the MPM check every 10 ms or
  computed with an FFT, to bring CPU down before it ships. This fixes the octave error on weak fundamental
  notes, which is the largest measured gap, and adds no latency (the MPM uses only past samples).
- **Do not promise a faster first note.** On a low E the period sets it at about 50 ms, and that is the
  floor for any period-based tracker here. The tracker should lock on the first period, as now.
- **Keep the ladder as an optional new mode** only after it has been listened to on a real bass against
  the SVF. Give it a new `Synth` parameter id, not a change to the SVF, and add it beside the eleven voices
  rather than in place of one.
- **Test drift, sync and retrigger next**, in their own prototypes, before deciding them.

Every change keeps the current parameter ids and the eleven voices' ids. Any new control gets a new id
(ADR 0013), no `Pedal` number changes, and `process` stays allocation-free and bit-exact when the
synth is off (AGENTS.md). The hybrid's MPM buffers and FFT plans must be allocated when the synth is
built, not in `process`.

## Renders

Written to the research session's scratch folder, not committed (30-second-free, 0.8 s per note, 48 kHz mono):

- `renders/before_synth_voice0.wav`:
  the real `Synth`, voice 0, on E1 A1 B0 E1 plucks.
- `...\renders\before_zc_track_svf.wav`: a sawtooth voice driven by `Synth`'s zero-crossing pitch,
  through the SVF.
- `...\renders\after_hybrid_track_svf.wav`: the same voice driven by the hybrid's pitch, through the SVF.
- `...\renders\after_hybrid_track_ladder.wav`: the hybrid's pitch, through the ladder.

Listen on a real bass before deciding anything here. The tests check pitch and level, not how it sounds.
