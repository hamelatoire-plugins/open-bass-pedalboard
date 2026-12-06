---
status: proposed
---

# Parallel signal paths, split by a pedal

Bass players often run two paths side by side: a clean low end on one, and drive, synth or effects on the other, mixed back together. This records how the board could do that, so the work done before it (slots, the saved board, the engine) doesn't get in its way. Nothing here is built.

## Proposal

- **A Split pedal** goes in a slot like any effect. Everything after it, up to a **Merge** pedal or the end of the board, runs twice: once on path A and once on path B. The pedals in each path are laid out as two rows of slots under the split, joined by a second cable.
- **What the Split decides:** how the signal is divided. Either both paths get the whole signal (with a level for each), or it's a crossover: lows to A, highs to B, at a frequency with a Linkwitz-Riley slope so they add back up flat. The crossover is the bass player's classic: clean lows on A, effects on the highs on B.
- **What the Merge decides:** each path's level and pan, a phase flip for B, and a blend. Without a Merge, the paths are merged at the end of the board.
- **Latency:** no effect adds latency (ADR 0003), so the two paths stay in line. An effect that ever adds latency must be delayed on the other path to match.

## What it changes

- **The saved board** becomes a small tree instead of a list: the main path, and for the Split a list per branch. The format needs a version number, so a board saved before loads as a single path (ADR 0013's list of indices is the version-1 form).
- **Effects used twice:** with two paths, a player will want, say, a drive on each. Parameters are per effect today (ADR 0018); this needs per-slot parameters, or a second instance of each effect's group (`drive_b_…`), decided when this is built.
- **The engine** runs one path's pedals on a copy of the frame, then the other's, then merges; still one frame at a time and allocation free. Pedals with state (delays, reverb) need one instance per path.
- **The editor** needs room for two rows under the split, and probably a zoomed or scrolling board.

## Consequences

Until this is built, the board stays a single path of seven slots. Changes to the saved board, the engine or the editor should keep a branch in mind: no assumption that slots are always one straight line.
