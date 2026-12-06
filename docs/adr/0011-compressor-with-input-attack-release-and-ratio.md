---
status: accepted (built)
---

# A compressor with Input, Attack, Release, Ratio and Output

The compressor works like a studio-style bass compressor pedal: a fixed threshold of −24 dBFS with a 6 dB soft knee, an **Input** gain that sets how far the bass goes over it (−12 to +24 dB), **Attack** (0.1 to 50 ms), **Release** (30 ms to 1.5 s), a stepped **Ratio** of 4:1, 8:1, 12:1 or 20:1, and an **Output** level (−12 to +24 dB). There is no automatic make-up gain: Output makes up what the compression takes off, as on the hardware. The defaults (Input +6 dB, Attack 5 ms, Release 200 ms, 4:1, Output +6 dB) are a moderate squeeze at about the level that went in.

It replaces v0.1.0's two-knob compressor (Sustain and Level, with a fixed 4:1, 8 ms attack, 150 ms release and automatic make-up). The detector still follows the louder channel. Gain reduction shows as a ladder of ten lights from 1 to 20 dB, green to amber to red, on the pedal's screen above the static curve for the Input and Ratio settings.

## Considered Options

- **Keep Sustain and Level:** easy to use, but a bass player can't set how fast it grabs the note or lets go, which matters more on bass than on most instruments.
- **A ratio knob with continuous values:** the four steps cover gentle to limiting and are easier to recall; the editor's footer switch steps through them.

## Consequences

- New parameter ids `comp_input`, `comp_attack`, `comp_release` and `comp_ratio` (variants `4`, `8`, `12`, `20`). `comp_level` keeps its id as Output.
- `comp_sustain` stays registered but hidden and unused, so v0.1.0 sessions load; their Sustain setting isn't converted.
- Tests: `soft_knee_curve_is_continuous_and_reaches_the_ratio`, `higher_ratio_and_more_input_squeeze_harder`, `slow_attack_lets_the_start_of_the_note_through`, `release_sets_how_fast_the_squeeze_lets_go`.
