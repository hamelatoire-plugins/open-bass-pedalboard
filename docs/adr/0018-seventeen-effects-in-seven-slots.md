---
status: accepted (built)
---

# Seventeen effects, seven slots, a dropdown to pick

The board has seven slots, and each can hold any of seventeen effects: the first seven (compressor, octaver, amp drive, envelope filter, chorus, delay, graphic EQ) and ten more: **tuner, synth, fuzz, noise gate, phaser, flanger, tremolo, reverb, wah and freeze**. Click a pedal's name to open the list and pick an effect for that slot. An effect already on the board trades places with the one in the slot, so the board never holds an effect twice (`with`, `choosing_an_effect_swaps_it_in_and_never_doubles_one`). A new instance has the first seven, as before.

## Bass first

Every effect is voiced for bass guitar:

- **Tuner:** the McLeod pitch detector and tracker from Open Guitar Tuner (`src/pitch.rs`, `src/analyzer.rs`, copied unchanged), down to 25 Hz, below a five-string's low B. It mutes the bass while on (MUTE), or lets it through (THRU).
- **Synth:** follows the note's pitch from its zero crossings (25 to 500 Hz) and plays one of eleven voices (Saw, Square, Sub pulse, Twin saw, Octave stack, Squelch, Wobble, Chip, Sweep down, Glide, Ghost) through a filter that opens with the playing strength. Dry, Synth, Sens and Ctrl, after the controls of bass synth pedals; the voices and their names are our own.
- **Fuzz:** a transistor-style asymmetric clipper with a **Lows** control that brings in clean bass below 250 Hz under the fuzz, so the fundamental stays solid.
- **Noise gate:** threshold and release, with 6 dB of hysteresis so it doesn't chatter on a decaying note.
- **Phaser:** four allpass stages, over everything above a 120 Hz Linkwitz-Riley crossover; the lows pass under it untouched (`phaser_leaves_the_low_end_alone`).
- **Flanger:** a 0.5 to 7.5 ms sweep with regeneration; the flanged copy is high-passed at 150 Hz.
- **Tremolo:** sine or square.
- **Reverb:** a compact Schroeder-Moorer network (four combs, two allpasses per side) with a **Low cut** on its input, by default about 190 Hz, so it never muddies the low end.
- **Wah:** a band-pass from 180 Hz to 1.6 kHz, lower than a guitar wah, with some dry bass under it. Its Position can be automated from the host, or dragged across the pedal's screen.
- **Freeze:** holds the last quarter-second when switched on and loops it under two crossfading windows, swelling in over Swell.

## How

- `chain::Pedal` now has seventeen kinds (0 to 16, saved in sessions, never renumbered); the board is still packed into one atomic word, now an `AtomicU64` (seven 5-bit slots). Sessions from before load as they were.
- Each effect has its own parameter group, so a host shows all seventeen; an effect that isn't on the board does nothing and costs nothing, whatever its footswitch says.
- Each effect's width (ADR 0014) is kept by kind, so a widened reverb stays wide if it's taken off the board and put back. Widths saved with seven numbers load with the rest even.
- Changing a slot's effect fades through silence like reordering (ADR 0013).

## Considered Options

- **Any number of slots, or the same effect twice:** both need parameters per slot instead of per effect, which hosts can't add at run time. Seven slots of distinct effects keep one fixed set of parameters. ADR 0019 looks at parallel paths, which change this.
- **Keeping the extra effects as separate plugins:** the family has many of them, but a bassist wants them on one board, voiced for bass.

## Consequences

- New parameter groups and ids under `tuner_`, `synth_`, `fuzz_`, `gate_`, `phaser_`, `flanger_`, `trem_`, `reverb_`, `wah_` and `freeze_`, and the synth's Type variants. All are saved in sessions.
- `src/pitch.rs` and `src/analyzer.rs` are copies; a fix to them goes to Open Guitar Tuner too.
- The effects add `realfft` (MIT or Apache-2.0) as a dependency, for the tuner.
