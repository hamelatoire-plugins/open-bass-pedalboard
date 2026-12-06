---
status: accepted (built)
---

# Auto gain keeps the output as loud as the input

An **AUTO** switch under the Output level keeps the board's output as loud as the bass going into it, so switching a drive, the NAM amp, a fuzz or an EQ boost on changes the tone, not the volume. It's off by default; off, the board is unchanged and its bypass stays bit-exact (`switching_auto_gain_off_returns_to_a_bit_exact_bypass`). The switch shows the gain it's applying.

## How (`src/auto_gain.rs`)

- **Open loop:** it compares the loudness after Input with the board's output *before* its own gain, so it can't chase itself. Output (the knob) comes after it.
- **The target** is the ratio of the two over a 50 ms window (long enough to smooth a low E), within ±18 dB (`auto_gain_stays_in_its_range`).
- **The gain follows slowly** (a 250 ms smoother) and, more importantly, **asymmetrically**: it cuts at up to 24 dB a second, so a loud pedal coming on is tamed within a second, but boosts at no more than 3 dB a second (`it_cuts_fast_and_boosts_slowly`). A wrong reading can only nudge the level up, never pump it.
- **It holds** (target and gain both) when nothing is played (below -50 dBFS, so delay and reverb tails and a held Freeze aren't pumped up), when the board is 40 dB quieter than the input on purpose (the tuner muting), and while either level is falling fast against its 400 ms average (a note ending, a mute starting, a tail ringing on) (`the_gain_holds_through_silence_and_a_tuner_mute`).

## Considered Options

- **Setting the Input level automatically,** **an auto-gain pedal in a slot,** or **each pedal matching its own loudness:** offered to the user; matching the board's output to its input was chosen, as the one that makes comparing pedals fair.
- **Comparing the slow averages for the target:** tried first. After a silence the slow input reading lags for seconds, and with a mute starting at the same time the gain ran up 16 dB. The quick, time-aligned ratio with the asymmetric limit holds it under a decibel.

## Consequences

- New parameter `auto_gain`. Like Input and Output, it's left out of presets (ADR 0020): it's about the player's level, not the sound.
- With AUTO on, the Output knob still sets the final level, after auto gain.
