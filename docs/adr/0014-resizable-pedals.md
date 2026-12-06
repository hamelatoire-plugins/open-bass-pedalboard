---
status: accepted (built)
---

# Pedals can be made wider or narrower

Drag the border between two pedals in the same row to make one wider and the other narrower; double-click it to make them the same width. **Reset layout** in the header (shown when the order or the widths aren't the usual ones) puts back both the order and even widths.

## How

- **A width per pedal, not per slot:** each pedal has a relative width, 1 by default and kept between 0.3 and 3, saved with the session in a `#[persist = "widths"]` field as seven numbers indexed by `Pedal` (`src/layout.rs`). A widened EQ stays wide when it's moved to another slot (ADR 0013). Anything but seven numbers loads as even widths.
- **Rows share their room:** each row gives its pedals the room left after the gaps in proportion to their widths, but never less than 140 logical pixels, so four knobs still fit (`row_widths`, `no_pedal_goes_under_the_minimum`). Moving a border only trades width between the two pedals beside it (`resized`), so the rest of the row stays put.
- **The editor only:** widths change nothing in the sound, so the audio thread never reads them.

## Considered Options

- **Sizes per pedal (S/M/L), automatic widths by content, or collapsing pedals to a strip:** offered to the user; dragging the border was the choice, as the most direct.

## Consequences

Pedals have to stay readable at any width from 140 pixels up: narrow ones switch to short knob labels (ATK, REL, DIR, +1…), and the graphic EQ staggers its band names and shows values on hover.
