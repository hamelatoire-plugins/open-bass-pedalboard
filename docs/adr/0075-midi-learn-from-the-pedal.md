---
status: proposed
---
# MIDI Learn from the pedal

ADR 0059 puts MIDI Learn in a window opened from the header's MIDI button. On `next-0.7` the window lists a footswitch target for every effect the board can hold, 23 of them, then the expression pedal, whatever is on the board. The list was taller than the window at the default size, so the expression pedal's section (ADR 0060) was off the bottom and could not be reached; the review branch makes the list scroll, which fixes that, but the window is still a long list where the pedals on the board are mixed with the sixteen that aren't.

## Problems

- **Hard to find.** Nothing on a pedal says it can be learned or that it already is. A player who wants "this footswitch on my controller" has to know to open MIDI, find the pedal's name in a list of 24 and press Learn.
- **The list doesn't follow the board.** Mappings are by effect, not by slot (ADR 0059), which is right: a learned CC follows the effect when it moves. But the pedals on the board are the ones a player is setting up.
- **No sign of a mapping on the board.** A pedal turned on by a CC looks the same as one clicked.

## Options

1. **Keep the window, list the board first.** Sort the targets as the board's seven slots first, in signal order, then a "Not on the board" group. A small change in `midi_window`.
2. **Learn from the pedal.** Right-click (or Ctrl-click) a footswitch for a small menu: "Learn MIDI CC", "Clear CC 64" when learned. The pedal shows the learned CC as a small tag beside its number badge (for example `CC64`). The window stays for the expression pedal and for reviewing every mapping.
3. **A learn mode.** A MIDI button that, when on, outlines every footswitch; clicking one arms it and the next CC is learned. Familiar from DAWs, but a mode is easy to leave on by mistake.

## Recommendation

**2 with 1.** Learning from the pedal is where the player is looking, and the tag makes a mapping visible without a window. Sorting the window's list by the board costs little and helps whoever opens it.

## Consequences

- No saved identity changes: the CC table and its JSON (ADR 0059) are as they are. The tag reads the same table the window does.
- egui shows a context menu on a response with `context_menu`; the footswitch's response already exists in `pedal()`, so the menu is a few lines there. The keyboard path (ADR 0068) needs a key for it too, such as the menu key or Shift+F10 on a focused footswitch.
- The header's MIDI button can move into a settings menu (ADR 0074) once learning no longer depends on it.
