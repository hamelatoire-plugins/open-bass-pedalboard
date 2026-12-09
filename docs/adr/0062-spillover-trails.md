---
status: accepted
---

# Spillover: let delay and reverb tails ring out when a pedal goes off

When a pedal's footswitch goes off, the board stops running it and crossfades to dry over 10 ms, so a delay's repeats or a reverb's tail stop almost at once. The same happens when a pedal leaves the chain. This research measures that, compares three ways to let a tail ring out, and checks how a trail sits with the everything-off bit-exact bypass (ADR 0003) and the no-click order-change fade. Its recommendation: a per-pedal TRAILS switch, implemented as an input fade with the pedal kept running until its tail parks, on for Delay and Reverb only. Built: the delay and the reverb trail (see What was built). The prototype's measurements are now tests in the plugin.

## Method

- **Setup.** 48 kHz. The input plays a 110 Hz tone at 0.4 for 0.5 s, then silence. The switch happens the moment the input stops, so the tail is at its loudest. Each pedal runs alone in slot 0, the other six slots empty (the Tuner, ADR 0026), so no other effect colours the tail.
- **Reference.** The same board with the pedal kept on. "Retained" is the switched board's RMS over the reference's RMS in the same window, in dB.
- **Windows.** 0 to 10 ms, 10 to 100 ms, 100 ms to 500 ms, 500 ms to 2 s after the switch.
- **Settings.** Delay: 300 ms, feedback 0.6, mix 0.5. Reverb: mix 0.5, decay 0.8. Chorus: defaults. Freeze: level 1, dry 0.
- **Run.** `cargo test --lib spillover_research -- --nocapture` in a debug build; the numbers are relative, so the build profile doesn't change them.

## Results

**Switch off, tail cut (retained level, dB; reference RMS in brackets)**

| pedal | 0–10 ms | 10–100 ms | 100–500 ms | 500 ms–2 s |
|---|---|---|---|---|
| Delay (ref 0.135, 0.142, 0.168, 0.042) | −5.2 | −180 (silence) | −180 | −180 |
| Reverb (ref 0.042, 0.044, 0.028, 0.009) | −5.6 | −180 (silence) | −180 | −180 |
| Chorus (ref 0.012, 0.005, ~0, ~0) | −4.5 | −180 | −180 | −180 |
| Freeze | not measured | | | |

- The output is exactly zero from 10 ms on, for every pedal that has a tail. The 10 ms fade is the whole of today's spillover: the first 10 ms are the tail fading, then it stops.
- The chorus has almost no tail of its own; it only repeats the input for a few tens of milliseconds.
- Freeze isn't measured. Its loop is captured when it switches on, so with the input silent there's nothing to cut. Its switch-off case needs a setup that captures while playing; that isn't built here.

**Coming back on (the frozen buffer replays).** The pedal is switched off at the end of the burst and back on two seconds later, with the input silent. RMS over the first 500 ms after switching on:

| pedal | switched off and back on | kept on | ratio |
|---|---|---|---|
| Delay | 0.161 | 0.00475 | about +31 dB |
| Reverb | 0.0312 | 0.00141 | about +27 dB |

This is a real effect of today's code, not a tail: while a pedal is off its `process` returns early, so its delay line and reverb network stop being written. When it comes back on, the old buffer is read out again, so the old sound comes back about 30 dB louder than the tail it should be. The chorus has no buffer, so it doesn't do this.

**Order change (delay moved to slot 0 while it rings).** RMS over the first 100 ms after the change: 0.136 with the change, 0.141 without (−0.3 dB). Only 2 samples out of 4 800 fall below 1e-6. The 5 ms output fade (`SWAP_FADE_MS`) costs about 0.3 dB and doesn't cut the tail, because the pedal keeps its state across the move.

**Consequence for the order change.** A pedal moved out of the chain (into an empty slot, or onto a board that's otherwise bypassed) stops running, like a switched-off pedal, so it gets the same cut and the same frozen buffer on return. A move within the chain doesn't.

## Options

- **A. Status quo.** Keep the 10 ms output crossfade and freeze the pedal when it's off. Tails stop at once; a pedal that comes back on replays a stale buffer, about 30 dB too loud.
- **B. Input fade, keep the pedal running, park later.** When the footswitch goes off, the input to the pedal fades to zero over 10 ms, while the pedal keeps processing and its wet output keeps flowing. The tail rings out naturally, with its own decay. The pedal is parked (stops running, and the board can return to bypass) once its output has been below about −80 dB for 100 ms, or after a cap (a few seconds). Coming back on continues from live state, not a frozen one, so the ghost goes away.
- **C. Keep the pedal running with an output fade.** Same as B, but the fade is on the output, so the wet keeps ringing under a 10 ms fade-out of the whole pedal. It's simpler, but the echo of a delay is cut when the output fades, unlike a natural decay.
- **D. A TRAILS choice that's always on.** Every pedal trails. Costs the most CPU and makes a switched-off pedal sound on for seconds, so most pedals (drive, filter, octaver) would sound wrong. Rejected.

## Trade-offs

- **Bit-exact bypass (ADR 0003).** `every_pedal_off_is_a_bit_exact_bypass` holds, because nothing is ringing at the start. But the board's `all_off` currently checks only the pedals' fades. With B, a pedal that is off but still trailing would stop the board from bypassing, so `all_off` must also check that every trail has parked. The board is bit-exact again only after the last tail parks, which is the expected meaning of "bypass" for a delay that is still ringing. The park threshold has to be strict enough that the audible tail is gone (about −80 dB) and the test `every_pedal_off_is_a_bit_exact_bypass` still passes after the trail parks.
- **No-click order change.** A trail that keeps its state carries through a move, and the 5 ms output fade stays the only dip. If a move takes a pedal out of the chain, it becomes a switch-off, so it trails too. That's the behaviour a user wants for "move the delay off the board", but it has to be tested: moving a trailing pedal must not click (`changing_the_order_fades_instead_of_clicking` stays passing).
- **Presets and scenes.** A preset change that turns a pedal off should trail it out in the same way. A preset that changes a delay's time or feedback is a setting change, not a switch-off, and shouldn't trail: the delay keeps its state and the new settings apply at the next block, as now.
- **CPU.** A trail costs the pedal's full processing while it rings. For a delay with feedback 0.6 that's a few seconds; a reverb's decay sets it. Parking caps it.
- **Chorus and freeze.** The chorus has no tail to keep (its output is zero within about 100 ms of its input stopping), so trails add nothing. Freeze's loop is the sound the user asked to hold; when it goes off it should fade the loop out over its swell, not ring on, so freeze stays out of TRAILS.
- **Tail length.** A delay's repeats multiply by the feedback each time, so the time to fall 60 dB is about 3 / −log10(feedback) repeats times the delay time: 300 ms at feedback 0.6 is about 13.5 repeats, roughly 4 s, and it grows steeply as feedback nears 0.95. A reverb's tail is set by its decay. The park rule is a measured level, not a formula, so one rule covers both.

## Recommendation

Option B, for Delay and Reverb only, behind a per-pedal **TRAILS** switch that is on by default for those two and absent (or off) for the rest:

1. On footswitch off, fade the pedal's input to zero over 10 ms; keep the pedal running; keep its wet output at its level. The output stays dry-plus-wet without a crossfade to dry.
2. Park the pedal once its output has been below −80 dB for 100 ms, or after 6 s, whichever comes first. A parked pedal stops running and no longer keeps the board out of bypass.
3. Fix the ghost regardless of TRAILS: when a pedal is switched on after being parked or off, its delay line and reverb state are cleared, so it starts from silence and not a stale buffer. This is a behaviour change to make in a separate PR.
4. A pedal moved out of the chain follows the same off path (trails out). Moves within the chain keep the state as they do now.

This needs a prototype before the plugin changes: the trail is a few lines in `Delay::process` and `Reverb::process` plus the park check in `Board::all_off`, but the park threshold and the 6 s cap should be heard on a real bass, because the tests check levels, not how a ring-out sounds.

## Consequences

- Two parameters were added, `delay_trails` and `reverb_trails`, new ids beside the old ones (ADR 0013, ADR 0014), both on by default. No existing id changed.
- The ghost is a bug in today's code, independent of TRAILS. Fixing it changes sound on re-enable and should be its own ADR-backed PR.
- The measurements are now tests: `cargo test --lib pedals::tests`. The prototype is gone.

## What was built

- **Trail state.** `Trail` in `src/dsp.rs`: a pedal's tail is on while it rings, and parks once its output has been below −80 dB (`TRAIL_PARK_LEVEL`) for 100 ms, or after 6 s (`TRAIL_CAP_S`), whichever comes first.
- **Delay and Reverb.** A switch-off with TRAILS on starts a tail. The footswitch's 10 ms fade now feeds the input, so the new sound stops at once, and the wet level stays at full while the tail rings. A parked pedal is bypassed as before. `Delay::process` (`src/pedals.rs`) and `Reverb::process` (`src/effects.rs`) do this.
- **Switches.** `delay_trails` and `reverb_trails` are host parameters, on by default. The delay's TRAILS switch is on its second page (click the echoes, beside SYNC and REL). Reverb has no switch on its screen yet; it's a host parameter only.
- **Board.** `all_off` counts a ringing tail as sound, so the board is a bit-exact bypass only once the last tail has parked. A pedal moved off the chain is switched off: its tail rings out after the chain, and a pedal that joins the chain again starts from silence (`make_change`, `reset_pedal`). Moves within the chain keep the state.
- **Ghost fix.** `Board::reset_pedal` (clears a pedal's memory when it comes back on) was already on this branch, so it was used as-is.
- **Tests.** The prototype's measurements are now tests in `src/pedals.rs`: `a_delay_and_a_reverb_ring_out_then_park_into_a_bit_exact_bypass`, `a_tail_rings_out_after_its_pedal_is_moved_off_the_chain` and `a_tail_that_comes_back_to_the_chain_starts_from_silence`. `the_host_block_size_does_not_change_the_sound` and `every_pedal_off_is_a_bit_exact_bypass` are unchanged and pass.
- **One test changed.** `a_pedal_switched_back_on_does_not_replay_its_old_sound` now waits 7 s after the switch-off, longer than the 6 s cap, before the pedal comes back on. With trails, a tail is still ringing after the 2 s the test used to wait, so the test would have caught the trail rather than the ghost. The test also now sets the chain first: the reverb wasn't in the default chain, so the reverb half had been testing nothing.
- **Not heard yet.** The park threshold and the 6 s cap come from the ADR's measurements; the tests check levels, not how a ring-out sounds on a real bass. Listen to the delay and the reverb with the switch on and off.
