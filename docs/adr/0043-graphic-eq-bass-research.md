---
status: accepted (built)
---

# Graphic EQ for bass: band centres, Q, summed accuracy and a gyrator core

Research for the graphic EQ (ADR 0010). The prototypes were test-only in `src/eq_research.rs`; that file has been removed, and the built parts are in the plugin (see "What was built"). The numbers below come from that prototype run; they are model results (the RBJ biquads the plugin uses, and a tanh stage standing in for a gyrator), not measurements of a real pedal or a real bass.

## Where the current pedal stands

The shipped EQ is seven constant-Q peaking bands (Q 1.4, about one octave wide) at 50, 120, 400, 500, 800 Hz, 4.5 and 10 kHz, each ±15 dB, plus a ±15 dB level.

Measured:

- **Summed error at the centres.** Each band's own centre reads its slider only when its neighbours are flat. With 500 random slider sets, the summed response at a centre misses its slider by 2.61 dB on average and by up to 15.37 dB.
- **The 400 and 500 Hz pair fights.** Two neighbouring boosts at +15 give +26.3 dB at 448 Hz, against +15.0 dB for 400 Hz alone. A single slider's worth of boost becomes a 26 dB hump in the mids, and a cut the same. This is the largest single problem in the layout.
- **Full boost.** All sliders at +15 peak at +32.1 dB near 472 Hz; all at -15 trough at -32.1 dB.
- **Low end.** The 50 Hz band at +15 gives only +3.4 dB at 25 Hz, +5.1 at 30 Hz and +10.2 at 40 Hz. A bass player who boosts the lowest slider to get weight gets less than a third of the slider at the 25 Hz the plugin promises to track.
- **Cost.** About 11.8 ns per sample per channel for seven biquads in release (this machine). Zero latency.

## Options

Four layouts, all with the same seven-slider count and the same ±15 dB range:

- **Current:** 50, 120, 400, 500, 800 Hz, 4.5k, 10k at Q 1.4 (ADR 0010).
- **Bass centres at Q 1.0:** 40, 100, 250, 630, 1.6k, 4k, 10k Hz, each about 1.3 octaves from the next, so no two neighbours share a hump; Q 1.0 is a wider, more graphic-like band.
- **Bass centres at Q 1.4:** the same centres at the current Q.
- **Bass centres, proportional Q 0.5:** the Q at 1.4 narrows as a band boosts (Q = 1.4 · 10^(0.5·g/20)) and widens as it cuts, which is how gyrator bands behave.

Pre-warp is a separate option, applied to any layout: the slider gains are solved (Gauss-Seidel, up to 24 sweeps, about 14 µs per slider change) so the summed response at each centre equals its slider. The slider keeps meaning "the level at this band"; the band filters behind it are pushed apart from their slider values.

## Measured results

**Summed error at the centres, 500 random slider sets** (raw = slider as band gain; warp = pre-warped):

| layout | raw max | raw mean | warp max | warp mean | largest band gain used |
|---|---|---|---|---|---|
| current, Q 1.4 | 15.37 dB | 2.61 dB | 7.73 dB (at ±30 limit) | 0.050 dB | 30.0 dB (limit) |
| bass centres, Q 1.0 | 6.85 dB | 1.85 dB | 0.010 dB | 0.001 dB | 23.0 dB |
| bass centres, Q 1.4 | 4.12 dB | 1.09 dB | 0.009 dB | 0.000 dB | 18.6 dB |
| bass centres, prop-Q 0.5 | 11.69 dB | 1.97 dB | 0.009 dB | 0.000 dB | 23.3 dB |

With the pre-warp limit lifted, the current layout converges to 0.006 dB but needs 42.1 dB of band gain, so it is not a fix the ±15 dB sliders can carry on the current centres. The bass layouts converge to 0.01 dB inside a 23 dB internal limit.

**Full boost and cut** (every slider at ±15, summed):

| layout | +15 all: peak | -15 all: trough |
|---|---|---|
| current | +32.1 dB at 472 Hz | -32.1 dB at 472 Hz |
| bass, Q 1.0 | +23.0 dB at 249 Hz | -23.0 dB at 249 Hz |
| bass, Q 1.4 | +19.8 dB at 249 Hz | -19.8 dB at 249 Hz |
| bass, prop-Q 0.5 | +16.0 dB at 249 Hz | -30.6 dB at 253 Hz |

**Two neighbours at +15:** current 400 + 500 gives +26.3 dB at 448 Hz; bass 100 + 250 gives +17.1 dB at 101 Hz.

**Low end, lowest band only** (gain in dB at 25 / 30 / 40 / 50 Hz):

| layout | +15 on the lowest band | -15 on the lowest band |
|---|---|---|
| current, 50 Hz | +3.4 / +5.1 / +10.2 / +15.0 | -3.4 / -5.1 / -10.2 / -15.0 |
| bass, Q 1.0, 40 Hz | +7.7 / +10.6 / +15.0 / +11.8 | -7.7 / -10.6 / -15.0 / -11.8 |
| bass, Q 1.4, 40 Hz | +5.7 / +8.7 / +15.0 / +10.2 | -5.7 / -8.8 / -15.0 / -10.2 |
| bass, prop-Q 0.5, 40 Hz | +1.8 / +3.8 / +15.0 / +5.1 | -10.7 / -12.9 / -15.0 / -13.6 |

**Gyrator core, harmonics:** a 50 Hz tone at 0.25 (-12 dBFS) through a +15 dB band at 50 Hz, then a tanh stage with knee `drive` (output = drive · tanh(y / drive)):

| knee | fundamental | 3rd / fundamental |
|---|---|---|
| none (linear) | 1.41 | 0 % |
| 2.0 | 1.26 | 3.7 % |
| 1.0 | 0.98 | 11.1 % |
| 0.5 | 0.60 | 22.6 % |

**Cost** (release, this machine): seven bands in two channels, 11.8 ns per sample per channel. A proportional-Q set (seven peaking coefficients, recomputed each 64-sample block) costs about 294 ns per block, 4.6 ns per sample. Pre-warp costs about 14 µs per slider change. Latency is zero for every option.

## Trade-offs

- **Band centres.** Bass centres remove the 400/500 hump and spread the bands over the range where a bass is shaped. They change what an old session sounds like, since the same saved band id would then sit at another frequency. The 50 Hz band becomes 40 Hz, which gains a little at 25 Hz (+5.7 dB against +3.4 dB) but stays far short of the slider. A low shelf is the real answer to low-end tracking and is not measured here.
- **Q.** Q 1.0 is wider and more "graphic": neighbours overlap more, so the raw error is larger (6.9 dB against 4.1 dB at Q 1.4), but the warp removes that. Q 1.4 keeps the current character.
- **Proportional Q.** It gives the gyrator feel, but on boosts it narrows the band, so a +15 at 40 Hz lifts 25 Hz by only +1.8 dB, and a cut is deeper at 25 Hz (-10.7 dB). That makes the low end less solid, the opposite of what a bass wants. The raw error is the worst of the four. Reject for the low bands.
- **Pre-warp.** It gives the largest accuracy gain of anything measured (raw 4.1 dB mean down to 0.000 dB) at 14 µs per change and no per-sample cost. Cost: the internal band gains go past ±15 dB (up to about 23 dB), so the band's own peak no longer equals its slider. A user who reads the band filter's gain in the editor's display would see the pre-warped value, not the slider; the display should draw the summed response.
- **Gyrator core.** A tanh knee at 2.0 gives a soft 3.7 % third harmonic at -12 dBFS with +15 dB of boost, which is a plausible bass-amp colour. At 1.0 or 0.5 the 3rd is 11 % and 23 %, which is too much for a clean EQ. The tanh model is a stand-in, not a measured inductor: its harmonics, its level dependence and its Q drift are not what a real gyrator does.
- **Level.** The ±15 dB level isn't the problem; the summed peak is. All sliders at +15 can reach +32 dB (current) or about +20 dB (bass Q 1.4), which the output stage has to absorb. The Output auto gain (ADR 0022) already handles level after the chain, so no new level control is needed.

## Recommendation

1. **Adopt bass centres at Q 1.4** (40, 100, 250, 630, 1.6k, 4k, 10k Hz) with the pre-warp, as a follow-up to ADR 0010. Give the bands new ids (`eq_b40`, `eq_b100`, …) and keep the old ones as hidden, unused parameters, so saved sessions keep loading as they do now (`the_v0_1_0_ids_that_were_replaced_still_load_but_are_hidden`). Old sessions would otherwise change sound. Choose between this and keeping the current centres plus only the pre-warp; the pre-warp on the current centres needs 42 dB of band gain and is not safe with ±15 sliders.
2. **Adopt the pre-warp** for every layout. The editor should draw the summed response, and the sliders keep their meaning. Keep the internal limit at about ±30 dB.
3. **Reject proportional Q** for the bands below 1 kHz. Revisit only for the 4k and 10k bands if a listening test asks for it.
4. **Gyrator core: off by default**, if built at all. If it is wanted, use a knee of 2.0 on the EQ output as a switchable "analogue" option, and measure it against a real gyrator EQ before committing to the number.
5. **Keep the level at ±15 dB** and leave the headroom to Output's auto gain.
6. **Low end:** the peaking bands can't deliver 25 Hz tracking. Propose a separate follow-up ADR for a low shelf on the lowest band, measured the same way.

## Not measured

- Real hardware: no bass graphic EQ was measured or compared; band centres and Q are from the design reasoning above, not from a datasheet.
- Listening: nothing here has been heard on a bass.
- The gyrator harmonics are from a tanh stand-in.
- Timings are for one release build on one machine.

## What was built

Recommendations 1, 2, 3 and 5 are built; 4 and 6 are not.

- **Band centres** are 40, 100, 250, 630, 1.6k, 4k and 10 kHz, Q 1.4 (`EQ_BANDS_HZ`, `EQ_Q` in `src/pedals.rs`). The new ids are `eq_b40`, `eq_b100`, `eq_b250`, `eq_b630`, `eq_b1k6`, `eq_b4k` and `eq_b10k2`. The 10 kHz band can't take `eq_b10k`, which the v0.2.x band already uses, so it is `eq_b10k2`.
- **The old bands** (`eq_b50`, `eq_b120`, `eq_b400`, `eq_b500`, `eq_b800`, `eq_b4k5`, `eq_b10k`) stay registered and hidden, unused, so v0.2.x sessions load (`the_v0_1_0_ids_that_were_replaced_still_load_but_are_hidden`). Those sessions open with the new bands flat, as ADR 0010 did for v0.1.0. There is no switch back to the old sound.
- **Pre-warp** (`eq_prewarp`): the filter gains are solved, Gauss-Seidel with up to 24 sweeps and each filter driven to at most ±30 dB, so the summed response at each centre equals its slider. `Eq::set` solves it only when a slider or the sample rate changes, not every block, so the audio thread does no solve during steady playback. A test checks 40 random slider sets land within 0.1 dB at each centre.
- **Editor**: the curve is the summed response from the same pre-warped gains, so it passes over each slider at its band's frequency. Each slider now sets the summed level at its own centre.
- **Level** stays at ±15 dB. The all-+15 response is kept under 30 dB by the test `a_full_boost_stays_bounded`.
- **Flat, on**: a test checks that an EQ that is on with every slider at 0 is a bit-exact bypass.

Not built: proportional Q (recommendation 3, rejected for the low bands) and the gyrator core (recommendation 4). The low-end shelf (recommendation 6) is a separate follow-up.

## Consequences

- `src/eq_research.rs` is deleted. Its useful checks are the tests above; the cost and the harmonic and headroom numbers stay in this ADR.
- Cost: pre-warp is about 14 µs per slider change (release, this machine, from the prototype). The per-sample cost is the same seven biquads as before.
- Sessions saved with v0.2.x open with a flat EQ; their band settings aren't converted, since the bands don't line up.
