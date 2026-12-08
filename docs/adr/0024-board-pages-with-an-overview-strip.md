---
status: accepted (built)
---

# Board pages with an overview strip

With a Split (ADR 0019) the board is no longer one row of pedals: the two paths run side by side under the top row, so each lane gets half the width and the pedals on it are cramped. At 900 x 600 a split board's knob labels run into each other and the graphic EQ is unreadable. The fix has to keep every pedal reachable at the minimum size, keep drag-to-reorder, resize, the effect dropdown and the A/B switch working, and leave room for more slots later (ADR 0019 mentions more).

## What the comparison measured

The options were judged on the same criteria at the default size (1120 x 700) and the minimum (900 x 600), with and without a Split:

- following the signal at a glance,
- reaching any knob in one or two clicks,
- how the existing interactions still work,
- how the board grows to more slots.

The rows are the height of a pedal's row at the minimum size. A pedal needs about 245 pixels to show its knobs and display (the screen starts 120 pixels down and the footswitch takes the bottom 60).

| Option | Split at 900 x 600 | No split | Reach a knob | Existing interactions | More slots |
| --- | --- | --- | --- | --- | --- |
| **A. Overview strip over a scrolling row of full-size pedals** | Pedals hidden off the edge; a lane still has to sit beside the other one | Same as today, 70 pixels lower | Scroll, then click (two or more steps) | Resize borders and drag-to-reorder need the pedals on screen, so they break at scroll edges | Good: one more tile, one more scroll stop |
| **B. Pages (main, path A, path B) with an overview strip** | Each page gets the full width; rows of at most four pedals, about 220 pixels high | Unchanged (no strip, no pages) | One click on a tile or a tab, then the knob | All keep working inside a page; the chain is global, so a drag still reorders the whole board | Good: a new path or a bigger slot count needs no new layout |
| **C. Zoomable board: unfocused pedals shrink to tiles** | Tiles hide the knobs; each pedal needs an expand click | Shrunk tiles stop resize from meaning anything | Two clicks (expand, then knob) | Resize only means something on expanded pedals; drag onto tiles is new code | Hard: each new state multiplies the layout rules |

The current board (no Split) is the reference: at 900 x 600 every pedal is on screen and readable, so it stays as it is. The overview costs about 70 pixels of pedal height, which a board that already shows every pedal doesn't need.

## Decision

**Option B.** A board with no Split is one page, exactly as before. With a Split, the board has three pages and an overview strip above them:

- **The overview strip** shows the seven slots in signal order, each with its number, its name, the page it's on (MAIN, PATH A or PATH B) and its light. Click a tile to show the page it's on. Click its light to turn the effect on or off.
- **The page tabs** under the strip are MAIN, PATH A and PATH B, each with its pedal count. The tab for the page on show is highlighted.
- **MAIN** holds the pedals before the Split, the Split and the Merge, and the pedals after the Merge, in the usual two rows (four, then the rest). The Split-to-Merge cable runs below the row under a "PATH A + B" label, since the signal goes round the paths on the other pages.
- **PATH A** and **PATH B** each hold the effects between the Split and the Merge on that path, in rows of up to four. An empty path says so, and how to fill it.

The page is a new persisted field, `board-page` (`main`, `a` or `b`), saved with the session (ADR 0013, ADR 0014). It doesn't change the sound and doesn't change the order: the order is still one atomic word (ADR 0013), and a board with no Split never reads the page.

Everything else keeps working on a page: the footswitch and knobs, the effect dropdown (the name strip), drag-to-reorder (a drop goes to any slot on the page, and the chain is global, so the pedals between shift as before), the resize borders (they only trade width between neighbours on the same row), and the A/B switch (on the effects between the Split and the Merge). The Reset in the header, the preset menu and the file pickers are unchanged.

## Considered Options

- **A (overview strip over a scrolling row):** rejected. Pedals off the edge can't be seen, and the resize borders and drag-to-reorder both assume the pedals are visible.
- **C (zoomable board):** rejected. It hides knobs behind an extra click, and makes resize and reorder mean different things on shrunk and expanded pedals.
- **Pages for every board, including one without a Split:** rejected. The default board fits at 900 x 600 already, and pages would hide pedals that are useful to see at once.
- **Egui prototypes of A and C:** not built. A and C were judged on the layout geometry above and on what each does to the existing interactions. Building them would take longer than the decision was worth, and the decision would still rest on the same geometry.

## Consequences

- A split board at 900 x 600 gives each pedal about 220 pixels of height, against 245 for a board with no Split. That isn't enough for the compressor's reduction readout, whose label and level dots crowd each other at that height. Pedal displays that scale with their height would fix it; that's a follow-up, not part of this change.
- Four pedals to a row is a limit set by the 140-pixel minimum width of a pedal (ADR 0014). A page with more than four pedals takes a second row. Seven slots never need more than two rows.
- The page is persisted as the words `main`, `a` and `b`. Changing those words breaks saved sessions, so they're kept as they are.
- The rows of a page are worked out from its pedals in `src/pages.rs`, which the tests there pin (four to a row). A bigger slot count would need a third row, which the editor doesn't draw yet.
