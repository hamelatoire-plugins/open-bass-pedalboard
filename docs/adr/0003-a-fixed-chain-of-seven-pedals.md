---
status: accepted (built); the order is no longer fixed, see ADR 0013; the NAM pedal may add latency, see ADR 0021
---

# A fixed chain of seven pedals

The plugin is one board: compressor, octaver, overdrive, envelope filter, chorus, delay and EQ, always in that order, each with its own footswitch and knobs. Every pedal starts off, so a new instance passes the bass through untouched.

The order is the usual one for bass: dynamics first so the later pedals see an even signal, the octaver early because it tracks one clean note, drive and filter before the modulation and time effects, and the EQ last to shape the result. A footswitch fades the pedal in or out over 10 ms (`switching_a_pedal_never_jumps`), and a pedal that is fully off costs nothing. With every pedal off the output is the input, bit for bit (`every_pedal_off_is_a_bit_exact_bypass`). No pedal adds latency, so the plugin reports none.

## Considered Options

- **Reorderable pedals:** more flexible, but it needs a drag-and-drop editor and host-visible ordering parameters. A fixed order covers the common bass board; reordering can come later without renaming any parameter.
- **Seven separate plugins:** the family already has a compressor, chorus and delay. This plugin is for people who want one instance with the whole board, tuned for bass, and its pedals are simpler than the standalone plugins.

## Consequences

- Parameter ids are prefixed by pedal (`comp_sustain`, `drive_drive`, `filter_down`). They are saved in sessions and never change.
- The chain is mono per channel (up to two channels): the pedals are applied to each channel on its own, and the compressor and envelope filter follow the louder channel so a stereo signal keeps its image.
