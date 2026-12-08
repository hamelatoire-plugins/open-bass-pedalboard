---
status: accepted
---

# A wah that sounds like a wah pedal, with a bass range and a low end kept

**Accepted and built.** `Wah` in `src/effects.rs` (ADR 0018) now runs the inductor-style model below. The prototype `src/wah_research.rs` has been removed; its useful tests are now in `effects.rs`.

## What was built

- **Range** (`wah_range`, new enum Bass / Guitar, default Bass): Bass is 180 Hz to 1.6 kHz, Guitar 350 Hz to 2.2 kHz. Shown as a BASS / GUITAR switch under the wah.
- **Lows** (`wah_lows`, new, 0 to 1, default 0.5): the low-pass share of the wet signal. The low-pass is scaled by 1/√Q, as in the prototype.
- **Q Follow** (`wah_q_follow`, new, 0 to 1, default 1.0): Q falls as Q ~ f^-0.3 at full, so the peak thins toward the toe.
- The band-pass and low-pass come from one trapezoidal filter, `dsp::Svf2`, with the band-pass at a peak gain of 1.
- Position, Q and Mix keep their ids. **The Q default is now 0.25** (base Q 4.0, which is the Q the model was tuned at; it was 0.4, Q 5.2).
- Gain is not compensated across the sweep. The peak falls with Q Follow, and the output is left to Output's auto gain (ADR 0022).

**Changed defaults:** the researched sound is the default, as the user asked. A session saved before this change loads with the new sound, not the old one: a missing `wah_lows` or `wah_q_follow` takes its default. The ADR's earlier proposal (defaults at the old sound) is not followed.

**Not built, as the ADR says:** saturation on the resonant peak (option 4), and a pot-taper curve. Both wait for a real pedal measurement.

**Still open:** the measurements of a real pedal (see Open questions) were not made, so the direction and size of Q Follow are the model's, not measured. The sources marked **unread** are still unread. The renders were not listened to on a real bass.

## Context

`Wah` is an ideal state-variable band-pass, swept on a log curve from 180 Hz to 1.6 kHz, with 0.25 of the dry bass added under it. Its Q is a single value (`wah_q`, 2 to 10), and its gain is the same everywhere in the sweep. A real inductor wah is not like that. Its resonance Q, its peak gain and its response shape change with the pedal's angle, and its low end comes from the circuit rather than from a dry blend. This ADR asks what a bass wah should change, and measures how much.

## Sources

I could only read what the sources below let me read. Items marked **unread** are from search snippets or memory and need checking before anyone relies on them.

- **Smith, "Digitizing the CryBaby" and "Choice of Wah Filter Structure"** (CCRMA, *Making Virtual Electric Guitars*, Faust strings): read. He measured a Dunlop CryBaby at pedal positions 0, 1/2 and 1 (heel, middle, toe) and wrote that "resonance-frequency, Q, and gain all vary significantly with pedal angle". He rejected the state-variable filter, which has separate frequency and Q controls, for a second-order biquad fitted to those three measurements and interpolated over the wah variable. He reports that the fitted model sounded very accurate, and that loudness varied with frequency, so he planned a gain-scaling function. The page gives the measurement method (exponential sine sweep, 40 Hz to 10 kHz, impulse responses at three settings) but not the measured Q or gain values, which are in figures. Sources: https://ccrma.stanford.edu/realsimple/faust_strings/Choice_Wah_Filter_Structure.html and https://ccrma.stanford.edu/realsimple/faust_strings/Digitizing_CryBaby.html
- **ElectroSmash, Vox V847 and Cry Baby analyses**: the V847 page returned HTTP 404 on fetch, so **unread**. Its outline (search snippet) covers the resonant LC with a fixed inductor and a moving resistor, Q modification, and the inductor. https://electrosmash.com/vox-v847-analysis
- **R.G. Keen, "The Technology of Wah Pedals"** (geofex.com): the fetch failed (connection reset), so **unread**. It is the usual reference for inductor-wah topology, Q, and inductor asymmetry.
- **Smith and Yeh (DAFx)**: no paper was found on search, so **unread**. Holters and Zölzer (DAFx 2011) model a CryBaby as a time-varying circuit and note that the continuous pot position matters; this is from a search snippet and is **unread** in full.
- **Bass wahs (retailer and review pages, search snippets only, **unread** in full)**: the Dunlop 105Q Cry Baby Bass Wah has a Q control, and the wah covers mids and highs while the fundamental stays strong. The Dunlop JTC95 has a Wah Q and a clean blend that keeps the deep bass. The MXR M-188 has a Range control for the frequency floor and a Blend control. These are product descriptions, not measurements.

**Not established** by any source I could read: the Q and gain of a real pedal at each angle, the pot taper a Cry Baby uses, the inductor's saturation level, and whether bass wahs use a different inductor or a different network. Those need a real pedal measured (see Open questions).

## What a real inductor wah does, as far as it is known

- **Topology:** the inductor (about 500 mH in a Cry Baby, per the ElectroSmash bill-of-materials snippet) and a fixed capacitor form a resonant tank. A resistor in the tank, set by the pot, moves the resonance and changes its Q. The output is taken across that tank, so the shape is a resonant band-pass. Smith's biquad fit is a second-order section, which is the same family.
- **Q and gain change with the sweep:** Smith measured both, and so did others (Keen), but the direction and size are not in the pages I could read. The model below sets Q to fall as the sweep rises. That direction is a **hypothesis** to check on a real pedal, not a sourced fact.
- **Low end:** a band-pass alone takes the fundamental of a low E away, because it sits far below the centre. The shipped wah keeps 0.25 dry for this. A real wah's low end comes from the tank's own response below resonance, which behaves like a low-pass, so the fundamental is not removed. That is the gap the inductor model tries to close.
- **Inductor saturation:** claimed in the usual forum and magazine accounts, with the core saturating at high drive and changing the peak. Not measured here. The prototype's soft-clip stands in for it, and its harmonics could not be measured reliably (see below).

## Gaps in `Wah` for a bass

1. **Low end:** on the measured model, a 41.2 Hz fundamental comes out at **-12.2 dB** at heel, middle and toe. A low E loses most of its level under the wah, and the 0.25 dry is what keeps it there.
2. **Flat Q and gain:** the peak is +2.7 dB everywhere in the sweep and Q is fixed, so the toe does not get thinner and the heel does not get more honking the way a real pedal's response changes. Smith's measurement is the strongest source for this point, though not for its size.
3. **One range:** 180 Hz to 1.6 kHz suits a bass. A guitar-style range (350 Hz to 2.2 kHz) is not on offer, and the bass range has no lower option for the deepest notes.
4. **Sweep feel:** the pot's taper is a log curve. Real pots are often not log, and a taper decides how much of the sweep the heel and toe get. Not measured against a real pot.

## Prototype and measurements

`src/wah_research.rs` (test only). Each model is run as a steady sine at each position (heel 0, middle 0.5, toe 1), with the gain read from the last 0.1 s of a 0.25 s run. Peak gain and Q come from a 1/48-octave grid over 30 Hz to 3.4 kHz, and Q is the peak frequency over the -3 dB width. CPU is `cargo test --release` on this machine, so it is relative.

Models:
- **current**: the shipped `Wah` at its default Q.
- **inductor_bass**: a trapezoidal state-variable filter giving its low-pass and band-pass together. The output is 0.25 dry plus 1.6 times a mix of 50 % band-pass and 50 % low-pass (low-pass scaled by 1/√Q). Q is 4 at 180 Hz and falls with frequency (`q_slope` 0.3, so Q ~ f^-0.3). Range 180 Hz to 1.6 kHz, log taper.
- **ind_fixed_q**: the same with `q_slope` 0, which isolates the Q effect.
- **guitar_range**: the inductor model on 350 Hz to 2.2 kHz.

| model | pos | peak gain | peak at | Q (approx.) | low E 41.2 Hz |
|---|---|---|---|---|---|
| current | heel | +2.67 dB | 180 Hz | 2.9 | **-11.7 dB** |
| current | middle | +2.67 dB | 539 Hz | 2.8 | -12.2 dB |
| current | toe | +2.66 dB | 1.59 kHz | 2.7 | -12.2 dB |
| inductor_bass | heel | +5.80 dB | 180 Hz | 2.2 | **-3.2 dB** |
| inductor_bass | middle | +4.63 dB | 531 Hz | 1.6 | -2.9 dB |
| inductor_bass | toe | +3.52 dB | 1.55 kHz | 1.1 | -2.0 dB |
| ind_fixed_q | heel / middle / toe | +5.80 dB all | 180 Hz / 531 Hz / 1.59 kHz | 2.2 / 2.2 / 2.3 | -3.2 / -3.8 / -3.9 dB |
| guitar_range | heel | +5.08 dB | 344 Hz | 1.8 | -3.2 dB |
| guitar_range | middle | +4.12 dB | 855 Hz | 1.3 | -2.6 dB |
| guitar_range | toe | +3.21 dB | 2.12 kHz | 1.0 | -1.8 dB |

Reading the table:
- **Low end:** the inductor model keeps the low E about **9 dB** louder at heel than the shipped wah (-3.2 dB against -11.7 dB). That is the main bass gain. It is also more than a wah should give: the low-pass path lets the fundamental through at full level, so at 0 the wah stops being a wah and becomes a filter mix. The blend therefore needs a control (see the recommendation).
- **Gain across the sweep:** with Q falling as the sweep rises, the inductor model's peak falls from +5.8 dB at heel to +3.5 dB at toe, about **2.3 dB** of tilt. With Q fixed it is flat (+5.8 dB). The tilt is a model choice, and Smith's warning that loudness varies with frequency is the reason to allow it, not a measured size.
- **Peak shape:** Q falls from about 2.2 to 1.1 across the sweep in the inductor model, which is a broader, smoother peak at toe. Q is measured by a coarse -3 dB width, so treat the values as ±0.3.
- **Range:** the guitar range moves the peak to 2.1 kHz at toe and loses the 180 Hz end; the bass range keeps it. Both keep the low E equally. The range matters for the peak, not the low end.
- **Harmonics: not measured.** The H2 and H3 readings are the same (-35 and -35 dBc) in every model, including the linear ones, so they come from the measuring window, not the models. The soft-clip (`drive`) is in the code but has no reliable number here. Its effect needs a two-tone or a swept-sine measurement with an integer number of cycles.
- **CPU:** the current wah runs at **43 ns per sample** and the inductor model at **49 ns**, release build, one channel. At 48 kHz that is about 0.2 % of one core per channel, so cost is not a concern.
- **Latency:** none in either model.

## Options

1. **Keep `Wah`; add a range control only.** Smallest change. Fixes the choice of range (bass or guitar), but not the low end or the sweep feel.
2. **Inductor model as the default.** Closest to a real wah, but it changes the sound of every saved session with a wah. Breaks "a saved session sounds the same".
3. **Inductor model behind new controls at their current-sound defaults (recommended).** Old sessions load with the old behaviour, and the new controls are opt-in.
4. **Saturation on the resonant peak.** Adds colour, but the harmonics are not measured, so this is a later step once they are.

## Recommendation

Option 3. Keep every current parameter id and value, add new ones beside them, and default them so an old session sounds exactly the same:

- **`wah_range`** (new enum, bass / guitar): bass is the current 180 Hz to 1.6 kHz; guitar is 350 Hz to 2.2 kHz. Default bass.
- **`wah_lows`** (new, 0 to 1, the low-pass share of the wet signal): 0 is today's band-pass and dry blend; higher values bring the low-pass in, which keeps the low E. Default 0, so the sound is unchanged. A "clean blend" in the bass-wah sense maps here.
- **`wah_q_follow`** (new, 0 to 1): how far Q falls as the sweep rises. Default 0 (fixed Q), so the current sound is unchanged.
- **Position** stays the automatable parameter with its current id and range, and the heel-to-toe map stays log. A pot-taper curve is not recommended until a real pedal has been measured.
- **Gain:** with `wah_q_follow` on, the peak falls by about 2 dB across the sweep. Compensate in the output so the level is even, or leave it to the Output's auto gain (ADR 0022).
- **No latency, no allocation:** the trapezoidal filter gives both outputs in one pass, and the model adds about 6 ns per sample.
- **Tests:** keep `wah_peaks_where_its_position_says`. Add one that proves the defaults match today's `Wah` bit for bit, and one that a low E keeps more level with `wah_lows` on.

Before building: measure a real Cry Baby or Vox at the three positions, with a low E fundamental and a swept sine, to set the direction and size of Q and gain. The Q-falls-with-sweep direction in this model is the piece of the design that is least certain.

## Consequences

- The wah's Position, Q and Mix keep their ids. The new controls are new parameters, saved with the session and reset to a bit-exact current sound. Mix and Q behave as now.
- Sessions saved before this change load with the new defaults (`wah_lows` 0.5, `wah_q_follow` 1.0, range Bass, Q 0.25), so their wah sounds like the new model, not the old one. This was chosen over keeping the old sound.
- The prototype and its measurements stay as test-only code. Building the model means moving `Svf3` into `src/dsp.rs` next to `Svf`.

## Open questions

- Real pedal data: Q, gain and frequency at heel, middle and toe for a Cry Baby, a Vox V847 and a bass wah (Dunlop 105Q, or a Mutron if one can be found), with a low E as the input. This decides `wah_q_follow`'s direction and size.
- The pot taper: a Cry Baby, a V847 and a bass wah may differ. Not decided here.
- The inductor's saturation: whether the soft-clip should be on by default, and how hard. Needs harmonics measured properly.
- The sources marked **unread** (ElectroSmash V847, Keen, Smith and Yeh's DAFx paper) should be read before this is built.

## Renders

Rendered in the scratchpad (not committed), one 6-second bass figure: low E and G plucks with their harmonics, the pedal rocked heel to toe and back twice.
- `wah_input_dry.wav`: the dry figure.
- `wah_before_current.wav`: the shipped `Wah`.
- `wah_after_inductor_bass.wav`: the inductor model.
They were written with `WAH_RENDER_DIR` set (`cargo test --release --lib wah_research_renders`). They have not been listened to on a real bass, which AGENTS.md requires for any pedal change.
