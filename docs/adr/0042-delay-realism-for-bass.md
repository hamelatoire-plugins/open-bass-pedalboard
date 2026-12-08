---
status: accepted
---

# Making the delay more realistic for bass: BBD and tape character, a low cut on the repeats, ducking, sync and modulation

The board's delay (`pedals::Delay`, ADR 0025 for its tape wobble) is a digital line with a 3.5 kHz low-pass and a tape-style saturation in the loop, the wow and flutter on its time, and a mix. It has no low cut on the repeats, no ducking, no tempo sync and no modulation beyond the transport's wobble. This ADR measures the current pedal on the real board, prototypes five options in test-only code (`src/delay_research.rs`), and recommends which to build. Nothing in the plugin changes with this ADR.

The rules stay the same: zero added latency, allocation-free `process`, a bit-exact bypass when off, no renamed or reused parameter ids, and every effect voiced for bass (keep the low end, track to 25 Hz).

Run the report with `cargo test --lib delay_research -- --nocapture`. The CPU figures come from `cargo test --release --lib delay_research::cpu -- --ignored --nocapture`.

## The current pedal, measured on the board

Each number is from the real board (`Board`, delay on, everything else off, after a second of warm-up), at 48 kHz.

| Measure | Result | How |
|---|---|---|
| Repeat step at feedback 0.6, 380 ms | -4.7 dB per repeat | repeats of a 1 kHz burst; -4.4 dB is what 0.6 alone gives, the extra 0.3 dB is the loop tone at 1 kHz |
| Repeats until 60 dB down | 15 at feedback 0.6, 107 at 0.95 | repeats of a 100 ms burst |
| Loop tone (3.5 kHz) | repeat 3: 100 Hz -10.3 dB, 3 kHz -13.8 dB, 6 kHz -31.1 dB | the top end goes with each lap, the bottom does not |
| Bass share of the repeats below 150 Hz | 94.6 % | a 55 Hz pluck, feedback 0.6 |
| Pitch of the echo, 110 Hz | peak 11.2 cents, rms 6.0 | zero-crossing periods over 6 s; no wobble gives 0.07 |
| Wobble split | wow 3.4 cents, flutter 7.8 cents at 380 ms | analytic, `1731 × D × depth × 2π × rate` (D = 0.38 s); the measured 11.2 is the sum |
| Latency | none | |

Three things stand out:

1. **The low end is not held back.** The loop passes everything below the 3.5 kHz tone, so a bass repeats at full weight and 95 % of the repeats' energy is below 150 Hz. That is the mud of a bass delay.
2. **The wobble is where the ADR 0025 comment put it, but the comment undercounts the flutter.** The comment says a few cents on a bass; the wow alone is 3.4 cents, and the 6.3 Hz flutter adds 7.8 cents at its peak. The flutter is the larger of the two at this delay time. Whether 8 cents of flutter sounds right is a listening question, not something the tests settle.
3. **There is no ducking, no sync and no modulation.** The Time knob runs to 1000 ms (`MAX_DELAY_MS`), so dotted notes at slow tempos don't fit.

## The options

All are in `Proto` in `src/delay_research.rs`, one option at a time on top of the board's delay, and `the_proto_copy_matches_the_board` checks the copy against the board to 3e-5.

### 1. A low cut on the repeats

A second-order high-pass at 30 to 150 Hz in the loop only, so the dry bass is untouched and only the laps are thinned. Repeat 3 is measured, because the loop filter first acts on the second repeat.

| Cut (Hz) | Bass share below 150 Hz | Repeat 3 at 41 Hz | 55 Hz | 82 Hz | 110 Hz |
|---|---|---|---|---|---|
| none | 94.6 % | -10.3 dB | -10.3 | -10.3 | -10.3 |
| 30 | 89.9 % | -12.5 dB | -11.1 | -10.5 | -10.4 |
| 40 | 86.6 % | -15.5 dB | -12.3 | -10.8 | -10.5 |
| 60 | 79.1 % | -24.0 dB | -17.3 | -12.3 | -11.0 |
| 80 | 76.1 % | -32.2 dB | -23.9 | -15.3 | -12.2 |
| 100 | 75.9 % | -38.6 dB | -30.3 | -19.5 | -14.3 |
| 150 | 76.7 % | -48.4 dB | -42.1 | -30.5 | -22.2 |

A 25 Hz tone at repeat 3 is -11.3 dB with no cut and -33.9 dB with a 100 Hz cut.

The trade is direct. A cut that works on the mud (60 to 100 Hz) takes most of the low E's repeats (41 Hz at repeat 3 loses 14 to 28 dB more than the board's loop does), so the repeats no longer track down to 25 Hz. That breaks the track-to-25 Hz rule for the repeats (the dry is still untouched). A 30 to 40 Hz cut keeps the low E within about 5 dB per lap but barely touches the mud (94.6 to 86.6 %). No single cut does both. This is a choice for the player, so it should be a control.

### 2. Bucket-brigade (BBD) band limit

The BBD model is a sample-and-hold at the chip's transfer rate, with an anti-alias low-pass before it and a reconstruction low-pass after it. The transfer rate is `stages / delay` (the convention ADR 0038 uses; it is not checked against a datasheet), so a long delay runs the chip slowly and the band limit falls. Here it is 4096 stages with the band capped at 6.5 kHz (the chorus's `BBD_TONE_HZ`).

| Config | Band limit | Repeat 1 at 6 kHz | Repeat 3 at 6 kHz | Repeat 3 at 3 kHz |
|---|---|---|---|---|
| board (3.5 kHz loop tone) | none | -0.5 dB | -31.1 dB | -13.8 dB |
| BBD 4096, 380 ms | 4.85 kHz | -9.9 dB | -27.5 dB | -19.6 dB |
| BBD 4096, 120 ms | 6.5 kHz | -5.5 dB | -36.8 dB | -15.0 dB |

The impulse tail's energy above 2 kHz falls from 40.2 % (board) to 18.2 % (BBD 4096 at 380 ms). The whole tail's level is within 0.2 dB of the board's on a pluck, so this is a change of colour, not of loudness. The BBD's own character, which the forum threads describe as darker long repeats, comes out of the band limit. The compander's noise and the clock feedthrough are not modelled; they are the other parts of a real BBD and would need their own measurement.

### 3. Ducking

The ducker follows the dry input (5 ms attack, a release set by the user) and turns the repeats down by `depth` at full level. Two places are tried: on the output (the repeats drop while you play and the loop is untouched), or in the loop (the tail chases the note). The measurement holds a 1.5 s note, so the second repeat lands while it still sounds.

| Depth | Threshold | Release | Place | During the note (1.0 to 1.2 s) | Recovery to -3 dB after the note stops |
|---|---|---|---|---|---|
| 0.6 | 0.1 | 0.3 s | output | -8.0 dB | 0.53 s |
| 0.8 | 0.1 | 0.3 s | output | -14.0 dB | 0.62 s |
| 0.6 | 0.1 | 0.8 s | output | -8.0 dB | 1.44 s |
| 0.6 | 0.1 | 0.3 s | loop | -1.0 dB | (not meaningful: the loop only changes later laps) |

Ducking the output is the one to use: it removes the repeats under a sustained note without changing the loop. Ducking the loop needs a note that outlasts several laps to show anything, and it makes the tail depend on the input's level.

### 4. Tempo sync

`synced_ms(bpm, beats) = 60000 / bpm × beats`. The grid is exact: at 120 BPM a dotted eighth is 375 ms, and the repeat lands on sample 18000, which is the expected sample.

| BPM | 1/16 | 1/8 | 1/8 dotted | 1/4 | 1/4 dotted | 1/2 |
|---|---|---|---|---|---|---|
| 70 | 214 | 429 | 643 | 857 | 1286 * | 1714 * |
| 90 | 167 | 333 | 500 | 667 | 1000 | 1333 * |
| 110 | 136 | 273 | 409 | 546 | 818 | 1091 * |
| 120 | 125 | 250 | 375 | 500 | 750 | 1000 |
| 140 | 107 | 214 | 321 | 429 | 643 | 857 |
| 170 | 88 | 177 | 265 | 353 | 529 | 706 |

`*` is over the current 1000 ms range. A dotted quarter at 70 BPM and a half note below about 120 BPM do not fit. Raising `MAX_DELAY_MS` to 2000 fixes it, but the Time knob's skew (`FloatRange::Skewed`, factor -1) would move the knob's middle, so the range is a decision for the user, not a silent change. Saved Time values are in ms, so they still load.

### 5. Modulation

The delay time gets a sine modulation: depth in ms, rate in Hz, on top of the wobble (`mod_ms`, `mod_hz`). The peak pitch is `1731 × depth_s × 2π × rate` cents, and the measurement matches it to within 1 % at every setting tried.

| Depth | Rate | Peak cents | Use |
|---|---|---|---|
| 0.2 ms | 0.5 Hz | 1.2 | a slight drift |
| 0.5 ms | 0.5 Hz | 2.8 | a slow warble |
| 0.5 ms | 2 Hz | 11.0 | a chorus-like motion |
| 1.0 ms | 0.5 Hz | 5.5 | wide slow drift |
| 0.5 ms | 5 Hz | 27.3 | a vibrato, not a delay |
| 2.0 ms | 0.3 Hz | 6.6 | a long slow sweep |

The useful range is up to about 2 Hz and 1 ms. Above that it stops being a delay and starts being a vibrato, which the plugin already has (ADR 0038 covers the flanger).

## CPU and latency

Latency is zero for every option. Each one is causal, with no lookahead and no oversampling, so the board keeps reporting none.

CPU figures (one core, release build, 20 s of audio at 48 kHz, one run on this machine):

| Config | CPU |
|---|---|
| board copy (`Proto`, the current delay) | 0.19 % |
| + low cut at 100 Hz | 0.19 % |
| + BBD 4096 stages | 0.23 % |
| + BBD + duck | 0.23 % |
| real board, delay only, with its 1 s warm-up | 0.34 % |

Every option is inside the noise of the current delay: the whole set is well under 1 % of one core, so CPU is not a reason to choose between them. The options are one biquad or two more each, the sample-and-hold and an envelope follower, and none of them allocates in `process` (the line, filters and envelope are all sized in `new`).

## Recommendation

1. **Low cut as a control, default 40 Hz, in the loop only.** It keeps a low E within about 5 dB per lap and trims the sub-rumble at high feedback. It does little for the mud (94.6 to 86.6 %), so a player who wants the mud gone sets it to 80 to 100 Hz and accepts that the repeats lose the low notes. The dry bass is never touched.
2. **BBD as a voicing option, not the default.** A `Mode` choice of Digital (the board) or BBD (4096 stages, band limit tracking the delay). It leaves the level alone and darkens long repeats, which is the BBD's character. Build it after the low cut, since they share the loop.
3. **Keep the wobble as it is.** It's 11 cents at peak in total. Add a `Wobble` scale (0 to 200 %) so it can be turned off, since the flutter is the bigger part. No change to its default.
4. **Ducking on the output, with a depth and a release.** Default depth 0.6, release 0.3 s. Not on the loop by default.
5. **Tempo sync as an on/off and a division, with `MAX_DELAY_MS` raised to 2000 ms if the user agrees.** The division grid is exact, so sync is cheap to build. The range change is the one decision to make.
6. **Modulation as a depth (0 to 2 ms) and a rate (0.1 to 5 Hz), default off.** Cheap, and the analytic formula gives the peak in advance, so the knob's range can be set from it.

These are new parameters, so each gets a new id and a default that leaves the current sound unchanged (`the_v0_1_0_ids_that_were_replaced_still_load_but_are_hidden` governs what happens to any replaced control). The defaults all sit at the board's values, so a saved session sounds the same.

## Listening

The tests check the levels, the timing and the pitch, not how any of this sounds. The low-cut choice in particular needs a real bass at 41 and 55 Hz, and the BBD mode needs listening to on long delays. Those are the first things to check when the build starts.

## What was built

All six recommendations are in the delay pedal, on `next` as the new delay (the old sound is the default of each new control, except where noted, and there is no switch back to the old loop).

- **Low cut** (`delay_low_cut`, 20 to 150 Hz, default 40 Hz, 20 is flat): a second-order high-pass in the loop only. The default is 40 Hz as asked, so the repeats lose a little sub-bass out of the box; the dry bass is never cut.
- **Mode** (`delay_mode`, Digital or BBD, default Digital): BBD is 4096 stages with the band limit tracking the delay, and a sample-and-hold on the loop. The compander's noise and clock feedthrough are not modelled.
- **Wobble** (`delay_wobble`, 0 to 200 %, default 100 %): scales the tape wow and flutter. The shipped depth is unchanged.
- **Duck** (`delay_duck` on/off, default off; `delay_duck_depth`, default 0.6; `delay_duck_release`, default 0.3 s): ducks the output, not the loop, on the loudest channel of the dry input. Off by default, so the default sound is unchanged; the depth and release are the ADR's values for when it's on.
- **Sync** (`delay_sync` on/off, default off; `delay_division`, 1/16 to 1/2 with the two dotted notes, default 1/8 dotted): takes the time from the host's tempo, and falls back to the Time knob when the host sends none. `MAX_DELAY_MS` is 2000. The Time knob's skew is unchanged, so its middle now sits at a longer time; saved Time values still load in ms.
- **Modulation** (`delay_mod_depth`, 0 to 2 ms, default 0; `delay_mod_rate`, 0.1 to 5 Hz, default 0.5 Hz): a sine on the time, off by default.

The delay's time glide is in f64. At two seconds an f32 glide stalls about ten samples short, since its steps fall below the float's last bit; the test `the_delay_reaches_two_seconds` caught it.

The pedal shows the echoes and a footer of MODE (DIG or BBD), DUCK and SYNC. Clicking the echoes flips the knob row to WOBBLE, MOD, MOD RATE and DUCK, and the footer to the sync note length and the duck release. No control was replaced, so no hidden parameter was needed.

The prototype (`src/delay_research.rs`) is deleted; its useful checks are in `pedals::delay_tests`, which run on the real board. The one measurement that changed: the wet signal is the output minus the dry, since the board always adds the dry, so the tests subtract it. The default repeat step is measured as an average over eight laps.

Listening is still to do: the low cut at 40 Hz on a real low E, the BBD on long delays, and the look of the second knob row at the minimum window size (900 x 600).
