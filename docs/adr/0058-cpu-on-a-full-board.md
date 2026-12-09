---
status: accepted
---

# CPU on a full board: what each pedal costs, and where the budget goes

This records a research pass on the processing cost of every pedal and of a full seven-slot board, at 48 and 96 kHz with 64- and 256-frame buffers. The measurements come from an `#[ignore]` benchmark, `cpu_board_report` in `src/pedals.rs`. Nothing in the plugin changed and no runtime dependency was added. Run it with `cargo test --release --lib cpu_board_report -- --ignored --nocapture`.

## Result in one paragraph

Steady-state, the whole board is cheap. A full seven-slot board of the heavier pedals (synth, freeze, reverb, chorus, octaver, fuzz, cab IR, with no NAM) used **3.1 to 4.8 % of one core** across the four configurations, and each pedal on its own costs about 0.1 to 1 % of a core per slot, with the phaser the most expensive at 0.8 to 2.4 %. That is far inside any realistic budget, so **I recommend no optimisation work now**. Two things are not covered by these numbers and need their own measurement before anyone calls the board safe: the NAM amp (it could not be loaded in this sandbox, so it reads as zero) and the bursts of work that happen on a note's onset or on freeze switch-on, which a steady-state average hides. Those are listed under Caveats.

## Method

- **Build:** release profile of the library (`lto = "thin"`, as shipped), `cargo test --release`.
- **Signal:** a synthetic bass tone, 55 Hz with a 110 Hz harmonic and a little hiss, in stereo. Four seconds of audio after a four-second warm-up.
- **Measure:** wall-clock time to run the audio through `Board::process_chunk` in host-sized buffers, as a percentage of one core (`time / audio duration`). The buffer is split into `CHUNK`-sized pieces inside the board's own loop, as the plugin does.
- **Per pedal:** the same pedal in all seven slots, with the all-off board subtracted, divided by seven. The measurement is the cost of one slot of that pedal.
- **Settings:** each pedal on with its default knobs, except reverb (decay and mix at maximum). The worst-case knobs for the other pedals were not swept. See Caveats.
- **Machine:** the sandbox's CPU was not recorded. Read the numbers as relative, and expect about ±0.3 percentage points of run-to-run noise on the per-pedal rows.

## Measurements

Percent of one core, per slot, in release.

| Pedal | 48 kHz / 64 | 48 kHz / 256 | 96 kHz / 64 | 96 kHz / 256 |
|---|---|---|---|---|
| Comp | 0.15 | 0.17 | 0.27 | 0.88 |
| Oct | 0.19 | 0.15 | 0.50 | 0.73 |
| Drive | 0.34 | 0.48 | 1.01 | 1.06 |
| Filter | 0.81 | 0.35 | 0.93 | 0.61 |
| Chorus | 0.43 | 0.21 | 0.54 | 0.38 |
| Delay | 0.70 | 0.37 | 0.66 | 0.70 |
| Eq | 0.07 | 0.09 | 0.18 | 0.18 |
| Tuner | 0.01 | 0.03 | 0.06 | 0.08 |
| Synth | 0.76 | 0.89 | 1.12 | 1.09 |
| Fuzz | 0.17 | 0.23 | 0.48 | 0.46 |
| Gate | 0.08 | 0.15 | 0.30 | 0.29 |
| Phaser | 0.78 | 1.11 | 2.39 | 1.99 |
| Flanger | 0.28 | 0.41 | 0.91 | 0.61 |
| Tremolo | 0.13 | 0.20 | 0.57 | 0.38 |
| Reverb (max decay, mix) | 0.29 | 0.40 | 0.99 | 0.65 |
| Wah | 0.21 | 0.25 | 0.66 | 0.49 |
| Freeze | 0.12 | 0.20 | 0.38 | 0.26 |
| NAM | 0.00 | 0.03 | 0.09 | 0.04 |
| Cab IR (built-in) | 0.22 | 0.16 | 0.63 | 0.32 |
| Crush | 0.65 | 0.49 | 0.94 | 0.93 |

Full board (Synth, Freeze, Reverb, Chorus, Oct, Fuzz, Cab IR; no NAM), and the all-off baseline:

| Configuration | Full board | All-off baseline |
|---|---|---|
| 48 kHz, 64 frames | 3.62 % | 0.64 % |
| 48 kHz, 256 frames | 3.08 % | 0.26 % |
| 96 kHz, 64 frames | 4.82 % | 0.50 % |
| 96 kHz, 256 frames | 4.72 % | 0.54 % |

The 48 kHz / 64-frame row is from a second run. The first run of the same configuration gave 3.21 % for the full board, so the full-board figures are good to about ±0.5 points.

What the table says:
- Cost scales roughly with sample rate (about 1.5 to 2 times from 48 to 96 kHz), which fits per-sample work in every pedal.
- Buffer size barely moves the totals. The 64-frame case pays a little more per call in the all-off baseline, but no pedal changes by more than noise. The buffer is not the lever.
- The most expensive per slot are the phaser, synth, drive, reverb and the bitcrusher. Freeze, the NAM pedal, EQ and the tuner are the cheapest.
- Nothing is near one core. The heaviest realistic board uses under 5 %.

## The hot spots the brief named

The brief asked for the MPM, the freeze period search, the dense reverb, the NAM amp, the built-in cab and the bucket-brigade chorus. Here is what the code does, and what the numbers say about each.

- **Synth MPM (`Mpm` in `src/effects.rs`, line 264).** A direct McLeod NSDF, not FFT-based: it decimates the low-passed note to 8 kHz, keeps a 1024-sample ring, and every 10 ms runs a check over a window of 512 to 1024 decimated samples (six periods of the zero-crossing pitch), using a prefix sum. The check is O(window × lags), so it is the costliest part of the synth's steady cost; ADR 0034 measured about 67 ms of CPU per second for it. The synth's steady cost here is 0.8 to 1.1 % per slot. Not timed per call in this benchmark.
- **Freeze period search (`PeriodFinder::estimate` and `lock`).** The autocorrelation runs over a decimated window (`SEARCH_RATE` 12 kHz, `LAG_MAX` 480) and only when the freeze switches on, not per sample. Steady cost is 0.1 to 0.4 %, which is what a per-sample pass looks like, so the lock cost itself is invisible to this benchmark. The lock copies `need` samples per channel and runs the search once. Not measured as a burst.
- **Dense reverb (`Dense` / `Reverb` in `src/effects.rs`).** An 8-line feedback delay network with an explicit 8 by 8 Hadamard mix per sample. It returns early when off (`fade.next() == 0`), which is why the off cost is zero. At maximum decay and mix, 0.3 to 1.0 %.
- **NAM amp (`src/amp.rs`, `src/nam/`).** Not measured. The benchmark loads no model, so `has_model()` is false and the pedal passes through at about 0.0 to 0.1 %. A real capture (the NAM WaveNet or LSTM) is much heavier, and that cost is the largest unknown on this board. Measuring it needs a `.nam` file, which this sandbox does not have.
- **Built-in cab (`src/cabinet.rs`).** Biquad stages (up to `MAX_STAGES` 7) per channel, plus a crossfade. 0.2 to 0.6 %. Cheap.
- **Bucket-brigade chorus (`src/pedals.rs` `Chorus`, with `src/analogue.rs`).** 0.2 to 0.5 % per slot. The brigade's delay is an interpolated read, which is a few multiplies per sample.

## Options

1. **Do nothing now; record the budget.** The measured board is far inside budget, and the code already skips off pedals (`fade.off()` returns early in the NAM and Cab paths and the reverb path). This costs nothing and leaves the audio thread unchanged.
2. **Add a bench binary that doesn't ship (a `[[bench]]` or an example) and run it in CI.** This would catch a regression in the per-pedal numbers. It needs a new CI job, which the ruleset does not require, so it is optional.
3. **SIMD the hot inner loops (the reverb's Hadamard mix, the phaser's all-pass chain, the synth's NSDF).** Speculative: the measured cost does not justify it, and the phaser is the only pedal above 2 %. Any SIMD change would have to keep the bit-exact bypass and the no-denormal rules.
4. **FFT-based NSDF for the synth MPM.** The current MPM is a direct O(window × lags) NSDF on 8 kHz decimated samples, every 10 ms. An FFT autocorrelation (as `src/pitch.rs` does at full rate with `realfft`) would be faster for the 512 to 1024 window, but it has not been prototyped or timed here, and the MPM's key-maximum rule and sub-octave guard (ADR 0034) would have to be kept exactly. Worth prototyping only if the MPM check shows up as the peak cost in the follow-up burst measurement.
5. **Denormal handling.** Already in place: the code flushes state (`flush` on the reverb and freeze feedback), and `nan_free_with_everything_on_at_extremes` guards the output. Not measured for denormal-heavy tails, which would need a silence-after-decay benchmark.

## Recommendation

Choose option 1 now. Record the following per-slot budget, based on the 48 kHz / 256-frame column and rounded up:

| Pedal class | Budget (% of one core per slot, 48 kHz) |
|---|---|
| Light (EQ, tuner, gate, comp, tremolo, freeze, cab) | 0.5 |
| Medium (chorus, flanger, wah, reverb, oct, fuzz, delay, filter) | 1.0 |
| Heavy (drive, synth, phaser, bitcrusher) | 1.5 |
| NAM amp | to be measured with a real model before a budget is set |

With those figures, a worst-case board of seven heavy slots is about 10 % of a core, which leaves a wide margin on a laptop.

Then, before shipping any new heavy pedal or a larger NAM model, measure the two open items below.

## Caveats and open items

- **NAM is not measured.** This is the largest gap. Measure a real capture at 48 and 96 kHz with the 64 and 256 buffers, as a follow-up.
- **Bursts are not measured.** Time one MPM call, one freeze `lock()` and the reverb's first note, and report the peak against the buffer deadline (for example, 64 frames at 48 kHz is 1.33 ms).
- **The settings are not swept.** Only one knob setting per pedal was run. Worst cases such as the phaser at maximum rate and depth, or the synth at maximum voices, may be higher.
- **The signal is synthetic.** Real bass has transients and silence. Silence can make denormal problems appear, and this run never produced silence after the warm-up.
- **Run-to-run noise** is about ±0.3 percentage points per row. The per-pedal numbers are indicative, not precise.
- **The machine is not recorded.** Treat the percentages as relative to this sandbox.
- **This is a proposed ADR.** It does not describe built code, and the budget above is a proposal, not something the plugin enforces.

## What was built

- **Option 1, as recommended: no optimisation.** The audio thread is unchanged except for the oversampling added by ADR 0053, which costs about the same as the old clippers (see below).
- **The benchmark** is `cpu_board_report` in `src/pedals.rs`, an `#[ignore]` test. The prototype `src/cpu_research.rs` is deleted; its per-pedal method is the one in the benchmark.
- **The budget** in the table above stands. Checked against the benchmark run on the merged tree (per slot, % of one core, 48 kHz / 256 frames, which is the column the budget is set from): Drive 0.57, Fuzz 0.35, Di 0.42, Phaser 0.92, Synth 0.77, Crush 0.62, all inside their classes. At 96 kHz with 256 frames the phaser reaches 2.44, above the heavy class's 1.5 budget. Nothing is changed for it; this is the open item for the phaser's next pass.
- **The overdrive's cost** rose from 0.48 to about 0.57 per slot at 48 kHz / 256 frames, and the fuzz's from 0.23 to 0.35, after the 2x clippers (ADR 0053). The numbers are noisy (about ±0.3 points per row, as the research measured), so read the rise as small.
- **Still open**: the NAM model, the burst (not steady-state) costs, and the settings sweep, all listed under Caveats above.
