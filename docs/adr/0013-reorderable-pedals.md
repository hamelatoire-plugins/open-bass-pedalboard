---
status: accepted (built)
---

# Pedals can be put in any order

The pedals can be put in any order, like moving stompboxes around a real board: drag a pedal by its name strip and drop it on another slot. It goes into that slot and the pedals in between move over by one. The slots stay where they are (four along the top, three along the bottom, wired by the cable from input to output), and each pedal's badge shows its place in the chain. **Reset order** in the header, shown only when the order isn't the usual one, puts them back. The usual order, compressor, octaver, overdrive, envelope filter, chorus, delay, EQ, is still the default (ADR 0003).

## How

- **Saved, not a parameter:** the order is a `#[persist = "order"]` field, saved with the session as the list of pedal indices from first to last (`Pedal` in `src/chain.rs`: 0 compressor to 6 EQ, never renumbered). Hosts can't show or automate an order, and seven position parameters could hold the same pedal twice. A saved list that isn't each pedal once loads as the default order. Sessions from v0.1.0, which have no order, load in the default order.
- **One atomic word:** the whole order is packed into a single `AtomicU32` (seven 3-bit slots), so the editor writes it and the audio thread reads it in one go, without a lock and without ever seeing half a change.
- **No click:** when the order changes with any pedal on, the output fades out over 5 ms, the order swaps, and it fades back in (`changing_the_order_fades_instead_of_clicking`). With every pedal off the order makes no difference, so it swaps at once and the bypass stays bit-exact (`with_every_pedal_off_the_order_swaps_at_once_and_stays_bit_exact`). Each pedal keeps its own state through a move, so a delay's echoes carry on.

## Considered Options

- **A fixed order** (ADR 0003): simpler, but bass players do move pedals around: an EQ before the drive, the octaver first so it tracks a clean note, the compressor last.
- **Swap on drop** instead of insert: swapping two pedals moves a third one you didn't touch only if you drag again; inserting is what moving a pedal along a real board does.
- **Arrows on each pedal:** fewer clicks for a one-slot move, but more clutter on already busy pedals. Drag and drop and Reset cover it.

## Consequences

- Some hosts only mark a session as changed when a parameter moves, so after reordering and nothing else, save the session before closing it.
- Parameter groups in the host stay by pedal, not by position.
