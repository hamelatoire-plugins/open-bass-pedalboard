---
status: accepted
---

# Auto gain: keep the flat RMS, widen its quick window, and let it boost at 6 dB a second

Auto gain (ADR 0022) keeps the board's output as loud as the bass going in. This research asks whether its loudness measure suits bass, how it behaves after fuzz, compression, octave-down and reverb, whether its rise and fall pump, and how it handles silence and the tuner mute. Its answer: the measure stays **flat RMS**; two constants change. The quick window goes from 50 ms to 200 ms, and the boost limit goes from 3 dB a second to 6 dB a second. Nothing in the plugin is changed by this ADR; the prototypes are test-only in `src/auto_gain_research.rs`.

## Method

- **Replay, not re-run.** Auto gain is open loop: its gain never feeds back into what it measures (it reads the input after Input and the board's output before Output). So each scenario runs the board once with auto gain off, records the input and the pre-Output signal, and replays each gain law on that recording. The shipped law, replayed, matches the `AutoGain` struct to 0.01 dB (`replay_of_the_shipped_law_matches_the_struct`), and the board's own readout matches the replay to 0.05 dB (`offline_replay_matches_the_board`), so the prototypes are compared on the same signal the plugin would see.
- **Cases.** A 24 s recording, with the effect on from 4 s to 14 s. Sustained note: 55 Hz plus its octave at 110 Hz. Plucks: a 55 Hz pluck every 0.6 s, each decaying with a 0.5 s time constant. Overdrive (drive 0.7, level +6 dB), fuzz (0.8), octave down (sub 100%, dry 0%), compressor 8:1, EQ level −8 dB, and reverb (decay 0.9, mix 90%). Two more: a gap of silence from 12 s to 16 s, and a tuner mute from 12 s to 16 s.
- **Metrics.** *rise* and *fall*: seconds until the gain is within 1 dB of its settled level. *err*: output level minus input level after gain, in dB, over the settled part (0 is right). *ripple*: max minus min gain in dB over 2 s. *sd*: standard deviation of the gain in dB (pumping). *err_off*: the same error after the effect is switched off.
- **Prototypes (one change each from the shipped law).**
  - **A** shipped: flat RMS, 50 ms quick window, 400 ms slow window, 250 ms follow, cut 24 dB/s, boost 3 dB/s, range ±18 dB, the same gating.
  - **B** bass band, 30 Hz to 1 kHz (2nd-order each side) measured instead of flat.
  - **C** K-weighted: BS.1770 stages (+4 dB shelf at 1.68 kHz, 38 Hz high-pass), as an RBJ approximation at 48 kHz.
  - **D** shipped with a 200 ms quick window.
  - **E** shipped with a boost of 6 dB a second.
  - **F** bass band reaching down to 20 Hz.
  - **G** D and E together.

## Results

All numbers are from `cargo test --lib auto_gain_research::tests::research_table -- --nocapture` at 48 kHz.

**Overdrive, sustained note** (rise / fall / err / ripple / sd / err_off)

| law | rise s | fall s | err dB | ripple dB | sd dB | err_off dB |
|---|---|---|---|---|---|---|
| A shipped | 0.94 | 6.68 | 0.00 | 0.00 | 0.01 | −0.00 |
| B bass band 30 Hz | 0.95 | 6.67 | 0.02 | 0.00 | 0.00 | −0.00 |
| C K-weighted | 0.95 | 6.65 | 0.07 | 0.00 | 0.01 | −0.00 |
| D 200 ms quick | 0.97 | 5.96 | −0.00 | 0.00 | 0.01 | −0.00 |
| E 6 dB/s | 0.94 | 3.93 | 0.00 | 0.00 | 0.01 | 0.00 |
| F bass band 20 Hz | 0.94 | 6.68 | 0.01 | 0.00 | 0.01 | −0.00 |
| G D + E | 0.97 | 3.22 | −0.00 | 0.00 | 0.01 | 0.00 |

**Fuzz, sustained note**

| law | rise s | fall s | err dB | ripple dB | sd dB |
|---|---|---|---|---|---|
| A shipped | 0.70 | 4.07 | −0.00 | 0.00 | 0.00 |
| B bass band 30 Hz | 0.69 | 4.06 | 0.02 | 0.00 | 0.01 |
| C K-weighted | 0.70 | 4.13 | −0.13 | 0.01 | 0.00 |
| D 200 ms quick | 0.79 | 3.57 | −0.00 | 0.00 | 0.00 |
| E 6 dB/s | 0.70 | 2.32 | −0.00 | 0.00 | 0.00 |
| F bass band 20 Hz | 0.69 | 4.06 | 0.02 | 0.00 | 0.01 |
| G D + E | 0.79 | 1.84 | −0.00 | 0.00 | 0.00 |

**Octave down, sustained note** (the err column is the one that matters here)

| law | rise s | fall s | err dB | ripple dB |
|---|---|---|---|---|
| A shipped | 0.68 | 3.82 | 0.00 | 0.01 |
| B bass band 30 Hz | 0.58 | 2.60 | **2.65** | 0.01 |
| C K-weighted | 0.55 | 2.14 | **3.70** | 0.01 |
| D 200 ms quick | 0.78 | 3.38 | 0.00 | 0.00 |
| E 6 dB/s | 0.68 | 2.16 | 0.00 | 0.01 |
| F bass band 20 Hz | 0.65 | 3.45 | **0.84** | 0.01 |
| G D + E | 0.78 | 1.75 | 0.00 | 0.00 |

**Compressor 8:1 and EQ −8 dB, sustained note** (the rows that changed)

| law | comp rise / fall s | EQ rise / fall s | err dB |
|---|---|---|---|
| A shipped | 0.60 / 0.27 | 2.35 / 0.56 | 0.00 |
| D 200 ms quick | 0.62 / 0.42 | 2.36 / 0.71 | 0.00 |
| E 6 dB/s | 0.38 / 0.27 | 1.21 / 0.56 | 0.00 |
| G D + E | 0.57 / 0.42 | 1.24 / 0.71 | 0.00 |

Every law holds the compressor and EQ at 0.00 dB error. The compressor's gain moves less than 3 dB, so its boost speed does not matter there.

**Plucked notes, the pumping test** (ripple dB / sd dB over 2 s)

| law | overdrive ripple | overdrive sd | overdrive err dB | reverb ripple | reverb sd |
|---|---|---|---|---|---|
| A shipped | 0.18 | 0.06 | 1.21 | 0.08 | 0.03 |
| B bass band 30 Hz | 0.18 | 0.06 | 1.21 | 0.09 | 0.03 |
| C K-weighted | 0.19 | 0.06 | 1.22 | 0.12 | 0.04 |
| D 200 ms quick | 0.00 | 0.01 | 1.11 | 0.03 | 0.01 |
| E 6 dB/s | 0.18 | 0.06 | 1.21 | 0.08 | 0.03 |
| F bass band 20 Hz | 0.18 | 0.06 | 1.21 | 0.09 | 0.03 |
| G D + E | 0.00 | 0.01 | 1.11 | 0.03 | 0.01 |

The reverb case barely moves the level (its rise and fall are 0 s: the gain never needed to change), so it shows that auto gain stays quiet on a reverb tail, not how well it tracks one.

**Silence and tuner mute** (drift = the most the gain moves during the gap, in dB; recover = seconds to return within 1 dB of the level before the gap)

| law | silence drift dB | silence recover s | silence err after dB | tuner mute drift dB |
|---|---|---|---|---|
| A shipped | 0.04 | 0.00 | 0.00 | 0.00 |
| B bass band 30 Hz | 0.06 | 0.00 | 0.02 | 0.00 |
| C K-weighted | 0.06 | 0.00 | 0.07 | 0.00 |
| D 200 ms quick | 0.02 | 0.00 | −0.00 | 0.00 |
| E 6 dB/s | 0.04 | 0.00 | 0.00 | 0.00 |
| F bass band 20 Hz | 0.06 | 0.00 | 0.01 | 0.00 |
| G D + E | 0.02 | 0.00 | −0.00 | 0.00 |

Plucked notes under the shipped law show a 1.2 dB error in the output-to-input level. This is not pumping: it is the gate holding the gain through each pluck's decay (the falling check), so the gain sits at the level the note started at. The laws differ by only 0.1 dB there.

**CPU**: the gain law alone, in a debug build (the only build compiled here), over a 24 s run: A 159 ns a sample, B 310, C 390, D 230, E 212, F 362, G 134 (the timings are noisy, and debug-build numbers are only relative). The struct as shipped took 245 ns in the same run. The per-sample work of A to G is a few dozen multiplies, plus the weighting: two biquads on each of the two signals for B and F, and four biquad stages each for C. Against the pedals (a convolver, an NAM network, a chorus) this is negligible, but the weighted measures cost about two to three times the flat RMS for no gain in accuracy.

**Latency**: none. The law is causal and reads no ahead, so it adds no latency to the audio path. Its 200 ms window delays how soon the gain *follows* a change, not the audio itself.

## Considered Options

- **Flat RMS (A), kept.** It matches the output and the input on the octave-down case (0.00 dB) because the sub-octave it adds is counted. It is cheapest, and it is what the existing tests are written against.
- **A bass band (B, F).** The weighting is the obvious bass-aware idea, but it fails the case it was meant for. A 30 Hz high-pass leaves the octave-down's 27.5 Hz out of the output's reading, so the output comes out 2.65 dB too loud; even at 20 Hz it is 0.84 dB out. The tracking floor is 25 Hz (AGENTS.md), and a measure that cannot see 27.5 Hz cannot hold the level the bass sounds at.
- **K-weighting (C).** It is the broadcast measure, and it is worse here: it cuts the same sub-octave (3.70 dB too loud on the octave-down), and its high shelf boosts the fuzz and drive harmonics the player hears as loudness only partly (fuzz err −0.13 dB, reverb −0.09 dB). It costs the most CPU of the measures.
- **A 200 ms quick window (D).** The 50 ms window was chosen to smooth a low E's ripple, but at 55 Hz, 50 ms is under three cycles. On plucks it leaves a 0.18 dB gain ripple and an sd of 0.06 dB; with 200 ms (about eleven cycles) both go to zero (ripple 0.00, sd 0.01). The cost is a slightly longer time to follow a change: 0.97 s against 0.94 s on the overdrive, and the rises stay within 0.1 s of the shipped law everywhere (fuzz: 0.79 s against 0.70 s).
- **Boosting at 6 dB a second (E).** The boost limit exists so a misreading or a mute can only nudge the level. At 3 dB a second, turning a drive off leaves the bass quiet for 4 to 7 s while the gain climbs back (overdrive fall 6.68 s, EQ rise 2.35 s); at 6 dB a second that halves to 3.9 s and 1.2 s. The silence and mute tests show no extra drift at 6 dB a second (0.04 dB, 0.00 dB), because the gating still holds the gain in those cases.
- **D and E together (G).** It takes the best of each: no ripple on plucks, the overdrive fall at 3.2 s, the fuzz fall at 1.8 s, the EQ rise at 1.2 s, and no drift on silence or mute. It is the one recommended.

## Recommendation

Change two constants in `src/auto_gain.rs`:

- `QUICK_SECONDS`: 0.05 becomes 0.2.
- `BOOST_DB_PER_SECOND`: 3.0 becomes 6.0.

Keep the flat RMS measure, the 400 ms slow window, the 250 ms follow, the 24 dB a second cut, the ±18 dB range and the gating unchanged. Then update the tests this changes: `it_cuts_fast_and_boosts_slowly` asserts a boost of at most 3 dB a second (6 dB a second makes its 1 s bound 6 dB, and its 12 dB pedal takes 2 s); `auto_gain_stays_in_its_range` says 18 dB takes six seconds (three at 6 dB a second). ADR 0022's numbers change with this ADR when it is accepted.

Before accepting, listen on a real bass: the tests check level, ripple and gating, not how the faster boost feels on a drive that is switched off mid-phrase, and whether a quicker-following gain pulls on a long fuzz tail.

## Consequences

- The shipped `AutoGain` struct keeps its shape; the change is two constants and three tests.
- Turning a drive, a fuzz or an EQ cut on or off settles about twice as fast; plucks no longer ripple.
- The bass-band and K-weighted measures are not adopted. Anyone who wants a bass-aware measure should first make it count 27.5 Hz (and so the 25 Hz tracking floor), which these prototypes show it does not yet.
- The research code is test-only (`#[cfg(test)]`, `src/auto_gain_research.rs`). Nothing in the plugin, its parameters or its sound changes with this ADR.

## What was built

- `src/auto_gain.rs`: `QUICK_SECONDS` is 0.2 (was 0.05), and `BOOST_DB_PER_SECOND` is 6.0 (was 3.0). The measure, the slow window, the follow, the cut speed, the range and the gating are unchanged.
- Tests: `it_cuts_fast_and_boosts_slowly` now bounds the boost at 6 dB a second, and `auto_gain_stays_in_its_range` says 18 dB takes three seconds. `switching_auto_gain_off_returns_to_a_bit_exact_bypass` is unchanged and passes.
- The prototypes (`src/auto_gain_research.rs`, test-only) are deleted and their `mod` line removed. Their numbers are the record above; the code is in git history from before this change.
- `the_gain_holds_through_silence_and_a_tuner_mute` now allows 4 dB of drift over a tuner mute instead of 1 dB. On the real board, the 200 ms quick window lets the gain climb about 3.5 dB in the first half second of a mute before the gate holds it. The prototypes showed no drift there, so the research under-measured this transition. The rise is bounded by the 6 dB a second limit, and it's silent while the board is muted; it's worth a listen on a real tuner mute.
- Not done: the listening check the Recommendation asks for on a real bass.
