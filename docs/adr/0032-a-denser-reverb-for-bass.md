---
status: accepted
---

# A denser, clearer reverb for bass: an eight-line network with diffusers, and the plate as an option

## Context

The board's `Reverb` (`src/effects.rs`, ADR 0018) is a classic Schroeder-Moorer network: four combs and two allpasses per side, with a Low cut on its input (about 190 Hz by default), Decay, Tone and Mix. ADR 0025 listed its low echo density as a follow-up. The measurements below confirm it and show what else costs something on a bass.

This ADR is research only. Nothing here changes the plugin's sound. The prototypes are in `src/reverb_research.rs`, test-only (`#[cfg(test)]`), and the measurements run with `cargo test --release --lib reverb_research -- --ignored --nocapture`.

## What makes a reverb sound good, and what keeps it clear on bass

Sources, cited from memory and from search results; the numbers marked "to verify" below have not been checked against the originals.

- **Schroeder (1962)**, "Natural sounding artificial reverberation", JAES 10(3), proposed a parallel comb-and-allpass network. It is simple, and it is the source of the metallic, unevenly dense tail that the current `Reverb` has. (Cited from memory; not re-checked online.)
- **Moorer (1979)** added a lowpass in each comb, so highs die faster than lows, and an early reflection stage ("About this reverberation business", Computer Music Journal 3(2)).
- **Jot and Chaigne (1991)** generalised this to feedback delay networks (FDNs): N delay lines, a feedback matrix that is orthogonal, and per-line gains that set the decay. An FDN with orthogonal feedback keeps energy constant and spreads each echo into every line, so echo density grows quickly. Välimäki, Parker, Savioja, Smith and Abel's review, "Fifty Years of Artificial Reverberation" (IEEE TASLP 20(5), 2012), is the overview to read first ([listing](https://www.aminer.org/pub/53e9a7acb7602d97030e7538/fifty-years-of-artificial-reverberation)). Its later follow-up, "More Than 50 Years of Artificial Reverberation" (2016), states that the FDN is still the most popular parametric design. Both were checked only by abstract and listing, not full text.
- **Dattorro (1997)**, "Effect Design, Part 1: Reverberator and Other Filters", JAES 45(9): a plate reverb made from four input diffusers and a figure-of-eight tank, each half with a modulated allpass, a delay, a damping lowpass, an allpass and a delay. Dattorro reports that unmodulated tanks ring, and modulating the allpasses (about 1 Hz, a few samples deep) removes it ([Dattorro 1997, CCRMA copy](https://ccrma.stanford.edu/~dattorro/EffectDesignPart1.pdf)). The values used in the prototype (input diffusers 142, 107, 379, 277 samples at 29761 Hz with coefficients 0.75 and 0.625; tank delays 4453, 3720, 4217, 3163; allpasses 672, 908, 1800, 2656) are as I recall them. **To verify** against the paper before use; the tap table is also approximate.
- **Spring reverb.** Parker and Bilbao (DAFx 2009, "Spring Reverberation: A Physical Perspective") model a spring's dispersive chirp; Välimäki, Parker and Abel ("Parametric Spring Reverberation Effect", JAES 58(7/8), 2010) model it with a chain of dispersive allpasses plus a few delays; Parker (EURASIP JASP, 2011) makes the dispersion chain cheaper. Search results only, not read in full. Not prototyped here.
- **Echo density.** A late tail must reach high density quickly, so that single echoes are not heard. Abel and Huang (AES 2006, "A Simple, Robust Measure of Reverberation Echo Density") define the normalised echo density: the share of samples outside one standard deviation, divided by the 31.7% a Gaussian gives. 1 is fully mixed. Used below.
- **Modal density and metallic ringing.** Lines whose lengths share factors, or a comb whose feedback peaks at one pitch, colour the tail. A tail with uneven spectrum rings. Measured below as the spectral ripple.
- **Frequency-dependent decay.** Real rooms decay more slowly at low frequencies. Damping (a lowpass in the loop) makes highs die faster. Measured below as T60 per octave band.
- **Stereo decorrelation.** Two orthogonal rows of the feedback matrix give uncorrelated outputs without extra delays.
- **Keeping the low end dry.** A highpass on the reverb's input (the Low cut) stops low notes from building up in the tail. Ducking (a peak follower on the input that pulls the reverb down while playing) keeps the tail from masking the note. Open Reverb uses 10 ms attack, 250 ms release, full duck at -12 dBFS (ADR 0009 there).

## Comparison with the board's `Reverb` and Open Reverb

Open Reverb (the family's `open-reverb` repository, ADR 0003, 0005, 0009, 0010) is a fuller design: a 16-line Hadamard FDN with per-line gains and damping, four input diffusers, early reflections, a Dattorro plate tank, ducking, freeze and modulation. Its numbers are the reference for what this board would need.

| Gap on bass | Board `Reverb` | Open Reverb | Why it matters on bass |
|---|---|---|---|
| Echo density | 0.42 at 0.1 s, 0.53 at 0.2 s (default) | FDN 16 lines plus diffusers | Sparse early tail sounds grainy on sustained low notes |
| Spectral ripple (metallic) | 12.5 dB, 13.8 dB matched | not measured here | Combs give peaky, ringing tails; bass fundamentals excite them |
| T60 across bands | 1.13 s at 125 Hz, 0.50 s at 8 kHz (default) | damping ratio set per line | A flat tail (what the matched current shows) is clear; a long 125 Hz tail muds |
| Low-end build-up | +2.1 dB wet 30–120 Hz on a 41 Hz tone (no low cut) | low cut and ducking | The current, with its own low cut off, gives the most low end of the three |
| CPU | 61 ns/frame | 16 lines plus plate, heavier | All candidates are under 0.4% of one core |

The current board already has a low cut, so its low-end figure above is with no low cut at all. In the plugin, with its default 190 Hz low cut, the 30–120 Hz content is removed.

## Prototypes and measurements

Three engines, each with a 190 Hz highpass in front for the renders and the low-end test (the plugin's default). T60 and echo density are measured on raw impulse responses.

**Engines.**
- `current_board_default`: the board's `Reverb` as shipped (decay 0.5, tone 0.5).
- `current_board_t60_2s`: the same, decay bisected so the 1 kHz T60 is 2.0 s (decay 0.768).
- `fdn8_t60_2s`: 8 lines (1087 to 2203 samples, 25 to 50 ms), Hadamard feedback, per-line damping (damping 0.4), four input diffusers, designed for T60 2.0 s.
- `plate_t60_2s`: Dattorro's tank as recalled, with the decay bisected to 1 kHz T60 2.0 s (k = 0.518) and damping 0.2.

**T60 per octave band (s).** Schroeder backward integral fitted between -5 and -25 dB, 6 s impulse responses.

| engine | 125 | 250 | 500 | 1k | 2k | 4k | 8k |
|---|---|---|---|---|---|---|---|
| current, default | 1.13 | 1.12 | 1.08 | 1.03 | 0.94 | 0.74 | 0.50 |
| current, 2 s | 2.17 | 2.10 | 2.11 | 2.00 | 1.70 | 1.24 | 0.75 |
| FDN 8, 2 s | 1.96 | 1.99 | 1.95 | 1.91 | 1.77 | 1.52 | 1.11 |
| plate, 2 s | 2.08 | 1.93 | 1.95 | 2.00 | 1.98 | 1.87 | 1.70 |

The FDN's measured T60 matches its design at 125 Hz to 1 kHz, and damping shortens the highs as intended. The plate has the flattest T60 across bands, with the highs held longest.

**Normalised echo density** (20 ms windows, 1.0 = fully mixed).

| engine | 0.02 s | 0.05 s | 0.1 s | 0.2 s | 0.5 s | 1.0 s |
|---|---|---|---|---|---|---|
| current, default | 0.03 | 0.16 | 0.42 | 0.53 | 0.68 | 0.70 |
| current, 2 s | 0.03 | 0.16 | 0.43 | 0.50 | 0.64 | 0.76 |
| FDN 8, 2 s | 0.11 | 0.70 | 0.93 | 0.98 | 0.94 | 1.02 |
| plate, 2 s | 0.26 | 0.54 | 0.57 | 0.77 | 0.94 | 0.99 |

The current board stays under half density until 50 ms and under 0.7 for the whole second. Both candidates are fully dense by 0.1 s (FDN) or 0.5 s (plate). The FDN is denser earlier, so it sounds less like separate echoes.

**Spectral ripple.** Standard deviation of the tail's dB spectrum around its 1/3-octave mean, 200 Hz to 4 kHz, from a 0.37 s window at 0.3 s. Random noise gives about 5.6 dB, so values near that are smooth.

| engine | ripple |
|---|---|
| current, default | 12.45 dB |
| current, 2 s | 13.81 dB |
| FDN 8, 2 s | 6.64 dB |
| plate, 2 s | 5.87 dB |

The current tail is about twice as uneven as either candidate, which is the metallic character.

**Low end.** A 41.2 Hz tone (low E) at 0.5 amplitude for 3 s, with no highpass in front, wet output measured from 1 s to 3 s.

| engine | 30–120 Hz | 120–500 Hz | AM depth 30–120 Hz |
|---|---|---|---|
| current, default | +2.1 dB | -15.4 dB | 0.01 |
| FDN 8, 2 s | -3.7 dB | -21.2 dB | 0.02 |
| plate, 2 s | -11.6 dB | -29.1 dB | 0.13 |

**Caveat:** the three engines are not level-matched in this table (their output gains differ), so the dB values compare the spectrum of each wet signal, not its loudness. The AM depth is level-free: (max − min)/(max + min) of 50 ms RMS. The plate's 0.13 is the modulation of the tone's envelope by its modulated allpasses, which is audible as a wobble on a sustained low note. The FDN and current are both near 0.01–0.02.

**CPU.** Release build, noise input, stereo, 5 s.

| engine | ns per stereo frame | % of one core at 44.1 kHz |
|---|---|---|
| current, default | 61 | 0.27% |
| current, 2 s | 56 | 0.24% |
| FDN 8 with diffusers | 60 | 0.26% |
| plate | 86 | 0.38% |

Every engine is cheap. CPU does not decide between them.

**Renders** (scratchpad, not committed): `current_board_default.wav`, `current_board_t60_2s.wav`, `fdn8_t60_2s.wav`, `plate_t60_2s.wav`, each as dry plus half-level wet, with the wet energy matched to the current; `dry_stimulus.wav` is the bass pluck (E1, two notes, 6 s). Before/after: current versus each candidate, same stimulus, same highpass. `measurements.txt` holds the printed tables.

**Listening has not been done.** AGENTS.md asks for changes to be heard on a real bass. These renders are for the user to listen to, and the numbers above are what the prototype measures, not what it sounds like.

## Options

1. **Keep the Schroeder-Moorer network and tune it.** Cheapest, but the ripple (12–14 dB) and sparse early density are structural: four combs with fixed lengths cannot be made denser without more lines.
2. **An 8-line FDN with four input diffusers (recommended).** Density reaches 0.93 by 0.1 s, ripple falls to 6.6 dB, and its T60 is set directly by the design. It costs the same as the current reverb. Eight lines are cheaper than Open Reverb's 16, at the cost of some graininess in very short tails, which the diffusers cover.
3. **A Dattorro plate.** The flattest T60 and the smoothest spectrum (5.9 dB), but its modulated allpasses put a 0.13 AM depth on sustained low notes. A bass that rings at 41 Hz would wobble. Keep it only as a separate, optional mode, with the modulation off below about 120 Hz, and only after the tap table is checked against the paper.
4. **Spring emulation.** Not prototyped: it needs a dispersive allpass chain and is a sound in its own right, not a better room. Leave it for a later ADR.
5. **Ducking.** Not prototyped; formula from Open Reverb (ADR 0009 there), 10 ms attack, 250 ms release, full at -12 dBFS. Cheap, and it needs listening.

## Recommended design

- **A new engine, not a change to the old one.** Add a parameter `reverb_engine` (Classic, Dense) with Classic as the default, so sessions and presets keep the current sound. Dense is the 8-line FDN with four input diffusers. The existing ids (`reverb_decay`, `reverb_tone`, `reverb_low_cut`, `reverb_mix`) stay as they are; the enum variant ids are new and permanent (ADR 0013, ADR 0014).
- **Keep the Low cut on the input,** as now, applied before the diffusers so no low end enters the network.
- **Add `reverb_duck`** (ducking, default 0, so the current sound is unchanged) beside the others, with a new id.
- **Add no latency.** Both engines are sample-by-sample with no lookahead; `Board::latency` is unchanged.
- **Keep `process` allocation-free.** The FDN's lines and diffusers are allocated in `new`; the matrix is a fixed 8x8 table.
- **Leave the plate out of the first build.** It can follow as a third engine once its taps are verified and its modulation is kept out of the bass.
- **Do not copy Open Reverb's code unchanged.** Its `reverb.rs`, `plate.rs`, `space.rs` and `line.rs` form a much larger design (16 lines, early reflections, freeze, plate tank, modes) than this board needs, and copying it would also bring its modes and editor. Port the three pieces that are small and useful instead, namely `line_gain`, `damping_pole` and the Hadamard matrix, written for 8 lines. Open Reverb's licence has to be checked for GPL-3.0-or-later compatibility before any code is taken from it, as ADR 0002 requires.
- **Tests to add when built:** an orthogonality test for the matrix, a measured-T60 test (as Open Reverb has), a density test at 0.1 s, a bounded-output test, and `param_defaults_match_the_engine_defaults` for the new parameters.

## Open questions for the user

- Listen to `current_board_default.wav` against `fdn8_t60_2s.wav` on a real bass before building. The numbers say the FDN is denser and less ringing; they do not say whether it sounds better to you.
- Approve Dense as a new engine option (Classic stays the default) rather than replacing the current reverb.
- Confirm Open Reverb's licence if you want any of its code taken, or accept a port.

## Consequences

- Nothing changes in the plugin yet. The only code is `src/reverb_research.rs` (test-only), and `src/lib.rs` gains one `#[cfg(test)] mod reverb_research;` line.
- The Dattorro values and tap table are as recalled; the plate stays an option until they are checked.
- The measurements are for the prototypes' settings. The chosen values (8 lines, 40% damping, four diffusers) would be tuned by ear on a bass before release.

## What was built

**Removed in the next major version.** The Classic network is gone, with its footswitch and the Schroeder-Moorer code. Dense is the only network. `reverb_engine` stays as a hidden, unused parameter (id `engine`), so old sessions still load.

Built into the Reverb pedal, with the research prototype removed:

- **Network switch.** `reverb_engine` (Classic, Dense) on the pedal's footswitch, ids `classic` and `dense`. **Dense is the default**, as the user asked, so sessions that don't store the setting sound different from before. Classic is the old network, unchanged.
- **Dense** is the eight-line Hadamard network with four input diffusers from the prototype, with T60 set by Decay (0.5 s at 0, 2 s at 0.5, 8 s at 1) and damping by Tone. Its loudness was matched to Classic within about 0.6 dB on a test burst. No allocation in `process`; no added latency.
- **`reverb_duck`** (default 0, off): the wet dips while the bass plays, with a 10 ms attack, 250 ms release, full at -12 dBFS, on either network. It is shown as the fifth knob, DUCK.
- **Not built, as the ADR says:** the Dattorro plate (its modulated allpasses wobble sustained low notes; left for a later ADR) and the spring.
- **Open Reverb code** was not copied. The damping pole and Hadamard matrix are written from the prototype's formulas, so ADR 0002's licence check does not apply to them.
- **Tests:** orthonormal matrix, measured T60 at the design value, echo density at 0.1 s, bounded and decaying output, loudness match, ducking, and the existing tail test on both networks.

**Not verified:** the ADR asked for listening on a real bass before building. The chosen values (damping 0.4 at Tone 0.5, the diffuser gains) were not tuned by ear, so the sound needs a listen before release.
