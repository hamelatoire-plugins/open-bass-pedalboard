---
status: accepted
---

# Tuner for bass: stiff strings read sharp, and a stretch fit fixes it

This records a research pass on the built-in tuner (ADR 0026): how fast it tracks, how steady it is on a low B (30.87 Hz) and a drop tuning, what it reads on a stiff string, the display, the reference pitch, a decaying note and the mute. The measurements come from a test-only prototype, `src/tuner_research.rs`, registered in `src/lib.rs` under `#[cfg(test)]`. Nothing in the plugin changed. Run them with `cargo test --lib tuner_research -- --nocapture`.

## Result in one paragraph

The shipped tracker (`src/pitch.rs` and `src/analyzer.rs`, unchanged) is steady and fast on clean and ideal-harmonic notes, and it locks within 50 to 83 ms. But it reads a stiff bass string **sharp**: about 2.4 cents per 1e-4 of string stiffness B (the inharmonicity coefficient). At B = 2e-4 it reads 4.9 cents sharp, far outside the ±0.5 cent target. The cause is that the autocorrelation locks to the spacing of the stretched upper partials, not the fundamental. A stretch fit over one longer spectrum recovers the fundamental to within 0.03 cents on the same signals. I recommend adding it for the cents readout, keeping the shipped tracker for the fast needle. **The stiffness values are an assumption**, not measured on real strings (see Caveats), so the size of the problem on a real bass is not yet known.

## What was measured

The harness re-implements the tracker with its parameters exposed. Variant V0 must match `Analyzer` sample for sample, and does (`variant_zero_matches_the_shipped_analyzer`, within 1e-3 Hz). Signals are at 48 kHz, mono:

- **Pluck:** harmonic k at 1/k, the fundamental at 0.4 against the rest (the ADR 0034 profile: the fundamental is weaker than the second harmonic).
- **Realistic string:** the same, with stretched partials f_k = k f sqrt(1 + B k²), plus white noise at -30 dB against the signal's RMS.
- Frequencies: 30.87 Hz (low B), 36.71 Hz (drop D), 41.20 Hz (E1), 55.00 Hz, 82.41 Hz.

Variants (the frame is the analysis window, 100 ms at 48 kHz for V0):

| | Frame | Hop | Median |
|---|---|---|---|
| V0 shipped | 4800 | 800 (60 Hz) | 5 |
| V1 short frame | 3200 | 800 | 5 |
| V2 median of 3 | 4800 | 800 | 3 |
| V3 faster analysis | 4800 | 480 (100 Hz) | 5 |
| V4 long frame | 9600 | 800 | 5 |
| V5 median of 9 | 4800 | 800 | 9 |

### Accuracy on clean and ideal signals

Steady, 1.0 to 2.5 s, mean |error| in cents, for all six variants on all five frequencies: **0.00 cents** on the pluck and within 0.01 cents on the pure sine. The ideal harmonics don't separate the variants. This is why the stiffness test matters.

### Accuracy on a stiff string (the finding)

Mean signed error in cents, V0 (shipped) and option S (the stretch fit, below), 1.0 to 2.5 s, on the five frequencies:

| B | V0 | S |
|---|---|---|
| 0 (control) | -0.02, -0.01, +0.00, -0.00, -0.01 | -0.01, +0.02, +0.03, +0.00, +0.00 |
| 1e-4 | +2.44, +2.44, +2.43, +2.43, +2.45 | -0.00, +0.02, +0.02, -0.01, +0.02 |
| 2e-4 | +4.90, +4.89, +4.92, +4.91, +4.88 | -0.00, +0.02, +0.02, -0.01, +0.02 |
| 5e-4 | +12.14, +12.13, +12.11, +12.12, +12.12 | +0.00, +0.06, +0.01, -0.00, +0.01 |

The error does not depend on the frequency, only on B, because stiffness shifts partial k by a fixed fraction for a given k. The same bias is in every variant (V1 to V5 all read +4.9 cents at B = 2e-4), so no tracking choice removes it. Adding the offset check (strings set +0.5 and -0.5 cents off) confirms the tracker follows the true pitch and adds the same constant. The needle reads the stiffness, not the fundamental.

Option S is the stretch fit: find each partial k near k × guess in a 0.4 s Hann-windowed spectrum zero-padded four times, refine by parabolic interpolation, and fit (f_k / k)² = f0² (1 + B k²) by least squares on x = k², y = (f_k/k)². The intercept is f0², so the stretch is fitted out. It returned the fundamental to within 0.03 cents at every B and frequency tested.

### Tracking speed

Lock from silence, ms to within 5 cents (the value to 1 cent is in the report and is within a few ms of it):

| | 30.87 | 36.71 | 41.20 | 55.00 | 82.41 |
|---|---|---|---|---|---|
| V0 shipped | 83 | 83 | 83 | 67 | 50 |
| V1 short frame | 67 | 67 | 50 | 50 | 50 |
| V2 median of 3 | 83 | 83 | 83 | 67 | 50 |
| V3 100 Hz | 70 | 80 | 80 | 60 | 40 |
| V4 long frame | 100 | 83 | 83 | 67 | 50 |
| V5 median of 9 | 83 | 83 | 83 | 67 | 50 |

String change, from E1 (41.20) to B0 (30.87) and to D1 (36.71), ms to within 5 cents of the new note: V0 100 ms, V1 67 ms, V2 100 ms, V3 100 ms, V4 183 ms, V5 100 ms. The shipped median reset works: a jump of more than a semitone clears the window.

So the lock is 50 to 100 ms at V0. Shorter frames (V1) gain about 16 ms, and a longer frame (V4) costs about 80 ms. The median length changes only the lock, not the steady value.

### Decaying note

Pluck on E1 with a 0.25 s amplitude decay. The signal falls below -55 dBFS (the gate, over a 100 ms frame) at 1.100 s. V0's last reading is at 1.133 s: the median holds the note for four misses after the gate. There are no dropouts before the gate in any variant, and the largest error before the gate is 0.03 cents for V0. Nothing needs a hold control for a plain decay.

### Mute

The mute is a 10 ms fade on the board (`Fade`, the existing test `the_tuner_is_built_in_and_needs_no_slot` checks the output is silent once it is through). The tuner analyses the input before the mute, so the mute adds no latency. Nothing here changes it.

### Strobe or needle

The arithmetic in the report: a 0.5 cent error gives a beat of 0.0089 Hz on the 30.87 Hz fundamental (112 s per beat) and 0.0713 Hz on its 8th harmonic (14 s per beat). A strobe needs several seconds of steady pitch to show a 0.5 cent error at any harmonic a bass player can read, and at the fundamental it would take minutes. A needle with a numeric readout to 0.1 cent is the more useful display.

### Reference pitch

The display is hard-coded to A4 = 440 Hz. A reference of 442 Hz shows a 440 Hz note at -7.85 cents, 432 Hz shows +31.77 cents. A reference control from 430 to 450 Hz is a one-line change in the display, not in the detector.

### CPU

Debug build, one `detect` call (the release build was not timed):

- V0 (4800): about 2.5 to 3.9 ms per call; at 60 calls per second, about 15 to 24 % of a core in debug.
- V1 (3200): about 1.5 to 2.3 ms; V2 and V5 the same as V0; V3 (100 Hz) about 2.4 to 4.3 ms per call, 24 to 43 % of a core in debug; V4 (9600): about 4.9 to 7.4 ms.
- Option S on a 0.4 s window: about 16 ms per call in debug, run about twice a second in a prototype.

Debug numbers exaggerate the cost by a large factor, so they are for comparing variants, not for a budget. A release timing is needed before any option goes in (`cpu_with_every_effect_on` covers the board).

## Options compared

- **Keep the tracker as it is.** Steady and fast on clean notes. It reads a stiff string sharp by the amount of its stiffness: a real problem for the ±0.5 cent target and for a player who trusts the readout.
- **Shorter frame (V1).** About 16 ms faster to lock, no measured change in steady accuracy. It needs a real-bass check at 25 Hz noise before it is worth the risk.
- **More analyses per second (V3).** About 20 ms faster to lock for twice the cost. Not worth it.
- **Longer frame (V4).** Slower to lock by about 80 ms and no better on these signals. Rejected.
- **Median of 3 or 9 (V2, V5).** Changes the lock by a few ms. No steady change. Keep 5.
- **Stretch fit (option S) for the cents readout.** Removes the stiffness bias on every signal tested (0.03 cents at most). Costs an FFT of four times a 0.4 s window, and takes about 0.4 s to settle, so it refines the needle after the fast lock rather than replacing it. Its cost in release and its noise at lower signal levels are not measured.

## Recommended design

1. **Fast needle:** keep the shipped detector, frame, hop and median (V0). Its lock of 50 to 100 ms is what the player sees first.
2. **Accurate cents readout:** after the fast lock, read the cents from option S over the last 0.4 s, and show that number to 0.1 cent. Add it as an analysis in the tuner, not a change to `src/pitch.rs` or `src/analyzer.rs` (which are copied from Open Guitar Tuner).
3. **Target:** colour the needle green within ±0.5 cent, amber within ±5 cents and red beyond (the current bands are 3 and 15 cents). Green at ±0.5 cent is only meaningful with step 2.
4. **Display:** needle with a numeric cents readout, not a strobe.
5. **Reference:** an A4 control from 430 to 450 Hz, default 440, saved as a new parameter at the end (the parameter rules in AGENTS.md apply, and no `board_` prefix).
6. **Mute and decay:** no change.

Before any of this is built, option S needs a release timing, and a noise test at the level of a quiet note.

## Consequences

- Option S is the only addition. It adds no latency to the audio path (the tuner never touches the audio output) and no allocation to `process` if it runs off the audio thread: it would need its own buffers in `Tuner`, sized in `new`.
- The tuner's readout changes. Old sessions and presets keep their settings; the readout is the tuner's own, so no saved value changes sound.
- The reference control is a new parameter id; `param_defaults_match_the_engine_defaults` gains an entry.
- The numbers above come from synthetic signals. They are a guide, not a result on a bass.

## Caveats

- **Stiffness B is assumed.** I did not verify typical values for the bass strings in use. The test uses 0, 1e-4, 2e-4 and 5e-4 as a sweep; I have not checked them against published values for bass strings, and the real value per string is unknown. The effect's size on a real bass depends on it. A test on a real string, against a reference, settles it.
- **Noise** was tested at -30 dB against the signal only, on a sustained note. A plucked note's noise and decay together, and quiet playing, are not measured.
- **Harmonics:** only ideal harmonics and the stiffness model were tested. A harmonic touched on a fretted string (a 12th-fret harmonic, for example), and a note with the fundamental missing, were not measured.
- **Hum** was not measured. The tuner's 25 Hz floor sits below the mains hum at 50 and 60 Hz, which the gate may or may not hold out.
- **CPU** is debug-only (see above).

## Build notes

- The prototype was test-only and is removed in the build (see What was built).
- Tests: `variant_zero_matches_the_shipped_analyzer` (the harness is the shipped tracker), `research_numbers_are_sane` (the shipped tracker holds each steady bass note with no dropouts and within 5 cents), and `tuner_research_report` (prints every table above).
- `cargo test --lib` passed on the prototype: 238 passed, 5 ignored. The prototype is removed; its tests are now in `src/pedals.rs` and `src/stretch_fit.rs`.

## What was built

- **Fast needle, unchanged:** `src/pitch.rs` and `src/analyzer.rs` are untouched. The needle still moves from the shipped tracker (ADR 0026).
- **Stretch fit (option S):** `src/stretch_fit.rs`, beside them. It takes the last 0.4 s, Hann-windowed and zero-padded four times, and fits the stretched partials by least squares. All buffers and the FFT plan are made in `new`, so `push` and `estimate` allocate nothing. It runs only after the fast note has held 24 analyses in a row (0.4 s), then twice a second (`src/effects.rs`, `Tuner`). It clears on a note change or when the tuner turns off.
- **Release cost:** `cargo test --release --lib stretch_fit_release_timing -- --ignored` gives 678 µs per estimate on the build machine: about 0.14 % of one core at two estimates a second.
- **Readout:** a number to 0.1 cent in the top corner of the screen, from the fit, shown as `-- c` until the lock. The needle is still the fast reading.
- **Colour bands:** green within ±0.5 cent, amber within ±5, red beyond. These replace the old bands (3 and 15 cents) on both the needle and the number. The fit's number colours the display once it is shown.
- **A4 reference:** a new parameter `tuner_reference`, 430 to 450 Hz, default 440, under the MUTE switch. It is a display setting only: the detector doesn't use it. It also sits in `TunerSettings::reference_hz`, `Readout`, and `Shared`.
- **Replaced controls:** none. The old bands were fixed constants, not parameters, so no hidden parameter was needed.
- **Tests:** moved from the prototype into `src/pedals.rs` (`builtin_tuner_tests`) and `src/stretch_fit.rs`. They cover the stiffness sweep (B = 0 to 5e-4, all five frequencies, within 0.1 cent), a quiet note at a tenth of the level with the same noise (within 0.5 cent), the fit waiting for a full window, the fit clearing when the tuner turns off, and the reference changing only the cents.
- **Not measured:** the stiffness values are still assumed (see Caveats). The editor layout has not been checked in a host or the standalone.
