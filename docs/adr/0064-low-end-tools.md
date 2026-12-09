---
status: accepted
---

# Low-end tools: a sub enhancer, psychoacoustic bass, a rumble filter and a low-end mono

This ADR records research on four low-end tools for the bass board: a sub-harmonic enhancer that follows the note, psychoacoustic bass (harmonics that make a bass read on small speakers), a fixed infrasonic rumble filter, and a low-end mono control for split boards. For each it gives measurements from test-only prototypes, and says whether it belongs as a new pedal, inside the Output column, or nowhere. Nothing in the plugin changes: the prototypes are in `src/low_end_research.rs`, registered under `#[cfg(test)]` in `src/lib.rs`, and the tests print the numbers below (`cargo test --lib low_end_research -- --nocapture --test-threads=1`).

## Method and limits

- Synthetic plucks at 48 kHz: harmonics that decay together, and a 3 ms noise click at onset. Notes: E1 41.2 Hz and B0 30.87 Hz (bass harmonics `[1, .5, .33, .25, .2]`), bright E1 and B1 61.74 Hz (`[1, .8, .6, .45, .3]`), an E1+B1 chord, and a fast passage of eight 16th notes from E1 to D2 at 125 ms each.
- The sub tracker is the octaver's (ADR 0030): a 260 Hz low-pass, upward crossings with 5% hysteresis, a 0.6-period dead time, and a running period. Its level uses the octaver's gate (20 Hz follower, closed below 1% of a ~1 s slow peak).
- "Speaker" means a 2nd-order 150 Hz high-pass. That is an assumption standing in for a small speaker or phone, not a measured device.
- No listening test has been done. Every sound claim below needs a listen on a real bass.
- Latency: every prototype is causal IIR or per-sample, so 0 samples are added. The sine sub and harmonics would add no look-ahead.
- Cost is not measured in release; the estimates are per-sample operation counts.

## 1. Sub-harmonic enhancer (a sine that follows the note)

The prototype (`Sub` in the research file) is the octaver's tracker driving a sine at half the note's frequency, not the square. Its phase is reset on every other accepted cycle start, so it re-locks to the note once per sine cycle.

| Case | Cycles | Off (>50 cents) | +1 oct | -1 oct | 2nd harm. | 3rd harm. | Click ratio |
|---|---:|---:|---:|---:|---:|---:|---:|
| E1 bass pluck | 28 | 0.0% | 0 | 0 | 0.001 | 0.180 | 6.8 |
| B0 bass pluck | 21 | 0.0% | 0 | 0 | 0.001 | 0.232 | 12.7 |
| E1 bright pluck | 28 | 0.0% | 0 | 0 | 0.001 | 0.227 | 9.1 |
| B1 bright pluck | 43 | 0.0% | 0 | 0 | 0.000 | 0.156 | 3.9 |
| E1+B1 chord (follows E1) | 43 | **100%** | 43 | 0 | 1.425 | 0.123 | 29.9 |
| Fast 16ths E1–D2 | 15 | 26.7% | 0 | 0 | - | - | - |

Harmonic columns are the sub's 2nd and 3rd harmonic relative to its fundamental (Hann-windowed Goertzel over 0.3–0.9 s). A pure sine is 0 on both. The click ratio is the largest sample-to-sample step divided by a smooth sine's step at the same amplitude: about 1 for a clean sine, and well above 1 here.

Reading:
- On single plucks the tracker finds every cycle, with no octave errors. The dead time and hysteresis work as they did for the octaver.
- The sine is **not clean**. Its 3rd harmonic is 16–23% of its fundamental, and its click ratio is 4–30. The phase reset every second cycle is a step in the output, and the NCO drifts between resets. A square's 3rd harmonic is 33%, so this is not a clear win on the spectrum, and the clicks are audible as a tick on every reset.
- **The chord fails.** The sub sits an octave above the intended E1 sub for every cycle (100% off, all counted as +1 octave). This is the same failure the octaver had before its dead time (ADR 0030, 68% on the old baseline): a flip or tracker that locks on B1's crossings. The octaver's Tracked mode fixes it for the square (2.4% off in ADR 0030's measurement); this sine prototype does not.
- The fast passage is 27% off, the same order as ADR 0030's open question: the 40 ms skip after each note change may not cover the tracker's re-lock.

Options:
1. **A new pedal.** Not recommended. It repeats what the octaver's Tracked mode already does (a -1 and -2 octave tracked sub), and the sine version is worse on every measure here.
2. **A Sine shape inside the octaver.** Possible later: an enum on the existing octaver, default off. It needs its phase reset to crossfade over a few ms rather than step, and the chord rule of ADR 0030 before it is any better than the square.
3. **Nowhere for now.** Recommended.

**Verdict: nowhere.** The octaver's Tracked mode covers the sub. Revisit a sine shape as an octaver option only after a crossfaded phase reset brings the click ratio near 1 and the chord rule is fixed.

## 2. Psychoacoustic bass (missing-fundamental harmonics)

Two prototypes add harmonics to a bass, to make it audible on a small speaker: `tracked harmonics` adds sines at 2×, 3× and 4× the tracked note, phase-locked to its cycle starts and following its level (gain 0.5, 0.33, 0.25 relative to the fundamental); `waveshaper` adds 0.3 × x|x| scaled to the note's peak. The inputs are a thin E1 (`[1, .1, .03]`, which has little 2nd harmonic) and a normal E1 bass.

| Input | Variant | Speaker (>150 Hz) | Full band | Virtual pitch | r |
|---|---|---:|---:|---:|---:|
| thin E1 | dry | −36.0 dBFS | −14.3 dBFS | 41.2 Hz | 1.00 |
| thin E1 | tracked harmonics | −17.0 dBFS | −8.8 dBFS | 41.2 Hz | 1.00 |
| thin E1 | waveshaper | −34.1 dBFS | −12.4 dBFS | 41.2 Hz | 1.00 |
| E1 bass | dry | −23.2 dBFS | −12.7 dBFS | 41.2 Hz | 1.00 |
| E1 bass | tracked harmonics | −16.2 dBFS | −8.2 dBFS | 41.2 Hz | 1.00 |
| E1 bass | waveshaper | −21.2 dBFS | −11.1 dBFS | 41.2 Hz | 1.00 |

"Virtual pitch" is the strongest normalised autocorrelation lag in 30–80 Hz of the speaker band over 0.3–1.0 s.

Reading:
- **The tracked harmonics put about 19 dB more into the speaker band** for the thin E1 (−36 → −17 dBFS), and the waveshaper about 2 dB. Those are the numbers that matter for a phone speaker: the bass is present there at all.
- **The virtual-pitch measure does not discriminate.** It reads 41.2 Hz at r = 1.00 for every variant, including dry, because the dry input's own 3rd harmonic (123 Hz) already makes the high-passed signal periodic at the fundamental. So this measure cannot show that the harmonics help the pitch. A listening test, or a measure that removes the input's harmonics first, is needed before any claim about pitch.
- The harmonics raise the full band by about 5.5 dB in the tracked case. That is a loudness change as well as a tone change, so auto gain (ADR 0022) would have to see it.

Options:
1. **A new pedal.** Possible, but it is a sound stage with a level change, and the octaver's harmonic content already overlaps it.
2. **A switch in the Output column**, off by default, for playback on small speakers. It is applied last, after the board and before auto gain. It changes nothing when off, so `every_pedal_off_is_a_bit_exact_bypass` still holds.
3. **Nowhere.**

**Verdict: inside the Output column, as an off-by-default switch, after a listening test on a phone or laptop.** The measures say it adds bass to the speaker band; they do not say it sounds right.

## 3. Infrasonic rumble filter (20–30 Hz)

Fixed high-pass Butterworth filters, with the magnitude in dB at 10.3 Hz (E1 −2 octaves, the octaver's sub2), 15 Hz (the injected rumble), 20 Hz, 25 Hz, 30.87 Hz (B0) and 41.2 Hz (E1). The 15 Hz column is measured on a 15 Hz sine through the filter, Hann-windowed.

| Filter | 10.3 | 15 | 20 | 25 | 30.87 (B0) | 41.2 (E1) | 15 Hz processed |
|---|---:|---:|---:|---:|---:|---:|---:|
| HP 2nd, 20 Hz | −11.8 | −6.2 | −3.0 | −1.5 | **−0.7** | −0.2 | −6.2 dB |
| HP 4th, 20 Hz | −23.7 | −12.4 | −6.0 | −3.0 | −1.4 | −0.5 | −12.4 dB |
| HP 2nd, 25 Hz | −15.5 | −9.4 | −5.4 | −3.0 | −1.6 | −0.6 | −9.4 dB |
| HP 2nd, 30 Hz | −18.6 | −12.3 | −7.8 | −4.9 | −2.8 | −1.1 | −12.3 dB |
| HP 4th, 25 Hz | −31.0 | −18.8 | −10.7 | −6.0 | −3.1 | −1.1 | −18.8 dB |

Reading:
- A 30 Hz cut costs the B0 (30.87 Hz) 2.8 dB at 2nd order and more at 4th. The AGENTS rule says to track down to 25 Hz, and a 30 Hz filter fails that rule. A 25 Hz filter costs B0 1.6 dB at 2nd order and 3.1 dB at 4th.
- A 2nd-order 20 Hz filter is the only one here that keeps B0 within 1 dB (−0.7 dB) while taking 15 Hz rumble down by 6 dB and the E1 −2 octave (10.3 Hz) down by 12 dB.
- Phase and group delay are not measured here. The filter is causal IIR, so it adds no latency the host sees, but its phase shift at 41 Hz is unmeasured and is one thing to check by ear on a bass.

Placement:
- **Input:** before the tuner and the effects. The tuner would hear a changed B0, and every effect would get the filtered signal (compressor, envelope and drive would see less rumble). But the octaver's sub2 is produced after the input, so it would still reach the speakers.
- **Output:** after the board, before auto gain (`listen_out`). This removes the rumble that the octaver and the drive create, and the tuner and effects see the full bass. This is the better place.

Options:
1. **Always on.** Changes every session's sound a little (−0.7 dB at B0) and breaks the bit-exact bypass when every pedal is off, which AGENTS says must hold.
2. **An Output-column switch, off by default.** Keeps the bypass exact and leaves old sessions unchanged. Needs one new parameter id and a default.
3. **Nowhere.**

**Verdict: inside the Output column, as a 2nd-order 20 Hz high-pass behind a switch that defaults to off, placed after the board and before auto gain.**

## 4. Low-end mono (below 120 Hz)

A Linkwitz–Riley 4th-order split at 120 Hz on each channel (two Butterworth 2nd-order low-passes per channel, with the high band as input minus that low band so the bands add back exactly). Below 120 Hz both channels become their mean. Two cases: an in-phase pseudo-stereo bass (the right channel is the left, 0.8×, delayed 5 ms) and an anti-phase one (the right channel is −0.8× the left).

| Case | Low correlation before | After | Low level L | Low level R |
|---|---:|---:|---:|---:|
| 5 ms delayed, in phase | 0.09 | 1.00 | −3.5 dB | −1.6 dB |
| Anti-phase | −1.00 | 1.00 | **−20.0 dB** | **−18.1 dB** |

Reading:
- The sum is clean and mono, and the highs are untouched by construction.
- **The anti-phase case shows the risk.** A bass whose channels are out of phase cancels to nearly nothing when summed to mono: −20 dB. A stereo bass with a phase-inverted channel (some chorus and some stereo effects) would lose most of its low end. So the control must be off by default, and it should note this in its help.
- In the in-phase case the 5 ms offset decorrelates the low band (0.09), and the mean costs 1.6–3.5 dB of level. That is the price of the mono sum, not a bug.
- Cost: four biquads per channel and a sum, zero latency.

Options:
1. **A new pedal.** Not needed: the mono step is a few multiplies at the end of the chain, and a pedal would sit where the output is.
2. **An Output-column switch, off by default.** Applied after the board and before auto gain, as the rumble filter is.
3. **Nowhere.** Merge already pans (ADR 0019), so split boards can place bass left or right; but a split board has no way to keep the low end mono without the Splitter's crossover, which is separate from this.

**Verdict: inside the Output column, as an off-by-default "mono below 120 Hz" switch, documented with the anti-phase warning.** The Splitter's crossover is already at a frequency set elsewhere; this control is separate and does not change it.

## Summary

| Tool | Measured result | Verdict |
|---|---|---|
| Sub enhancer (sine) | 0% off on single plucks; chord 100% off (+1 oct); clicks 4–30 at phase resets; 3rd harmonic 16–23% | **Nowhere** now. Octaver's Tracked mode already covers the sub. |
| Psychoacoustic harmonics | +19 dB into a 150 Hz-high-passed speaker band (thin E1); virtual pitch cannot discriminate | **Output column**, off by default, after a listen |
| Rumble filter | 2nd-order 20 Hz: −0.7 dB at B0, −6 dB at 15 Hz, −12 dB at 10.3 Hz | **Output column**, a switch, off by default, before auto gain |
| Low-end mono | In-phase: −1.6 to −3.5 dB; anti-phase: −20 dB | **Output column**, a switch, off by default, with the anti-phase warning |

## Recommendation

1. Build nothing for the sub enhancer. Keep the octaver's Tracked mode as the sub.
2. In a later change, add to the Output column three off-by-default switches: a 20 Hz rumble high-pass, a mono-below-120 Hz sum, and a small-speaker harmonic stage. Each is one parameter with its own id, default off, so the bit-exact bypass and every saved session hold.
3. Before the harmonic stage ships, do a listening test on a phone or laptop speaker, with a DI and an amp. The autocorrelation measure here cannot judge it.
4. Before the mono switch ships, its help text must say that out-of-phase channels cancel.

## Consequences

- Nothing in the plugin changes. The prototypes are test-only and not built into the plugin's binary.
- The sine sub prototype's clicks and its chord failure are recorded, so nobody repeats them without the fix.
- The virtual-pitch measure is known to be saturated; a future pitch measure must remove the input's own harmonics first.
- Every number is from synthetic signals and an assumed speaker. The sound claims need a listen.

## What was built

- **Three switches in the Output column**, under AUTO, all off by default: **RUMBLE** (a second-order 20 Hz high-pass), **MONO LOW** (below 120 Hz: a Linkwitz-Riley pair per channel, the low band summed to the mean and the high band kept; the high band is a matching high-pass, not the input minus the low band, because a cascaded low-pass's complement leaks low end back), and **SMALL SPK** (harmonics 2, 3 and 4 of the tracked note, scaled to its level).
- **The sub enhancer is not built**, as recommended. The octaver's Tracked mode is the sub.
- **The small-speaker stage tracks the note** with the octaver's tracker (ADR 0030, copied into `src/output_tools.rs`), so it's the tracked variant the research measured (+19 dB in the 150 Hz band), not the waveshaper.
- Each switch fades over 5 ms, runs after the board and before AUTO, and adds no latency. Off, it's a bit-exact bypass (`every_tool_off_is_a_bit_exact_bypass`).
- Each switch's hover text carries the anti-phase warning (MONO LOW) and the listening advice (SMALL SPK).
- Presets leave the four switches out, like Input and Output.
- Tests in `src/output_tools.rs` cover the rumble's cut and B0 level, the mono sum's in-phase and anti-phase behaviour, and the harmonics' reach above 150 Hz.
- Not checked by ear yet: whether SMALL SPK sounds right on a phone or laptop, which the ADR asks for before shipping.
