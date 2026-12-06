---
status: accepted (built)
---

# An envelope filter with Dry, FX, Decay, Q and Sens

The envelope filter works like a bass envelope filter pedal: **Dry** and **FX** levels instead of one Mix, so the clean bass and the filtered sound can both be at full level; **Decay**, how long the filter takes to close after a note (20 ms to 1 s, 120 ms by default); **Q**, the resonance; and **Sens**, how much playing strength opens it. The sweep runs from 90 Hz to a fixed 1.4 kHz. The UP/DOWN switch stays in the footer.

It replaces v0.1.0's Sens, Range, Res and Mix. The defaults (Dry 20 %, FX 80 %) sound the same as v0.1.0's Mix of 80 %.

## Consequences

- New ids `filter_dry`, `filter_fx`, `filter_decay`. `filter_sens`, `filter_res` (shown as Q) and `filter_down` keep their ids.
- `filter_range` and `filter_mix` stay registered but hidden and unused, so v0.1.0 sessions load; their settings aren't converted.
- Tests: `filter_dry_and_fx_levels_and_decay`.
