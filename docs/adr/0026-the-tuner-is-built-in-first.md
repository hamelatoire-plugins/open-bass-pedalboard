---
status: accepted (built)
---

# The tuner is built in, first in the chain

The tuner is always the first thing the bass reaches, as on a real pedalboard: it's built into the Input column instead of being an effect in a slot. It hears the bass after the Input level and before any pedal, so a drive, an octaver or a synth never confuses it, and it never takes one of the seven slots.

- **In the Input column:** the note and octave, a needle from -50 to +50 cents (green in tune, amber within 15 cents, red past that), a **TUNE** footswitch and **MUTE/THRU**. MUTE silences everything after it while you tune, so delay and reverb tails still ring out; THRU lets the bass through.
- **Same parameters:** it uses the Tuner pedal's `tuner_on` and `tuner_mute`, so a session that had the tuner on or set to THRU keeps that. The pitch detection is unchanged (ADR 0018).
- **No longer a slot effect:** the effect list doesn't offer the Tuner. A board saved with the Tuner pedal in a slot loads with that slot as an **empty slot**: it passes the bass through untouched, shows "Click the name to choose an effect", and its name opens the effect list like any pedal's (`a_board_saved_with_the_tuner_in_a_slot_leaves_that_slot_empty`). Nothing else on that board changes.
- **Off, nothing changes:** with TUNE off the board is still bit-exact; with it on and THRU, the bass passes untouched (`the_tuner_is_built_in_and_needs_no_slot`). Auto gain (ADR 0022) listens before the tuner, so a mute holds its gain instead of boosting.

## Considered Options

- **Slot 1 locked to the tuner:** keeps the tuner a pedal, but costs a slot on every board and needs special cases in reordering, the effect list and the pages.
- **New boards start with the tuner:** the least change, but it can still be moved or dropped, which isn't "always first".

## Consequences

- `Pedal::Tuner` (7) stays in the list of kinds, so its number stays taken and old boards load; in a slot it's an empty slot. The board's effects for slots are eighteen, plus Split and Merge; the tuner is the nineteenth effect.
- The header's lights and its count of pedals on leave an empty slot out.
