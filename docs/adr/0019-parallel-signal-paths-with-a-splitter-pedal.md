---
status: accepted (built)
---

# Parallel signal paths, split by a pedal

Bass players often run two paths side by side: a clean low end on one, and drive, synth or effects on the other, mixed back together. A **Split** pedal sends what follows it down two paths, A and B, and a **Merge** pedal joins them again. Built on top of ADR 0018 (seventeen effects, seven slots), so it builds on PR 6.

## Decisions

- **Each effect appears once on the whole board, across both paths.** Parameters are per effect (ADR 0018) and hosts can't add parameters at run time, so a drive on each path would need a second parameter group for every effect. That's a lot of parameters for a rare case. Instead the rule that already holds (no effect twice, `choosing_an_effect_swaps_it_in_and_never_doubles_one`) now covers both paths. Players who want two drives will get a second instance when the plugin is next revised; that would be a new parameter set, not a change to these ids.
- **Split and Merge take slots.** They're two more effect kinds, `Split` (17) and `Merge` (18), added at the end of `Pedal` (the numbers are saved). A board has seven slots, so a split board has at most five effects.
- **Where the paths are.** The first Split starts the two paths. The first Merge after it ends them. Everything between is on path A or path B; everything before the Split and after the Merge is on the main path. A Merge with no Split before it does nothing. A second Split or Merge does nothing. With no Merge, the paths join at the end of the board.
- **Which path an effect is on** is one bit per slot, saved with the order. It's set from the editor: each effect between the Split and the Merge has an **A/B** button on its header.
- **Split modes.**
  - **Both:** each path gets the whole signal, at half level, so an unprocessed split and merge at 0 dB add back up to the input. Path A and path B can each carry their own effects.
  - **Crossover:** a fourth-order Linkwitz-Riley crossover at **120 Hz** by default, range 50 Hz to 400 Hz. Path A gets the lows below the crossover, path B the highs. The LP and HP bands add back up with a flat magnitude (an allpass, so the phase turns but the level doesn't), and there's no latency. This is the bass player's classic: clean lows, effects on the highs.
  - The crossover's lows go to path A and its highs to path B. Effects on path A only see the lows, so an octaver on A tracks the bass note cleanly.
- **Merge controls.** Level A and level B (-60 dB to +6 dB, 0 by default), pan A and pan B (balance, -1 to +1, unity at centre; a mono bass ignores pan), and a **B phase** switch that flips path B. The Merge's footswitch, like every pedal's, fades the controls in and out: off is a plain sum at 0 dB with centre pan and no flip.
- **Bypass and fades.** The Split's footswitch switches between the one-path board and the two-path board. Switching that, changing an effect's path, changing the order or changing the Split's mode fades through silence over 5 ms, like reordering (ADR 0013). With the Split off the board is one straight path, and with everything off the output is still the input bit for bit (ADR 0003).
- **Latency:** none. Both paths use IIR filters only, and every effect is already zero-latency.

## Saved format

The board is one atomic word (`ChainOrder`), so the order and the paths change together and the audio thread never sees half a change. Seven slots of six bits each: the effect's number (five bits), then its path (one bit).

The saved `order` persist key has two versions:

- **Version 1:** seven effect numbers, first to last (boards saved by PR 6 and earlier). They load as one straight path, with no Split. A board with no path bits set is still written in this form, so a session without parallel paths reads the same in older versions.
- **Version 2:** the number 2, then seven entries. Each entry is an effect number, with 32 added when the effect is on path B. Written only when some effect is on path B.

A list that's neither loads as the default board. A list with a repeated effect also loads as the default board, as before.

## Considered Options

- **Two sets of parameters, one per path:** lets each path have its own drive, but adds a parameter group per effect, and hosts can't add parameters later. Rejected for now.
- **Effects allowed on both paths, but each path with its own state:** the same objection, and the engine would run each effect twice.
- **Crossover frequency as a fixed number:** 120 Hz matches the phaser's crossover and the EQ's bands. Making it a control costs one parameter and lets the player choose where the highs start.
- **A blend knob on the Merge:** the two levels already do the same job, and a blend would need one path turned down by the other.
- **Full-height lanes stacked under the split:** the layout would need about 720 pixels at the default and minimum sizes. Instead the two paths sit side by side in the bottom row, under the Split (see the editor).

## Consequences

- The `order` key's saved form grows (version 2). It loads in the same way for every older board. Newer boards read by an older version come back as the default board, which is the same as any damaged session.
- `KINDS` goes from 17 to 19. The widths list (ADR 0014) takes any length up to that, so older sessions still load.
- A bass player who wants two drives will have to wait for a new revision.
