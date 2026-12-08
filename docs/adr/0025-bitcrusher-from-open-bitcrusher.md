---
status: accepted (built)
---

# A bitcrusher from Open Bitcrusher, with clean lows

The board needs a bitcrusher: fewer bits and a lower sample rate, for the grit and aliasing a bass player
expects from a crusher. Open Bitcrusher already has a tested one, with bit depth, sample-rate reduction,
an anti-alias filter and a dither. This ADR copies its DSP into this repo instead of writing another, and
adds what a bass needs on top: clean lows under the crush, so the fundamental stays solid.

## What is copied

`src/crusher.rs`, `src/quantize.rs` and `src/filter.rs` are copied unchanged from Open Bitcrusher at commit
`700b6c8`, with their tests. They're the crusher itself (bit depth, hold, the anti-alias and smoothing
filters, the DC blocker, the mix and output), the quantizer and its noise, and the low-pass and DC-blocker
filters. A fix to any of them goes to Open Bitcrusher too, as with the other copied files (ADR 0021).

The pedal, in `src/effects.rs`, sets the crusher's controls and does the rest:

- **Bits** (1 to 16), fractional, so the knob glides between whole depths. Mid-tread quantizing, the one
  Open Bitcrusher uses by default, with no dither.
- **Rate**, in hertz, from 1 kHz to 22 kHz, skewed so the low rates get most of the knob. The samples are
  held at that rate.
- **Lows**: the bass's low band, below 200 Hz, is taken out before the crusher and added back clean, by the
  Lows amount. At 1 the fundamental of a low E comes through clean under the crush; at 0 the crusher takes
  the whole note. The low band is a second-order low pass, so the crusher gets the highs and the clean low
  band is the bass's own.
- **Mix** and **Level** (−24 to +12 dB), the pedal's own, as the crusher runs fully wet at unit gain.

The anti-alias filter is on, so held samples don't fold back into the bass. The smoothing filter is off,
as in Open Bitcrusher's default, so a bass note's steps stay audible. The DC blocker is off too: it is
on in Open Bitcrusher, but its 5 Hz corner smears the steps of a note that is quantized to a few levels,
and a mid-tread quantizer keeps a symmetric signal's offset at zero anyway. Drive, dither, jitter, the
quantize mode, the rate mode and the two smaller filter switches are left out, so the pedal has five knobs
and fits the minimum window (900 x 600).

## Decision

**Pedal 21, `Crush`**, at the end of `Pedal`, so every saved number stays where it was (ADR 0013, 0018). It
has a parameter group `Bitcrusher` with the id prefix `crush` (`crush_on`, `crush_bits`, `crush_rate`,
`crush_mix`, `crush_lows`, `crush_level`), a face with five knobs (BITS, RATE, LOWS, MIX, LEVEL) and a
screen that draws the stepped wave for the current bit depth and rate, from the same quantizer the engine
uses. Its colour is pale gold, and it takes its slot's path like any other effect (ADR 0019).

It adds no latency, runs a frame at a time, and is a bit-exact bypass when off (its fade is off, so
`process` returns before touching the sample). Everything it needs is allocated in `new`.

## Considered Options

- **Writing a new crusher:** rejected. Open Bitcrusher's is tested, and this is the same family.
- **A plugin-style crusher with all of Open Bitcrusher's controls:** rejected. Nine knobs don't fit the
  pedal, and most of them (dither, jitter, quantize mode) are for a converter, not a pedal.
- **Lows as an addition, like the fuzz's clean lows:** rejected. Adding the clean low band on top of a
  crushed one doubles the fundamental, and the level jumps as Lows moves. Replacing the crushed low band
  keeps the level the same whatever Lows is.
- **Crushing everything, then swapping the crushed low band for the clean one:** rejected. The low pass's
  phase doesn't cancel between the crushed signal and the clean one, so some of the crush's low content
  stays in the fundamental. Taking the split before the crusher, as the pedal does, keeps the low end clean
  (`lows_keep_a_low_e_through_the_crush`).

## Consequences

- `Pedal` has 22 kinds, and `chain::KINDS` is 22. The board's saved word and the presets are unchanged for
  the boards that don't use the pedal.
- `Settings` has a `bitcrusher` field and `BassPedalboardParams` a `bitcrusher` group, with the ids above.
  All are saved in sessions and presets from now on, so renaming them breaks saved work.
- The three copied files are a second copy of Open Bitcrusher's code. A fix there goes to Open Bitcrusher
  too.
- The site and the README count the effects as twenty. The Linux package descriptions in
  `installer/linux/build.sh` still say nineteen; they change with the next release.
