---
status: accepted (built)
---

# A seven-band graphic EQ for bass

The EQ pedal is a graphic EQ with seven bands at 50, 120, 400, 500, 800 Hz, 4.5 and 10 kHz, each ±15 dB, and a ±15 dB level, drawn as vertical sliders. It replaces the three-band EQ of v0.1.0 (a 100 Hz low shelf, a 500 Hz peak and a 3 kHz high shelf, ±12 dB).

The bands are the ones bass players reach for: 50 Hz for weight, 120 Hz for punch, 400 and 500 Hz for the boxy and growly mids (close together on purpose, so the mids can be carved finely), 800 Hz for definition, 4.5 kHz for finger and pick attack, and 10 kHz for string noise and air. Every band is a peaking filter with the same Q of 1.4, so neighbouring bands overlap and a row of sliders draws a smooth curve, as on a hardware graphic EQ (`each_eq_band_moves_its_own_frequency`). The editor draws the combined response behind the sliders, bent so the curve passes over each slider at its band's frequency.

## Considered Options

- **Keep the three-band EQ:** simpler, but too coarse in the mids, which is where a bass tone is made.
- **A parametric EQ:** more precise, but sliders are faster to read and set on a pedalboard, and the family has Open Parametric EQ for that job.

## Consequences

- New parameter ids `eq_b50`, `eq_b120`, `eq_b400`, `eq_b500`, `eq_b800`, `eq_b4k5`, `eq_b10k` and `eq_level`.
- `eq_low`, `eq_mid` and `eq_high` stay registered so sessions saved with v0.1.0 still load, but they are hidden from hosts and do nothing (`the_v0_1_0_ids_that_were_replaced_still_load_but_are_hidden`). A v0.1.0 session opens with the graphic EQ flat; its three-band settings aren't converted, since the bands don't line up.
