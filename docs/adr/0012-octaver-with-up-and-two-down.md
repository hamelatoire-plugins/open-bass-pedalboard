---
status: accepted (built)
---

# An octaver with one octave up and one and two down

The octaver has four levels: **Direct** (the original note), **+1 Oct**, **−1 Oct** and **−2 Oct**, so it can go from a subtle sub to a synth-like stack. v0.1.0 had only Direct and −1 Oct; their ids (`oct_dry`, `oct_sub`) are kept.

- **−1 Oct:** a square wave flipped on every other upward zero crossing of the note, low-passed at 260 Hz, scaled by the note's level and smoothed (unchanged from ADR 0004).
- **−2 Oct:** a second square flipped on every other flip of the first, so at half its frequency, scaled and smoothed the same way with a lower cut-off.
- **+1 Oct:** the note, low-passed at 1.5 kHz and full-wave rectified, which doubles its frequency, with a high-pass to remove the DC rectifying leaves.

All three are analogue-style and track one note at a time; chords make them glitch (`octaver_makes_one_and_two_octaves_down_and_one_up`).

## Considered Options

- **Polyphonic octaves** (pitch shifting that follows chords): it needs a frequency-domain shifter with latency, against ADR 0003's no-latency chain. The family's Open Pitch Shifter covers it.
- **A Range control for the lowest note tracked:** left out for now; the fixed 260 Hz low-pass already keeps the tracking on the lowest note.

## Consequences

New parameter ids `oct_up` and `oct_sub2`, both 0 by default, so v0.1.0 sessions sound the same.
