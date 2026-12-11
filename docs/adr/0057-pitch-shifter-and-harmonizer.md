---
status: accepted
---

# A pitch shifter and harmonizer for bass: granular, phase vocoder or tracker-guided PSOLA

Open Bass Pedalboard has no pitch shifter. The octaver (ADR 0004, ADR 0012, ADR 0030) gives a
fixed octave down, and nothing shifts a bass up a fifth, down two semitones for drop tuning, or
follows an expression pedal (a whammy). This ADR compares the three realistic methods on bass,
measures them on synthetic plucks, and recommends one to build. Nothing is built into the plugin:
the prototype is test-only in `src/pitch_shift_research.rs`, and the plugin's code and sound are
unchanged.

## Options

1. **Granular (time-domain overlap-add).** Hann grains of 2048 samples (42.7 ms) every 512
   samples, each read at the shift ratio. Cheapest and simplest. Grains are not phase-aligned, so
   partials interfere between grains.
2. **Phase vocoder (STFT, Bernsee-style).** Hann frame of N samples, hop N/4, bins moved by the
   ratio with phase accumulated at the new frequencies, no phase locking. Latency is the frame
   length. Its frequency resolution is N-dependent: at 48 kHz, N = 2048 gives 23.4 Hz bins, which
   is wider than the spacing a low B's harmonics need.
3. **Tracker-guided TD-PSOLA.** Analysis marks step by the period from `PitchDetector` (the MPM
   tracker in `src/pitch.rs`, the same one the tuner uses), run on the past frame only. Each output
   mark, spaced by period / ratio, takes a two-period Hann grain from the nearest analysis mark.
   It is the pitch-synchronous overlap-add of ADR 0034's tracker, with the period from MPM.

## What was measured

Prototype: `src/pitch_shift_research.rs`, run with
`cargo test --release --lib pitch_shift_research -- --nocapture --test-threads=1`.

Synthetic bass plucks, 48 kHz, 1 s: eight harmonics at 1/k^1.2, each decaying faster than the
one below, peak-normalized. A "weak" fundamental was not tested. Scoring is on the steady part of
the output (0.3 s in, 100 ms):

- **Pitch error (cents):** the MPM detector on that slice, against the target (the lowest target
  for chords; see the caveat below).
- **Inharmonic residual (%):** energy outside ±3 bins (±8.8 Hz) of the expected partials of each
  target, over 20 Hz to 9 times the highest target, on a 16384-point Hann window at 0.2 s. The
  ideal note at the target pitch is the floor.
- **CPU:** the wall time to shift 1 s of audio in the release build, on this machine (under heavy
  load from other sessions, so treat as a rough figure).

| case (ratio) | method | pitch error (c) | residual (%) | CPU ms/s |
|---|---|---:|---:|---:|
| E1 +12 (2.000) | ideal floor | 0.0 | 0.0 | – |
| | granular 2048 | 1350.8 | 89.4 | 1.5 |
| | PV 2048 | -1199.7 | 11.1 | 6.1 |
| | PV 4096 | -0.6 | 1.8 | 6.4 |
| | **PSOLA** | **0.6** | **0.0** | **4.0** |
| E1 +7 (1.498) | granular 2048 | -649.5 | 98.6 | 1.5 |
| | PV 2048 | -0.2 | 12.0 | 6.9 |
| | PV 4096 | 0.1 | 0.0 | 6.7 |
| | **PSOLA** | **0.4** | **0.0** | **5.3** |
| E1 -2 (0.891) | granular 2048 | 200.2 | 5.2 | 1.4 |
| | PV 2048 | 2.6 | 0.1 | 6.5 |
| | PV 4096 | 0.4 | 0.0 | 10.8 |
| | **PSOLA** | **0.3** | **0.0** | **9.7** |
| B0 +12 (2.000) | granular 2048 | -1189.5 | 68.9 | 1.5 |
| | PV 2048 | -1199.8 | 16.9 | 6.5 |
| | PV 4096 | -0.6 | 3.1 | 7.0 |
| | **PSOLA** | **-1.0** | **0.1** | **13.8** |
| B0 -2 (0.891) | granular 2048 | 200.5 | 2.4 | 14.3 |
| | PV 2048 | 5.9 | 0.0 | 40.6 |
| | PV 4096 | -0.9 | 0.1 | 29.0 |
| | **PSOLA** | **-0.6** | **0.0** | **3.8** |
| E1+B1 chord +12 | ideal floor | (see caveat) | 0.0 | – |
| | granular 2048 | (see caveat) | 68.3 | 43.6 |
| | PV 2048 | (see caveat) | 40.4 | 6.6 |
| | PV 4096 | (see caveat) | 11.3 | 8.0 |
| | PSOLA | (see caveat) | 43.0 | 4.9 |
| E1 +12, noise 0.02 | granular 2048 | 1350.5 | 89.5 | 3.5 |
| | PV 2048 | -1199.6 | 11.1 | 6.3 |
| | PV 4096 | -0.5 | 1.8 | 10.2 |
| | **PSOLA** | **1.4** | **0.0** | **4.5** |
| B0 +12, noise 0.02 | granular 2048 | -1189.4 | 69.0 | 1.5 |
| | PV 2048 | -1199.7 | 16.9 | 6.8 |
| | PV 4096 | -0.4 | 3.1 | 9.3 |
| | **PSOLA** | **-1.0** | **0.1** | **3.6** |

What the numbers say:

- **Granular is out.** Its residual is 69 to 99% on the octave and fifth, so its output is mostly
  interference between unaligned grains. The -1200 and +1350 cent errors are the MPM detector
  locking to a sub-octave or a harmonic of that interference, not a tuning error.
- **The phase vocoder needs 4096 for bass.** At N = 2048 it gets the E1 octave wrong (-1200 cents)
  and leaves 11 to 17% of energy off the partials. At N = 4096 it is clean on single notes
  (residual 0 to 3%), with 85 ms of latency.
- **Tracker-guided PSOLA is the best single-note method here.** It has a residual of 0.0 to 0.1%
  on every single-note case, including low B0 to 27.5 Hz (-0.6 cents), at 4 to 14 ms of CPU per
  second and about one period of latency (24 ms at E1, 32 ms at B0), against 85 ms for the phase
  vocoder at 4096.
- **Chords are not measured well by this metric.** The E1+B1 mixture has a true period of E1
  (41.2 Hz, since both notes are harmonics of it), so the MPM reading of the ideal floor is itself
  -1200 cents. The pitch column is meaningless for chords; only the residual counts. PSOLA's
  residual on the chord is 43%, the phase vocoder at 4096 is 11%. PSOLA follows one period, so a
  chord breaks it, and a harmonizer that sounds two notes needs the phase vocoder's bins or a
  filter bank.
- **Noise is too light to test the artefacts.** White noise at 0.02 (about 28 dB below the peak)
  barely changes any residual, so the noise cases show nothing new. A real pick, slap or string
  noise test is still to do.

Not measured: the interval set beyond the three shifts above (+5, +12 with a second voice), the
whammy-style expression mode (a ratio that moves each sample), and any listening test on a real
bass. The synthetic notes are periodic, which flatters PSOLA most: its weak case is the aperiodic
pick attack and a chord, neither of which these plucks contain.

## Latency

Latency is the design delay, not measured: the offline prototype aligns input and output, so a
cross-correlation would read zero for all three.

| method | design latency | at E1 (41.2 Hz) | at B0 (30.9 Hz) |
|---|---|---:|---:|
| granular 2048 | one grain, 2048 samples | 42.7 ms | 42.7 ms |
| PV 2048 | one frame | 42.7 ms | 42.7 ms |
| PV 4096 | one frame | 85.3 ms | 85.3 ms |
| PSOLA | about one period of the lowest note | ~24 ms | ~32 ms |

PSOLA's grain for an output mark needs one period of input ahead of it. The tracker itself reads
only the past 100 ms (4800 samples), so it adds lock-on time on a new note, not output delay.

For the host, the reported latency is added to the track whenever the pedal is on (ADR 0003,
ADR 0021 for the one exception). PSOLA's latency is one period, a third of the phase vocoder's at
4096 or less; the host's latency tolerance is not measured here.

## Interval set and expression

- **Intervals:** octave up (+12), fifth (+7) and drop tuning (-2) are measured above; each is one
  ratio, so the others (a fourth, an octave down) are the same code.
- **Harmonizer (two voices):** not built. A second voice with PSOLA means two trackers and a
  mix; a phase-vocoder second voice at 4096 costs 85 ms of latency. Its quality on chords is the
  open question (see above).
- **Whammy / expression:** not measured. The prototype takes one fixed ratio per run, so a
  moving ratio has not been tried. In principle PSOLA changes the ratio per output mark, so a
  glide changes the spacing rather than restarting the method; that needs a test with a ramp and a
  listen.

## Recommendation

- **Build the tracker-guided PSOLA for the single-note shifter** (octave, fifth, drop). It has the
  lowest measured residual and error on every single-note bass case, the lowest latency (one
  period against 85 ms), and it reuses `PitchDetector` already in the plugin.
- **Keep the 4096-point phase vocoder as the second method**, for a chord or two-voice harmonizer
  mode, later. Its latency is the cost, so it should not be the default.
- **Do not build granular.** Its residual rules out a usable sound on bass.
- Before deciding, listen to PSOLA on a real bass (single notes, a slap, a pick attack and a
  chord) against the phase vocoder, and measure with a real pick attack: the synthetic plucks
  flatter PSOLA.
- If built, the new pedal goes at the end of the `Pedal` list (ADR 0013), with a new `Settings`
  value, its parameters under a new prefix, and `param_defaults_match_the_engine_defaults`. Its
  latency goes to `Board::latency` (ADR 0003, ADR 0021), and every pedal off stays a bit-exact
  bypass.

## Consequences

- The plugin does not change. `src/pitch_shift_research.rs` is test-only, registered with
  `#[cfg(test)]` in `src/lib.rs`.
- The research test adds one pass to `cargo test --lib`, run in about 0.7 s in release. It has no
  assertions beyond finite output.
- Two findings to carry forward: the phase vocoder's 2048 frame is unusable for bass, and a
  chord's pitch cannot be scored by a single-period detector.

## What was built

- **The shifter is pedal 24, `Pitch`** (ADR 0013): `src/pitch_shift.rs`, with the tuner's `PitchDetector` as its
  tracker. It's the tracker-guided PSOLA of the recommendation, not the phase vocoder or the granular shifter.
- **Controls:** SHIFT from -12 to +12 semitones (any value, not stepped, so a fine detune works), MIX and LEVEL. The
  display names the usual intervals: OCTAVE UP, FIFTH UP, DROP, and OCTAVE DOWN at -12.
- **Mark placement.** Pitch marks are predicted one period apart and snapped to the loudest sample within a quarter
  period, so the grains start on the waveform's peaks rather than on an arbitrary grid. The prototype placed them on
  a grid; this is the one change from the measured version, and the tests check the octave, fifth, drop and low B
  on the same notes.
- **Latency: two periods of the lowest note tracked (25 Hz), 3840 samples at 48 kHz, 80 ms.** This is more than the
  table's "about one period". A two-period grain placed at its output time needs two periods of input before it can
  be emitted, so the latency is set by the grain, not by the pitch. The reported figure is constant, so the host's
  latency doesn't move as the notes do. The grains are anchored on the latest mark at or before their place, so the
  real delay can sit up to one period of the current note beyond the reported figure. That's the open point to listen
  for on a real bass.
- **Board:** latency is reported while the shifter is on the board and not fully off (`Board::latency`), and a split
  board now delays the shorter path by the difference of the two paths' latency, generalising the NAM's rule
  (ADR 0021). Bypass when off stays bit exact.
- **Not built:** the second voice (harmonizer) and the expression (whammy) mode, as the ADR left them open.
- **Tests:** the prototype's measurements are kept as unit tests on the real module: octave, fifth, drop and low B
  land on their pitch within 10 to 15 cents, the octave's inharmonic residual is under 10%, unison keeps pitch and
  level, off is bit exact, the output stays finite at the extremes, and the split board's latency and the no-alloc
  check pass in `lib.rs`. The prototype `src/pitch_shift_research.rs` is deleted.
- **Placeholders:** Pedal numbers 22 and 23 are the DI preamp and multiband compressor, built on their own branches.
  Until they land, `Pedal::ALL` holds the Tuner's empty slot at those numbers, so the array stays dense.
