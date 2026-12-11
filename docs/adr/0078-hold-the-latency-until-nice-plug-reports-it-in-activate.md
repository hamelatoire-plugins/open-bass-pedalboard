---
status: accepted
---

# Hold the latency still until nice-plug reports a change only from `activate`

## Context

Two things in 0.7 made the board's latency follow a footswitch:

- The pitch shifter delays the bass by two periods of the lowest note, about 40 ms at 25 Hz, while it's on (ADR 0057).
- The amp drive's and fuzz's 2x oversampling delays their wet path by 3 samples, about 0.06 ms at 48 kHz, while each is on (ADR 0053).

So a parameter could change the latency the plugin reports. CLAP 1.2 allows `clap_host_latency::changed()` only inside `clap_plugin::activate()`. Our framework, nice-plug at upstream `93940e8`, calls it straight away when the plugin is deactivated. clap-validator fails `param-set-events`, `param-set-no-cookies` and `param-fuzz-sample-accurate` for that, with *Must only be called within 'clap_plugin::activate'*.

Upstream nice-plug has no fix, and we have no Codeberg account to send one. We tried a fork with a small patch (hamelatoire-plugins/nice-plug, PR 114), and chose not to carry it.

## Decision

Keep the latency still under any footswitch, with upstream nice-plug unchanged.

- **The pitch shifter's latency counts whenever it's on the board, on or off.** Off, it keeps filling its input ring and passes the bass through one latency late, bit for bit (`PitchShifter::process`). When it comes back on, its pitch marks and grains start from the input it kept, and its memory isn't cleared on re-engage (`Board::reset_pedal`). The latency now changes only when the board itself changes, when the pitch shifter is added, removed or moved to another path. That happens from the editor while the plugin is active, where nice-plug requests a restart as CLAP asks.
- **The drive's and fuzz's oversampling latency isn't reported.** Each pedal already lines its dry path up with its wet one. The 3 samples between the pedal and the rest of the board are far below anything audible, and the phase they add at the split's crossover is about 3 degrees at 120 Hz.

clap-validator passes all its tests with this, on upstream nice-plug.

## Consequences

- A board with the pitch shifter on it is about 40 ms late even with the shifter off. Take it off the board to get that back. The rule "everything off is a bit-exact bypass" still holds, delayed by the board's reported latency.
- The amp drive and fuzz are 3 samples late against the host's timeline while on, and unreported.
- `the_pitch_shifter_s_latency_holds_through_its_footswitch`, `the_oversampled_clippers_never_change_the_latency` and `off_is_a_bit_exact_bypass_one_latency_late` hold this in place.

## Revisit when

nice-plug reports a latency change only from `activate`, upstream or in a version we move to. The weekly Update nice-plug job opens the pull request when upstream moves, and the upstream file to check is `crates/nice-plug/src/wrapper/clap/wrapper.rs`, `Task::LatencyChanged`. Then:

1. Let the pitch shifter report its latency only while it's on. Put back its early return when off, and its reset on re-engage.
2. Report the drive's and fuzz's `OVERSAMPLE_LATENCY` while each is on (ADR 0053).
3. Run clap-validator, and update the three tests above and this ADR's status.
