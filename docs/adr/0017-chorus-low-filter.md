---
status: accepted (built)
---

# A chorus with a Low Filter

The chorus works like a bass chorus pedal: **E.Level** (the effect level, the old Mix), **Low Filter**, **Rate** and **Depth**. Low Filter sets how much low end goes into the chorus: a high-pass on the chorused copy from 500 Hz at CUT down to 20 Hz at FLAT, so you choose between a solid, dry low end and a chorus over the whole note. Its default, about 190 Hz, is v0.1.0's fixed 180 Hz, so old sessions sound the same.

## Consequences

New id `chorus_low_filter`. `chorus_mix` (shown as E.Level), `chorus_rate` and `chorus_depth` keep their ids. Tests: `chorus_low_filter_keeps_the_lows_out_or_lets_them_in`.
