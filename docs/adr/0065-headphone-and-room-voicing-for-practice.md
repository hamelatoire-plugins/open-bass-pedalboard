---
status: accepted
---

# Headphone and room voicing for practice: an Output switch for crossfeed, not a new pedal

Practising a bass on headphones sounds unlike the same bass in a room with a cabinet. The built-in cabinet (ADR 0040) is voiced for a speaker in a room, and headphones take away two things the ear uses: the acoustic crossing of the two ears, and the physical feel of the lowest notes. This research asks what a headphone voicing should do, where it belongs (a new pedal, an Output-column switch, or a mic option of the Cab IR pedal), and whether it can add no latency. Its answer: **an Output-column "Headphones" switch with a crossfeed, normalised to keep the mono level, and no new pedal.** A room simulation is not recommended for v1. The felt-bass cue is a small, optional stage, not measured against any headphone. Nothing in the plugin is changed by this ADR; the prototypes are test-only in `src/headphone_research.rs`.

## What was measured

Run with `cargo test --lib headphone_research -- --nocapture --test-threads=1` at 48 kHz. Each tone is a whole-hertz Goertzel measurement over two seconds, after one second of warm-up.

**Crossfeed.** A first-order-style second-order low-pass at 700 Hz (Q 0.5) feeds the opposite ear at -6 dB (g = 0.5). Two forms: **A**, the direct path at unity, so a mono signal gets the crossed low end added; **B**, the whole output divided by 1 + g, so a mono signal keeps its level at the top.

| f (Hz) | Separation, A and B (dB) | Mono gain, A (dB) | Mono gain, B (dB) |
|---|---|---|---|
| 50 | 6.0 | +3.49 | -0.03 |
| 100 | 6.2 | +3.39 | -0.14 |
| 300 | 7.5 | +2.46 | -1.06 |
| 1000 | 15.7 | -0.39 | -3.92 |
| 3000 | 31.9 | -0.20 | -3.73 |

Separation is the same for A and B, because normalisation scales both ears alike. What differs is the mono level. A boosts the bass of a mono source by 3.5 dB, which is wrong for a bass: the sum of a bass pushes the low end forward. B keeps the bass level and takes 3.7 dB off the top of a mono source. **Latency:** an impulse in one channel comes out at sample 0 in both ears. The crossfeed is a causal IIR with no delay.

**Early reflections.** Six taps from 7 to 41 ms, alternating left and right at 0.10 to 0.35 gain. The dry path's first sound is at sample 0, so the dry path has zero latency, and the reflections are a wet add-on like the Reverb pedal. The wet energy is -4.6 dB against the dry. **This is a prototype shape, not measured against a room.** It shows the structure is cheap and zero-latency; it does not say what a room sounds like.

**Room modes.** The first axial modes of a room, f = 343 / (2 L):

| L (m) | 1st mode (Hz) | 2nd mode (Hz) |
|---|---|---|
| 3 | 57.2 | 114.3 |
| 4 | 42.9 | 85.8 |
| 5 | 34.3 | 68.6 |
| 6 | 28.6 | 57.2 |

A +6 dB peak at 42.9 Hz with Q 8 is +2.7 dB at 40 Hz and +2.7 dB at 46 Hz, and under 0.4 dB by 55 Hz. A 4 m room's mode is narrow and sits at the bottom of a bass's range.

**Felt low end.** A band (35 to 90 Hz) with a second harmonic added, x + k x², then a 20 Hz high-pass to remove the DC. Input 41 Hz at amplitude 0.5. The 41 Hz fundamental does not move (-6.02 dB at every k), and the 82 Hz second harmonic is:

| k | 82 Hz (dB) | 82 Hz relative to 41 Hz (dB) |
|---|---|---|
| 0 | -152.6 | -146.6 |
| 0.1 | -42.4 | -36.4 |
| 0.3 | -32.8 | -26.8 |
| 0.6 | -26.8 | -20.8 |

The shaper is zero-latency (impulse first sound at sample 0). At k = 0.3 the harmonic is 27 dB below the fundamental, a faint cue on purpose.

## What was not measured

- **No headphone was measured.** The crossfeed and the harmonic are checked against their own formulas, not against a headphone's response. A headphone's sub-40 Hz roll-off, which is the thing the felt-bass stage is for, needs a real headphone and a measurement microphone.
- **No room was measured.** The mode table is the arithmetic of a box; a real room's modes depend on its shape, its absorption and where the bass stands.
- **Nothing was listened to** on a real bass or a real headphone. Crossfeed and the harmonic change the sound, and only a listening test can say whether they help.

## Options

1. **A new pedal, "Headphones".** Clean and self-contained, and it could carry a room and a felt-bass stage together. But it takes one of the seven slots and a Pedal number (ADR 0013, ADR 0018), and it is a monitoring correction, not a tone, so a player who wants the sound on a speaker would need to leave it out. A slot taken for a correction is a poor use of one.
2. **An Output-column "Headphones" switch.** The Output column (Input, Output, auto gain ADR 0022) is already the place for settings that are about the whole board, not one effect. A switch there is bypassed with one click, adds nothing to the chain, and needs no slot or Pedal number. Its crossfeed and optional harmonic stage are pure processing after the board, zero latency. **Recommended.**
3. **A mic option of the Cab IR pedal** (an "on headphones" mic). This would make the crossfeed a property of one cabinet. Headphones are a property of the listener, not the cabinet, so the cabinet is the wrong owner; a Cab IR preset would also carry a headphone setting it should not.
4. **A room simulation as a Reverb option.** The Reverb (ADR 0032) already is a room. A Headphones switch could ask for a Reverb room setting, but the early reflections here are an illustration, not a room, and a room mode is a property of a room the player is in. Leave it to the Reverb pedal and don't build a room into the monitor.

## Recommendation

**Build option 2: an Output-column "Headphones" switch, off by default, with crossfeed in form B (normalised).** Reasons:

- **It is a monitor setting.** It sits beside Output and Auto gain, so it is a property of the listener, and presets can leave it out (ADR 0020 saves the board; Input and Output are kept out of presets, `KEPT`).
- **Normalised crossfeed keeps the bass level.** Form A adds 3.5 dB to a mono bass's low end, and that would be the first thing a player hears as wrong. Form B costs 3.7 dB at the top of a mono source, which is a smaller, easier change.
- **Zero latency and no allocation** if the filters are set off the audio thread, as the cabinet's are (ADR 0040).
- **Bit-exact when off**, as every pedal is (ADR 0003): the switch off must be `every_pedal_off_is_a_bit_exact_bypass`-safe.

The **felt-bass harmonic stage** is optional and not recommended for v1. Its cue is faint at the chosen k (27 dB below the fundamental) and unverified on a headphone. Build it only after a listening test on a headphone has shown the low end is worth it.

**Room simulation** is not recommended for the monitor. It belongs to the Reverb pedal, where a player chooses it.

## Consequences

- **One new Output parameter and one id**, beside the existing ones, never renumbered (AGENTS.md). Off gives the current output exactly.
- **No new Pedal number, no new slot.**
- **Zero reported latency**, as the crossfeed is causal and IIR.
- **Presets** leave the switch out, like Input and Output, so a preset does not turn headphones on for a speaker.
- A 700 Hz crossover and -6 dB level are design values. They need a headphone measurement and a listening test to tune.

## Next steps

1. **Measure a real headphone** (its response at 30 to 200 Hz) and set the crossfeed's cutoff and level from the difference between a headphone and a speaker, if the difference is real.
2. **Listen on a real bass** on headphones, with the crossfeed in form A and form B, and with and without the harmonic stage at k = 0.1 and 0.3.
3. **Build the switch** only after the user approves the option and the form.

## Decisions for the user

1. **Owner of the headphone setting:** an Output-column switch (recommended), a new pedal, or a Cab IR mic option?
2. **Crossfeed form:** normalised (B, recommended: keeps the bass level, costs top-end level on mono), or direct-unity (A: adds 3.5 dB to a mono bass's low end)?
3. **Felt-bass harmonic:** leave it out for v1 (recommended) or build it at a small level to test on a headphone?

## What was built

- **A PHONES switch in the Output column**, off by default: headphone crossfeed in form B (normalised), a second-order low-pass at 700 Hz (Q 0.5) feeding the other ear at −6 dB, with the whole output divided by 1 + g so a mono bass keeps its level (−0.14 dB at 100 Hz).
- **Zero latency**, and bit-exact when off.
- **Not built**, as recommended: the felt-bass harmonic stage, the room simulation, and a new pedal or a Cab IR mic option.
- The crossfeed's cutoff and level are design values. They still need a headphone measurement and a listening test.
- Tests in `src/output_tools.rs` cover the separation (over 25 dB at 3 kHz), the mono level, and zero latency. The prototype `src/headphone_research.rs` is deleted.
