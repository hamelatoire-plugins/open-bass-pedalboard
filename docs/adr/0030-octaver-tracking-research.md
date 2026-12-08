---
status: accepted
---

# Better octave tracking for the octaver: lock-out, a level gate, and a chord rule

The octaver (ADR 0004, ADR 0012) is an analogue-style flip-flop: it flips a square wave on every upward zero crossing of the note, after a 260 Hz low-pass. It's accurate on a single pluck, but it breaks on a two-note chord and smears the note's decay. This ADR records the research, the prototypes and their measurements, and recommends a change. The tracked mode is built now; the prototype file is gone and its useful tests are in `pedals.rs`.

The prototypes were test-only (`src/octaver_research.rs`, since deleted) and are not in the plugin's build. The table below is from that file, run before it was deleted.

## How real octavers work

- **Flip-flop (analogue) octavers.** The Boss OC-2 family, and the Valve Wizard's DIY version, turn the note into a square wave and divide its frequency with flip-flops. The Valve Wizard design times the switching at the zero crossings and notes it gives more harmonics than the Boss method ([Valve Wizard, "uboat" octave](https://valvewizard.co.uk/uboat.html)). Boss's own description says the OC-2 uses the flip-flop square to switch the input's polarity on alternate cycles, so the sub follows the note's dynamics rather than sitting as a constant square ([Wikipedia, octave effect](https://wikipedia.com/wiki/Octaver); [Boss OC-2 page](https://www.boss.info/global/products/oc-2/)). Their known weak points are the ones in the task: a missed or extra crossing flips the wrong way and drops or doubles an octave, and the square's edges show. Source note: the search results give these descriptions but no schematics, so the mechanism is the one already in `Octaver`.
- **Pitch-tracking octavers.** The Boss OC-5 (2020) has a Vintage mode, which it calls the OC-2's mono sound with "improved response thanks to the new tracking engine", and a Poly mode for chords, plus a Range setting whose "Lowest" position follows only the bottom note of a chord. It also has a guitar/bass switch for the tracker ([Boss OC-5](https://www.boss.info/uk/products/oc-5); [Fullcompass overview](https://fullcompass.com/prod/595287-boss-oc-5-octave-pedal-with-vintage-and-polyphonic-modes)). Boss doesn't publish the tracker's algorithm. The useful takeaway: the mono mode and the chord rule are separate features.
- **Period detection.** Zero-crossing period detectors need a low-pass before them, because a bass's harmonics can add crossings inside one cycle. Octave errors, where the tracker locks onto an overtone or a sub-harmonic, are the usual failure ([Wikipedia, pitch detection](https://en.wikipedia.org/wiki/Pitch_detection_algorithm)). The standard fixes are hysteresis, a check that the new period is close to the last, and rejecting large jumps. Those are what `Octaver` already partly does, and what this ADR adds a dead time to.
- **Polyphonic octaves.** Polyphonic shifters are frequency-domain (phase vocoder, sliding DFT) or filter-bank designs. Their latency is set by the analysis window. The sources reviewed (DAFx papers and product notes such as [Analog Devices on the Gamechanger Bigsby](https://www.analog.com/en/resources/technical-articles/gamechanger-audio-bigsby-pitch-shifting-pedal.html), and [Eventide's Next Gen Harmonizer](https://cdn.eventideaudio.com/manuals/h9000/2.2.11/content/appendix/algorithms/98_Next_Gen_Harmonizer.html)) show the trade-off between latency, CPU and transient quality, not bass-specific figures. Zölzer's *DAFX* book is the general reference for the time-domain and frequency-domain methods; I did not verify its chapter numbers in this research.

Sources that were not verified in full: the Boss OC-5 owner's manual (only product-page summaries), the Valve Wizard page (search snippet), and DAFX (not retrieved).

## Where `Octaver` falls short on a bass

Read from `src/pedals.rs`, `Octaver::process`:

1. **Chords.** One flip per upward crossing of the whole 260 Hz-low-passed signal. With E1 and B1 sounding together, the crossings of the two notes interleave, so the sub flips at the wrong times and often sounds at the note's own pitch, one octave above the sub. Measured below: 68% of cycles.
2. **No dead time.** A second crossing within the same note cycle, from a pick click or a strong second harmonic, is taken as a new cycle. The hysteresis (5% of the recent peak) limits this but doesn't remove it.
3. **Decay.** The level is a separate low-pass of the rectified note, and there is no gate, so the sub keeps the note's tail and any ripple in it. The square also keeps flipping on noise after the note has stopped (the `floor` decays slowly).
4. **Hard square edges.** The sub is a square low-passed at 140 Hz, so its steps are sharp. A sine-shaped sub would sound smoother. Not measured here: the sound claim needs a listen on a real bass.
5. **Onset.** A flip waits for the first upward crossing, so the sub starts one half-cycle after the note. Measured: about 10 ms to half level on the baseline.

## Prototypes

Three variants, all sub only (dry, up and sub² off), mono, 48 kHz, run on the same synthetic signals (`src/octaver_research.rs`):

- **baseline:** the current `Octaver`, through `Board`'s public API.
- **flip-gate:** the same flip-flop with a dead time (a crossing within 0.6 of the tracked period is ignored; the period is the average of accepted intervals, reset after a 2-period gap), and a level gate (the sub is closed while the level is below 1% of a slow peak, about -40 dB, smoothed by a 20 Hz low-pass).
- **sine-pll:** the same tracker, but the sub is a sine at half the tracked frequency, its phase pulled to the note's zero crossings (a half-cycle shift per note cycle), with the same level and gate.

The signals: a plucked E1 (41.2 Hz) with a normal and a bright harmonic set, a plucked 5-string low B0 (30.87 Hz), a bright B1 (61.74 Hz), a fast passage (eight 16th-length notes from E1 to E2 and back), and a sustained E1+B1 chord. Each pluck has a 3 ms noise click at onset, as a pick does.

Metrics:
- **cycles / off:** cycles of the sub, counted from rising zero crossings, that are more than 50 cents from the expected half-frequency. Cycles under -60 dBFS are not counted.
- **+1 oct / -1 oct:** cycles that sound at the note's own pitch or a quarter of it.
- **rms:** RMS error in cents over the cycles within an octave of the expected pitch.
- **onset:** milliseconds until the sub's 10 ms RMS reaches half its settled level.
- **sub gone / note gone:** when the 10 ms RMS falls below -60 dBFS, in seconds. Each variant's sub has a different gain, so compare the gate by the gap between the two, not the absolute values.

Latency: all three variants are causal, per sample, with no look-ahead or buffer, so 0 samples added. The onset figure is the perceptual latency.

## Measurements

| Scenario | Variant | Cycles | Off | +1 oct | rms (c) | Onset (ms) | Sub gone / note gone (s) |
|---|---|---:|---:|---:|---:|---:|---|
| E1 41.2 Hz pluck | baseline | 61 | 1.6% | 0% | 19.0 | 10.0 | 2.83 / 2.07 |
| | flip-gate | 48 | 0.0% | 0% | 0.2 | 10.4 | 2.30 / 2.07 |
| | sine-pll | 47 | 4.3% | 0% | 59.4 | 38.1 | 2.13 / 2.07 |
| B0 30.9 Hz pluck | baseline | 46 | 2.2% | 0% | 0.3 | 10.0 | 2.61 / 1.89 |
| | flip-gate | 36 | 0.0% | 0% | 0.3 | 10.5 | 2.29 / 1.89 |
| | sine-pll | 35 | 5.7% | 0% | 68.0 | 49.2 | 2.10 / 1.89 |
| E1 bright pluck | baseline | 61 | 1.6% | 0% | 38.0 | 10.0 | 2.66 / 1.73 |
| | flip-gate | 48 | 0.0% | 0% | 0.2 | 10.0 | 2.13 / 1.73 |
| | sine-pll | 47 | 4.3% | 0% | 59.6 | 47.8 | 1.91 / 1.73 |
| B1 61.7 Hz bright pluck | baseline | 91 | 1.1% | 0% | 18.3 | 10.0 | 2.83 / 2.06 |
| | flip-gate | 71 | 0.0% | 0% | 0.6 | 10.3 | 2.28 / 2.06 |
| | sine-pll | 71 | 2.8% | 0% | 49.9 | 28.6 | 2.23 / 2.06 |
| Fast passage (16ths) | baseline | 27 | 29.6% | 0% | 109.2 | – | – |
| | flip-gate | 27 | 29.6% | 0% | 109.2 | – | – |
| | sine-pll | 25 | 52.0% | 0% | 130.4 | – | – |
| E1+B1 chord (follow E1) | baseline | 81 | **100%** | **67.9%** | 0.0 | – | – |
| | flip-gate | 41 | 2.4% | 0% | 1.6 | – | – |
| | sine-pll | 40 | 7.5% | 0% | 50.4 | – | – |

Reading the table:
- **Single plucks:** the dead time takes the tracking error from 1–2% of cycles off, with about 19–38 cents of rms error, to none, and 0.2–0.6 cents of rms error. Onset is unchanged.
- **Chord:** the baseline sounds one octave above the sub for 68% of cycles, so it's not a tuning problem; the flip-flop is following the wrong note. The dead time follows E1 cleanly (2.4% off).
- **Decay:** the gate closes the sub 0.2–0.4 s after the note is gone (by the -60 dBFS measure, relative to each variant's own gain). The baseline's sub runs 0.7–0.9 s past the note, which is what a level follower with no gate does.
- **Sine-pll:** worse on every tracking measure, with a 30–50 ms onset. It's a PLL on a noisy zero-crossing signal; a real design would need a better period estimator. Its shape (a sine rather than a square) isn't measured, so it stays a listening question.
- **Fast passage:** baseline and flip-gate both show 30% of cycles off, identically, and the cause is not established. The 40 ms skip after each note change may not cover the tracker's re-lock. This is the first thing to look at before building.
- **Limitations:** synthetic plucks, no pick or string model beyond a click, no vibrato, a single fixed tracker, and no listening test. The WAVs in `octrender` under the scratchpad (inputs, baseline, flip-gate, sine-pll for each scenario) need a listen before any sound claim.

## Options

1. **Keep `Octaver` as it is.** Zero risk to saved sessions, and the chord problem stays.
2. **Lock-out and gate in place, for everyone.** Fixes the plucks and the chord. Changes the sound of every existing session that uses the octaver, so it's a sound change, not just a bug fix.
3. **A new Tracking mode beside the current one.** `Classic` (the current flip) is the default, so existing sessions sound the same, and `Tracked` uses the flip-gate. Costs one enum parameter and no latency.
4. **Sine-shaped sub.** Not recommended yet: it measures worse, and its sound hasn't been judged.
5. **Polyphonic octaves.** Not recommended. A frequency-domain shifter needs a window of several periods: 30.9 Hz needs about 3 periods, so about 4096 samples (85 ms) at 48 kHz, which is the latency of a phase vocoder. That breaks ADR 0003, and only the NAM capture has latency so far (ADR 0021). Not measured in a prototype.
6. **Follow the lowest note (chords).** Zero latency, and it's what Boss's OC-5 Range "Lowest" describes. The 260 Hz low-pass already favours the lowest note; the dead time makes it hold on it.

## Recommendation

Option 3, with option 6 as its chord rule:

- Add `oct_track` as a new enum parameter, `Classic` (default) or `Tracked`, with a new id beside the existing octaver ids. The existing ids (`oct_dry`, `oct_sub`, `oct_up`, `oct_sub2`) don't change, and `Classic` keeps the current sound, so old sessions and presets load unchanged.
- `Tracked` uses the flip-flop with the dead time (0.6 of the tracked period, reset after a 2-period gap) and the level gate (1% of a slow peak, 20 Hz smoothing). It sets the flip on the lowest note's accepted crossings only.
- No latency. `Octaver::latency` stays zero, and `Board::latency` is unchanged.
- The sine sub stays a prototype.
- Before any of this is built: fix or explain the fast-passage error (30% off in both variants), and do a listening test on a real bass (DI and amped, low B and E, a chord, a decay).

Implementation sketch for when this is accepted: `Settings` gets the new field, `Octaver` gets a second tracker state and a mode check (no allocation in `process`), `BassPedalboardParams` gets the enum with a new id and a default of `Classic`, and `param_defaults_match_the_engine_defaults` covers it. The `Classic` path must stay bit-exact with the current code, with a test for that.

## Consequences

- Nothing in the plugin changes until this is accepted. The prototypes are test-only and not wired in.
- Once accepted, the `Tracked` mode becomes a new user choice, and `Classic` remains the default.
- The measurements are on synthetic signals. They say the dead time and the gate work mechanically. They don't say the sound is better; that needs a listen on a real bass.

## Decision and what was built

**Removed in the next major version.** The Classic flip is gone, with its footer switch, its bit-exact test and the old octaver code. Tracked is the only octaver. `oct_track` stays as a hidden, unused parameter (id `track`), so old sessions still load.

Accepted, with two changes to the recommendation and the fast-passage question answered:

- **Default is Tracked, not Classic.** The recommendation kept `Classic` as the default so old sessions sound the same. The owner asked for the researched sound to be the default, so a new session and any session or preset that doesn't save the tracking parameter now get `Tracked`. Sessions saved before this change will sound different, by design. `Classic` stays selectable and is bit-exact with the octaver before this change (`classic_octaver_is_bit_exact_with_the_flip_before_tracking`).
- **Sub2 is gated too.** The ADR only mentions the sub; the -2 octave takes the same tracker and gate, so both octaves down follow the note. +1 octave is not gated, as it is unchanged by tracking.
- The sine-shaped sub and polyphonic octaves stay out, as the ADR says.

**Built** in `src/pedals.rs` (`Octaver`, `OctaveChannel`, `OctSettings::tracked`):
- `oct_track`, a new enum parameter (`classic` / `tracked`, shown as a CLASSIC / TRACKED switch in the octaver's footer), beside the existing octaver ids, which don't change.
- Tracked: the flip is set only on accepted crossings. A crossing within 0.6 of the tracked period of the last seen one is ignored; the period is the average of accepted intervals (0.8/0.2), reset after a gap of more than two periods. Sub and -2 octave are multiplied by a gate: 1 while the level is above 1% of a slow peak (-40 dB), smoothed by a 20 Hz low-pass.
- Zero latency; no allocation in `process`; `Octaver::latency` is unchanged.

**Fast-passage question (answered):** the 30% of "off" cycles is one cycle per note change, not a tracking failure. A flip-flop sub cycle spans two note cycles, so the cycle that crosses a change of pitch sounds at neither note. Diagnosis: every off cycle in both variants starts within one note of a boundary (at 126–149 ms into each 150 ms note); the lock-out doesn't change them. The lock-out can't fix this without a different design, so it stays as a known limit of the flip. Not a re-lock problem; the 40 ms skip is not the cause.

**Prototype constant:** the prototype's `PEAK_DECAY` is 0.999999, which is about 21 s to 1/e at 48 kHz; its comment said about 2 s. The measurements used 0.999999, so it is kept. A shorter decay would gate quieter notes sooner after a loud one; that's a listening question.

**Tests moved into `pedals.rs`:** the chord test (sub stays at E1/2 on 90% of cycles) and the gate test (the classic flip rings on at 1.5 s after a 0.3 s pluck; Tracked is silent). The plucks test (0% off cycles) is in the measurements above, not in the code.

**Not done:** the listening test on a real bass (DI and amped, low B and E, a chord, a decay). The sound claim is still unjudged by ear.
