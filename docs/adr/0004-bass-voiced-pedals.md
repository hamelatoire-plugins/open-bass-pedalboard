---
status: accepted (built)
---

# Pedals built to keep the low end

Guitar pedals tend to thin out a bass. Each pedal here is built to leave the lows alone:

- **Octaver:** one octave down from a square wave flipped on every other upward zero crossing of the note, low-passed at 260 Hz, scaled by the note's level and smoothed. It follows one note at a time, as hardware octavers do. ADR 0012 adds one octave up and two down.
- **Overdrive:** `tanh` with a slight bias for even harmonics, a 30 Hz high-pass in front of the tone control, and a Blend knob that mixes the clean signal beside the distortion so the fundamental stays solid. It runs at the host's sample rate without oversampling, so its highest harmonics fold back; keep Tone below its top setting on very high drive.
- **Envelope filter:** a resonant low-pass whose cutoff follows the playing strength between 90 Hz and a Range-set top, with UP and DOWN directions. The resonance is held back as it rises so the peak doesn't jump in level.
- **Chorus:** a modulated delay of 14 ms ± up to 6 ms whose wet signal is high-passed at 180 Hz, so the low end stays centred and in phase.
- **Compressor:** a feed-forward compressor. Since replaced by the Input, Attack, Release, Ratio and Output design of ADR 0011.
- **Delay:** up to one second, with a low-pass in the feedback so repeats get darker and the time glides when turned.
- **EQ:** a three-band EQ in v0.1.0. Since replaced by the seven-band graphic EQ of ADR 0010.

## Consequences

The tests check pitch, levels, stability and the absence of clicks, not taste. Listen to changes on a real bass (DI and amped), at the low open strings in particular.
