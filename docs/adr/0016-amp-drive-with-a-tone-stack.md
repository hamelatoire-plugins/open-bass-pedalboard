---
status: accepted (built)
---

# The overdrive becomes an amp drive with a tone stack

The overdrive works like a bass preamp and DI pedal: **Level**, **Blend**, **Presence** and **Drive** along the top, and a tone stack of **Bass**, **Mid** and **Treble** (each ±12 dB), with switches that move Bass between 80 and 40 Hz and Mid between 500 Hz and 1 kHz. It's called Amp Drive.

The signal goes into the same biased `tanh` clipper as before, then through a fixed 6 kHz low-pass that stands in for a speaker cabinet, then the bass shelf, mid peak, treble shelf (2.5 kHz) and presence peak (5 kHz). Blend mixes clean bass beside it. The tone stack is in `drive_tone_stack`, which the engine and the editor's curve both use (`amp_drive_tone_stack_moves_its_bands`).

The pedal has no screen of its own: the tone knobs and switches sit where the screen was, over a faint drawing of the curve they make.

## Consequences

- New ids `drive_bass`, `drive_mid`, `drive_treble`, `drive_presence`, `drive_mid_high`, `drive_bass_low`. `drive_drive`, `drive_blend` and `drive_level` keep their ids.
- `drive_tone` stays registered but hidden and unused, so v0.1.0 sessions load. The fixed 6 kHz low-pass replaces it, so a v0.1.0 session's drive will sound brighter or darker than before, depending on where its Tone was.
