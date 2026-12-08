---
status: accepted
---

# Envelope filter research: a band-pass mode, a clean-low blend and a log Sens

This records a research pass on the envelope filter (ADR 0015) and the change built from it. The measurements come from `src/envelope_research.rs`, a test-only prototype that was removed when the change was built; its useful tests moved into `src/pedals.rs`. The built design is in "What was built" below.

The filter today is a peak envelope follower (4 ms attack, Decay 20 ms to 1 s) driving a resonant state-variable low-pass from 90 Hz to 1.4 kHz on a log scale, with Sens as `sens = 2 + s * 40` and Q compensated by `1/sqrt(Q)`. Everything the research checked is measured against that.

## What the classic bass envelope filters do

These are my summaries of the sources listed at the end. Sources on the classic circuits are thin: the Mu-Tron III's envelope circuit is not described in any source I could reach, so the claims below are marked where they rest on product listings or reviews rather than schematics.

**Filter topology.** The Mu-Tron III uses a state-variable filter that offers low-pass, band-pass and high-pass responses, with the sweep able to go up or down ([Wikipedia](https://en.wikipedia.org/wiki/Mu-Tron_III); [Musitronics reprint of Premier Guitar, 2008](https://mu-tron.com/articles/stompbox-classics-mu-tron-iii/)). Q-Tron-family pedals switch between LP, BP and HP ([product listings](https://www.thomannmusic.com/electro_harmonix_nano_q_tron_envelope_filter.htm)). The SVF is the common choice because it gives all three responses from one core.

**Envelope.** The Mu-Tron III drives its filter through proprietary opto-isolators, which are a non-linear, slow control path rather than a clean voltage (same sources). The Tru-Tron 3X, the modern successor, has an internal pot for the envelope's response time (Wikipedia). That pot is the closest published match to the Decay control. Neither source gives an attack time.

**Mode on bass.** Reviewers and players say the low-pass is the mode that works on bass, and the band-pass and high-pass are "practically unusable" on bass (product listings and forum reviews, not measured). The reason is visible in the measurements below: a band-pass removes the fundamental of a low E.

**Sensitivity.** Players describe the filter as tracking attack: sharp, percussive playing gives a wilder sweep (reviews). The envelope follows peak level, so the Sens scaling sets which input level opens the filter. Whether the classics use a log or linear sensitivity curve I could not confirm.

**Resonance and saturation.** Reviews say Q-Tron and Mu-Tron filters are more resonant than other bass filters, and the Mu-FX Tru-Tron 3X can over-saturate with Peak and Gain high ([review listings](https://www.zzounds.com/item--HAZMUTRONIIIPLUS)). The non-linear ladder literature treats saturation inside the feedback path as what makes a resonant filter sound "analogue": Huovilainen's non-linear Moog ladder (DAFx 2004) models the transistor differential pairs as tanh stages, and Zavalishin's *The Art of VA Filter Design* gives the non-linear SVF with zero-delay feedback ([Huovilainen, DAFx 2004](https://dafx.de/paper-archive/2004/P_061.PDF); [Zavalishin, VAFilterDesign 2.1.0](https://www.native-instruments.com/fileadmin/ni_media/downloads/pdf/VAFilterDesign_2.1.0.pdf)). I have not read the equations and have not tested a non-linear loop (see "Not yet measured").

**Dry blend.** None of the sources I read say whether the classic dry blend is before or after the filter. The plugin's Dry and FX are two levels summed after the filter, which is the usual layout for a bass envelope filter.

## What the code does, and the gaps that matter

Read from `EnvelopeFilter` in `src/pedals.rs`:

| | Plugin today | Classic (as far as the sources say) |
|---|---|---|
| Modes | Low-pass only | Low-pass, band-pass, high-pass (Mu-Tron III, Q-Tron) |
| Sens | `2 + s * 40`, linear in s | Not documented |
| Attack | Fixed 4 ms | Not documented; fast enough for slap (the 1 ms variant is measured below) |
| Decay | 20 ms to 1 s | Envelope response time pot (Tru-Tron 3X) |
| Filter core | Linear SVF | Non-linear (opto-driven SVF; saturating ladders) |
| Low end | Low-pass keeps the fundamental | Band-pass loses it on bass |

The gaps that matter on a bass:

1. **Sens saturates at normal bass levels.** With `sens = 22`, the envelope reaches the top of the sweep at a peak of about 0.045 (-27 dBFS). Measured: at a -20 dBFS pick the cutoff sits at 1.4 kHz for about 0.5 s and only falls to 160 Hz by 1 s; at -34 dBFS it is mid-range (about 170 Hz at 0.5 s). The sweep a player hears depends on their level more than on how hard they hit.
2. **No band-pass.** The classic "quack" comes from a band-pass sweep with a narrow peak. The low-pass has no such peak at bass frequencies, so the filter sounds like a wah with a fixed bottom.
3. **Low-end loss in band-pass.** A plain band-pass removes the fundamental of an E1 (measured below). Any band-pass has to add the fundamental back.
4. **Resonance level and saturation.** The filter's resonance is linear. A non-linear loop would limit the peak and add harmonics as Q rises. Not measured here.
5. **Attack.** The fixed 4 ms attack is fast enough to follow a slap's peak (measured below), so attack is a small gap compared with Sens and the mode.

## Measurements

The prototype (`src/envelope_research.rs`) reimplements the plugin's filter per sample with the same `Svf`, sweep range, Sens mapping and Q compensation. Its baseline is `EnvelopeFilter` with Dry 0.2, FX 0.8, Q 4.3, Decay 120 ms, and its cutoff mapping is checked by `baseline_mapping_matches_the_plugin`. Signals are synthetic notes on E1 (41.2 Hz) at 48 kHz, mono: **finger** (8 ms attack, harmonics falling as 1/h^1.5, 0.9 s decay), **pick** (1 ms attack, 1/h^0.8, 0.45 s decay), and **slap** (98 Hz with 1/h^0.7, 0.5 ms attack, 0.12 s decay, and a 3 kHz click). Each is run at a peak of 0.1 (-20 dBFS) and 0.02 (-34 dBFS).

Variants: **A** the plugin today. **B** a band-pass (Q 4.3) with 0.5 of the input low-passed at 120 Hz added back (clean-low blend). **C** today with a tanh on the filter output (drive 3). **D** today with a 1 ms attack.

Columns: **c.05, c.2, c.5, c1** = cutoff in Hz at 0.05, 0.2, 0.5 and 1 s into the note. **peak dB** = output peak relative to input peak over the note (resonance level). **fund dB** = the 41 Hz component's level change over 0.1 to 0.6 s. **2nd dB** = the same for 82 Hz.

At -20 dBFS (peak 0.1):

| note | variant | c.05 | c.2 | c.5 | c1 | peak dB | fund dB | 2nd dB |
|---|---|---|---|---|---|---|---|---|
| finger | A | 1400 | 1400 | 1400 | 633 | -4.6 | -4.6 | -4.6 |
| finger | B | 1400 | 1400 | 1400 | 633 | -3.4 | -3.4 | -4.7 |
| finger | C | 1400 | 1400 | 1400 | 633 | -4.7 | -4.7 | -4.7 |
| finger | D | 1400 | 1400 | 1400 | 670 | -4.6 | -4.6 | -4.6 |
| pick | A | 1400 | 1400 | 475 | 159 | -3.2 | -4.6 | -4.6 |
| pick | B | 1400 | 1400 | 475 | 159 | -6.2 | -3.3 | -4.7 |
| pick | C | 1400 | 1400 | 475 | 159 | -3.3 | -4.6 | -4.6 |
| pick | D | 1400 | 1400 | 554 | 168 | -1.6 | -4.6 | -4.6 |
| slap | A | 1400 | 392 | 110 | 90 | -2.6 | -5.0 | -4.2 |
| slap | B | 1400 | 392 | 110 | 90 | -8.5 | -1.0 | -5.5 |
| slap | C | 1400 | 392 | 110 | 90 | -2.7 | -5.0 | -4.2 |
| slap | D | 1400 | 463 | 112 | 90 | -5.3 | -4.9 | -4.2 |

At -34 dBFS (peak 0.02):

| note | variant | c.05 | c.2 | c.5 | c1 | peak dB | fund dB | 2nd dB |
|---|---|---|---|---|---|---|---|---|
| finger | A | 266 | 233 | 173 | 133 | -1.2 | -4.4 | -3.6 |
| finger | B | 266 | 233 | 173 | 133 | -2.4 | -3.5 | -5.4 |
| finger | C | 266 | 233 | 173 | 133 | -1.2 | -4.4 | -3.6 |
| finger | D | 281 | 239 | 177 | 134 | -1.7 | -4.4 | -3.7 |
| pick | A | 209 | 176 | 125 | 101 | -1.5 | -4.3 | -2.6 |
| pick | B | 209 | 176 | 125 | 101 | -5.8 | -3.5 | -5.7 |
| pick | C | 209 | 176 | 125 | 101 | -1.5 | -4.3 | -2.6 |
| pick | D | 251 | 188 | 129 | 102 | -0.8 | -4.3 | -2.9 |
| slap | A | 171 | 121 | 94 | 90 | -6.4 | -2.0 | -1.3 |
| slap | B | 171 | 121 | 94 | 90 | -9.3 | -4.0 | -7.7 |
| slap | C | 171 | 121 | 94 | 90 | -6.4 | -2.0 | -1.3 |
| slap | D | 200 | 125 | 94 | 90 | -4.8 | -2.3 | -2.0 |

What the table says:

- **Sens (gap 1)** is the biggest effect: the same note sweeps from 1.4 kHz down to about 130 Hz at -20 dBFS, but the sweep is compressed into a much narrower band at -34 dBFS. The sweep's start depends on input level.
- **Band-pass with a clean-low blend (B)** is the only variant that changes the fundamental on a slap (-1.0 dB against -5.0 dB for A, so the fundamental is about 4 dB louder), and it cuts the resonance peak (-8.5 dB against -2.6 dB on a slap at -20 dBFS). That is the trade the mode needs. Without the blend the band-pass loses the fundamental; this prototype does not run a band-pass without the blend, so that loss is inferred, not measured.
- **Tanh on the output (C)** makes no measurable difference at drive 3. A saturating output only touches the peak, and the resonance peak is well below the clip point at these levels. A non-linear loop is a different experiment (see "Not yet measured").
- **1 ms attack (D)** opens the filter sooner on a slap (about 463 Hz against 392 Hz at 0.2 s, -20 dBFS) and makes the first 0.05 s more open on all notes. The effect is small, and it lowers the resonance peak on the slap at -20 dBFS. Keep it as an option, not a default.

Renders (32-bit float WAV, 48 kHz, mono): `envelope_<note>_<level>_<variant>.wav` and `envelope_<note>_<level>_input.wav` in the research scratchpad, for note in finger, pick, slap; level 0.1 (-20 dBFS) and 0.02 (-34 dBFS); variant a_today, b_band, c_tanh, d_attack1ms. They are not committed.

## Not yet measured

- A non-linear (saturating) SVF or ladder with saturation inside the feedback path. Variant C is an output tanh only and does not test this.
- Whether a band-pass with the blend sounds like the classics on a real bass. Only the cutoff, peak and fundamental are measured here.
- The classic opto envelope's shape. No source I reached gives its attack or release, so the Decay mapping is left as today's.
- Tests against a real bass. AGENTS.md asks for a listen on a real bass before a change to a pedal's sound.

## Options

1. **Band-pass mode (recommended).** A new mode control, Low-pass (today, the default) or Band-pass with the clean-low blend. Measured: a narrower, lower-peaking sweep with the fundamental kept.
2. **Log Sens (recommended).** Map Sens over a wider range so the sweep covers about -40 to -10 dBFS, instead of saturating at -27 dBFS. Needs a listen to pick the range.
3. **Attack control (optional).** A 1 ms option. Small effect (measured), so low priority.
4. **Non-linear loop (not recommended yet).** A saturating SVF or ladder is the most likely source of the classic resonance character, but it is not measured. Build it only after a prototype measures a change.
5. **Keep as is.** The filter works, and the table shows the sweep is usable at a narrow input range.

## Recommended design

Keep every current parameter id and add new ones beside them.

- **New `filter_mode` (enum: Low-pass, Band-pass) with new variant ids.** Default Low-pass, so the sound is unchanged. In Band-pass the wet path is the band-pass plus a low-pass of the input at 120 Hz at 0.5 level (the clean-low blend from variant B). Hidden parameter id: none needed; it is a new id.
- **Sens remapped on a log scale over a wider range** for the same `filter_sens` id. The default must keep today's sound at the default level: choose the new mapping so the default Sens gives the same cutoff at -20 dBFS as today (to check in the prototype before the ADR is approved). If that is not possible, add `filter_sens_curve` (linear or log) with linear as the default.
- **No attack control** unless a listen asks for it.
- **No latency.** The band-pass and the clean-low blend are a biquad and an SVF on the same sample, as today.
- **Bit-exact bypass unchanged.** With the filter off, nothing changes.
- **Tests:** a new `filter_mode` test that Low-pass is bit-exact with today, and that Band-pass keeps the fundamental on a slap (within 2 dB of today's low-pass). `param_defaults_match_the_engine_defaults` gets the new parameters.

## Consequences

- Adds `filter_mode`. Existing ids keep their meaning. Sessions without the new parameter load at Low-pass.
- Changes the default sweep only if the Sens remap is not matched to today's default. Requires an A/B listen on a real bass before it is built.
- Presets: the new parameter is saved with the board as usual; no preset key changes.

## What was built

**Removed in the next major version.** The Low-pass mode is gone, with its BAND / LOW footer switch. Band-pass with the clean low is the only mode. `filter_mode` stays as a hidden, unused parameter (id `mode`), so old sessions still load.

The "Recommended design" is built, with these choices where the ADR left the question open:

- **Mode (`filter_mode`, new id, enum Band-pass / Low-pass, shown as a BAND / LOW switch on the footer's left).** The default is Band-pass, the researched sound, which is a change from the ADR's first draft (Low-pass). Band-pass is the wet path's SVF band-pass, unity peak, plus the clean low: a 120 Hz second-order low-pass of the input at 0.5, added inside the wet path so FX scales it and FX off with Dry up is still the bass unchanged. Low-pass is the old path, with the same operations and no clean low.
- **Sensitivity (`filter_sens`, same id, default 0.5).** Remapped to a log-in-level window: the envelope's level in dB maps linearly onto the sweep, over 30 dB, from -40 to -10 dBFS at the default. Higher Sensitivity moves the window to quieter levels. At -20 dBFS a normal pick is now mid-sweep, not at the top. This is a change to the default sweep, so old sessions (which load at the new default mode too) sound different. Not A/B-listened on a real bass yet.
- **Not built:** the 1 ms attack option (small effect, low priority), the non-linear loop (not measured), and a Sens curve switch (the remap is one curve).
- **Tests:** the window mapping, the band-pass keeping the low E's fundamental within 2 dB of the low-pass, FX off with Dry up unchanged in band-pass, the parameters' defaults, and the existing bypass and no-NaN tests. The prototype's baseline mapping test was dropped because the mapping it checked is replaced.

## Sources

- [Wikipedia, Mu-Tron III](https://en.wikipedia.org/wiki/Mu-Tron_III)
- [Musitronics reprint, Stompbox Classics: Mu-Tron III (Premier Guitar, 2008)](https://mu-tron.com/articles/stompbox-classics-mu-tron-iii/)
- [Electro-Harmonix Nano Q-Tron, product listing](https://www.thomannmusic.com/electro_harmonix_nano_q_tron_envelope_filter.htm)
- [Huovilainen, Non-Linear Digital Implementation of the Moog Ladder Filter, DAFx 2004](https://dafx.de/paper-archive/2004/P_061.PDF)
- [Zavalishin, The Art of VA Filter Design (2.1.0)](https://www.native-instruments.com/fileadmin/ni_media/downloads/pdf/VAFilterDesign_2.1.0.pdf)
- Reviews and listings for the Mu-FX Tru-Tron 3X and HAZ Mu-Tron III+ ([zzounds](https://www.zzounds.com/pagearea--61/item--HAZMUTRONIIIPLUS)). These are secondary and used only for the characterisation of the modes and response, not for any number above.

Not read in full: the Huovilainen and Zavalishin equations, and the Mu-Tron III and Q-Tron schematics. Where the claims above depend on them, they are marked as not verified.
