---
status: accepted
---

# A built-in bass cabinet for the Cab IR pedal, with no file loaded

Today the **Cab IR** pedal does nothing until a `.wav` impulse response is loaded (ADR 0021), so a preset or a fresh board with Cab on gives the bass straight through. The only cabinet-like sound without a file is the **Amp Drive**'s fixed 6 kHz low-pass (ADR 0016). This ADR proposes a built-in cabinet in the Cab IR pedal: four bass cabinet types, a sealed or ported enclosure, a mic position, and the same Mix, Low cut, High cut and Level as the file version. It is accepted and built: the built-in cabinet is in `src/cabinet.rs`, played by the Cab IR pedal in `src/amp.rs` when no IR file is loaded. The research prototype (`src/cab_sim_research.rs`) has been removed; its checks moved to `src/cabinet.rs`'s tests.

## What was built

- **Built-in mode (option A, parametric IIR).** The Cab IR pedal plays the built-in cabinet when no IR is loaded. Its stages are the design values in "The prototype": an enclosure (ported: a fourth-order high-pass at the tuning plus the port bump; sealed: a second-order high-pass at the corner), the speaker's cone peak and top roll-off, and the mic (off-axis top roll-off; near proximity lift). At most seven biquads per channel, zero latency, computed off the audio thread in `set`.
- **Decided options.** The default is the 4x10 ported cabinet, on-axis, near. Old sessions with Cab on and no file now gain this cabinet. A loaded IR takes over from the built-in cabinet with the same crossfade as an IR change; an IR that fails to load keeps the built-in cabinet.
- **New parameters, beside the old ids:** `cab_type` (8x10, 4x10, 1x15, 2x12), `cab_enclosure` (ported, sealed) and `cab_mic` (on-axis near, on-axis far, off-axis near, off-axis far). Mix, Low cut, High cut and Level keep their ids and meanings. The editor shows the built-in response curve when no IR is loaded, with three click-to-cycle selectors under the pedal.
- **Not built.** Option C (the hybrid FIR) and option B (min-phase FIR) are not in the plugin; option C remains the upgrade path for measured targets. Option D (shipped IR files) is not built.
- **Skipped by decision.** The two steps the ADR lists before building (measuring a real cabinet and listening on a real bass) were not done: the owner chose to build from these design targets and tune by ear later. The cabinet tables and mic shapes are therefore unverified against a real speaker.

## Decisions (answered)

1. Default cabinet mode: built-in 4x10 ported (the cabinet works with no file).
2. Measure first: no. Built from these design targets.


## Findings

### What makes a bass cabinet sound like one

These are summarised in my own words from the sources below and from general practice. Where a point is a design guess, the table in "The prototype" says so.

- **Enclosure.** A cabinet is a box with a speaker in it, so the bass is limited by the box. A **sealed** box is a second-order high-pass (12 dB per octave) with a gentle corner. A **ported** (vented) box is fourth-order (24 dB per octave) below its tuning, with a bump just above the tuning frequency where the port resonates (Small, 1973; the abstract I read describes the vented box as a fourth-order high-pass that can be given a range of responses, and says enclosure losses matter). Ported cabinets go lower and louder at the tuning, and fall away faster below it. Sealed cabinets are tighter and softer at the bottom.
- **Speaker size.** Bigger cones move more air at low frequencies and have lower resonances. A 1x15 is the usual choice for deep low end, a 4x10 is the common middle ground (a retailer's bass guide calls it a balance of tight attack and punch), and an 8x10 or 2x12 is the same surface area again, with more weight and sustain (the same guide notes that two 4x10s match an 8x10's surface area). Small cones (10") are brighter and break up sooner; big ones (15") are darker and smoother.
- **Cone breakup and top end.** Above its piston range a cone stops moving as one piece and gets a peak (breakup) in the upper mids. Bass speakers are rolled off above a few kHz, and 15" cones roll off earlier than 10" ones. Modern cabinets add a horn or tweeter for the top, which gives the high-cut its shape.
- **Power amp and speaker.** The speaker's impedance changes with frequency, peaking at its resonance, so the amp's output and damping change the response near that resonance. This is a matter of the amp, not of the cabinet's own filter, so the parametric model here leaves it out.
- **Mic.** On the cone's axis a mic hears the most top end; off to the edge it hears less, and the sound is darker. Near the grille a directional mic gets the **proximity effect**: a bass boost below roughly 100 to 200 Hz that is bigger the closer the mic is. Far from the cabinet, the sound is more of the room.
- **DI and mic blend.** The DI keeps the note's fundamental and attack, and the mic'd cabinet adds the speaker's colour. Blending them, as the Cab IR pedal's Mix does, keeps the low end firm while the cabinet adds character.

### How simulators model it

- **IR convolution.** A measured impulse response of the cabinet and mic, convolved with the signal. Most accurate for the measured cabinet and mic, and the file must be loaded. Cost is a convolution per sample; the family's partitioned convolver (ADR 0021) makes this zero-latency. Shipping third-party IRs needs a licence that permits it.
- **Parametric models.** The cabinet written as a few filters: a high-pass for the enclosure, a peak for the cone, a low-pass for the top. Cheap, zero latency, and easy to make bass-safe, but only as good as the target. Most DI pedals and amp sims use something like this.
- **Low-order IIR fits.** A measured response fitted by a cascade of biquads. Yeh, Bank and Karjalainen (DAFx 2008) measured a real 12-inch cabinet on and off axis, and fitted its linear response with parallel second-order filters, comparing 16th- and 50th-order fits; the nonlinear part was handled separately. I did not listen to their sound examples or check their fit errors. A later paper fits 16th-order IIRs to 32 guitar cabinet IRs and compares fit methods by error and runtime ([IIRNet, arXiv 2110.03691](https://arxiv.org/pdf/2110.03691)).
- **Hybrid.** Parametric or IIR for the low end, where a short filter cannot resolve 40 Hz, and a short IR for the speaker's and mic's detail above it. This is what the prototype's option C does.

Sources: [Yeh, Bank and Karjalainen, DAFx 2008, cabinet modelling](https://ccrma.stanford.edu/~dtyeh/cabinet08/dafx08cabinet.pdf) (slides and sound examples at [ccrma.stanford.edu/~dtyeh/cabinet08](https://ccrma.stanford.edu/%7Edtyeh/cabinet08)); [IIRNet, arXiv 2110.03691](https://arxiv.org/pdf/2110.03691); [Small, "Vented-Box Loudspeaker Systems", JAES 1973](https://www.aes.org/e-lib/browse.cfm?elib=1941) (I read only the abstract and the series structure, not the full text; the page may not be Part 1); a retailer's bass speaker guide, [Thomann](https://www.thomann.co.uk/onlineexpert_page_bass_amps_bass_speaker_cabs.html), for the speaker-size guidance; and a guitar mic-placement guide, [Carvin](https://carvinaudio.com/blogs/guitar-bass-education/how-to-mic-a-guitar-cab), for the on-axis, off-axis and proximity points (general practice, not measurements). I did not verify the Thiele (1971) alignment tables in this session.

### The gap in the board

| | Today | Gap |
|---|---|---|
| Cab IR, no file | Bypass (the pedal does nothing) | No cabinet without a file |
| Cab IR, a preset | The preset keeps the knobs, not the file (ADR 0021) | A preset can't carry a cabinet's sound |
| Amp Drive | Fixed 6 kHz low-pass after the clipper (ADR 0016) | No bass shaping at all, no cabinet types, no mic choice |
| Character | None | No choice of speaker, enclosure or mic |

Measured (see "The prototype"): the drive's low-pass is at 0.0 dB from 30 Hz to 1.6 kHz, -0.3 dB at 3.2 kHz and -1.6 dB at 5 kHz, so the drive sounds like a bass with a high cut and no cabinet.

## The prototype

`src/cab_sim_research.rs` is test-only (`#[cfg(test)]`). It writes each cabinet as a **target**: an enclosure high-pass or ported pair with a port bump, a speaker peak and top low-pass, and a mic (off-axis low-pass, near proximity shelf). Then it realises the target in four ways:

- **A, parametric IIR:** the target as biquads, using the plugin's own `Biquad` and `Coeffs`.
- **B, minimum-phase FIR:** the target's magnitude turned into an FIR by the cepstral method, 512 or 2048 taps. Minimum phase gives the least delay a filter with that magnitude can have.
- **C, hybrid:** the enclosure as biquads, and the speaker and mic as a 256-tap minimum-phase FIR.

The **targets are design values**, not fitted to a measured cabinet. The measurements therefore check how well each realisation matches its target, and what it costs. They do not check how close a target is to a real speaker, which needs a measured sweep (see "Next steps").

Design values, all for 48 kHz:

| Cab | Ported -3 dB | Sealed corner | Cone peak | Top low-pass |
|---|---|---|---|---|
| 8x10 | 40 Hz | 60 Hz | 2.8 kHz, +2 dB, Q 1.5 | 4.5 kHz |
| 4x10 | 50 Hz | 70 Hz | 3.5 kHz, +3 dB, Q 1.5 | 5.5 kHz |
| 1x15 | 45 Hz | 60 Hz | 2.2 kHz, +3 dB, Q 1.2 | 3.5 kHz |
| 2x12 | 55 Hz | 75 Hz | 2.5 kHz, +2 dB, Q 1.5 | 4.5 kHz |

Ported adds a +3 dB port bump at 1.2 times the tuning (Q 1.5), a guess. Mic: near adds a +4 dB low shelf at 110 Hz (proximity); off-axis adds a 3 kHz second-order low-pass.

### Measured

Run with `cargo test --lib cab_sim_research -- --nocapture`. All 16 combinations of cabinet, enclosure and mic pass: A is exact to its target, B2 and C are within 1 dB over 40 Hz to 5 kHz, and the sine-measured response of A matches its formula within 0.05 dB.

Response in dB on a grid, 4x10 ported, mic on-axis near:

| Hz | 30 | 40 | 50 | 60 | 80 | 100 | 150 | 200 | 400 | 800 | 1.6k | 3.2k | 5k | 8k |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| Target (A) | -13.3 | -3.3 | 3.1 | 5.7 | 4.7 | 3.2 | 1.2 | 0.5 | 0.1 | 0.1 | 0.4 | 2.4 | -0.9 | -7.9 |
| B, FIR 512 | -8.8 | -5.3 | -2.6 | -0.4 | 2.4 | 3.7 | 1.7 | -0.1 | -0.1 | 0.1 | 0.4 | 2.4 | -0.9 | -7.9 |
| B2, FIR 2048 | -13.6 | -2.9 | 2.9 | 5.5 | 4.6 | 3.3 | 1.2 | 0.5 | 0.1 | 0.1 | 0.4 | 2.4 | -0.9 | -7.9 |
| C, hybrid | -13.4 | -3.4 | 3.0 | 5.6 | 4.6 | 3.3 | 1.3 | 0.3 | 0.0 | 0.1 | 0.4 | 2.4 | -0.9 | -7.9 |
| Drive's 6 kHz low-pass | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | -0.3 | -1.6 | -6.8 |

Error against target, 4x10 ported on-axis near, over 40 Hz to 5 kHz:

| Option | Max error (dB) | RMS error (dB) | Biquads | FIR taps |
|---|---|---|---|---|
| A, IIR | 0.00 | 0.00 | 6 | 0 |
| B, FIR 512 | 4.76 | 2.08 | 0 | 512 |
| B2, FIR 2048 | 0.30 | 0.09 | 0 | 2048 |
| C, hybrid | 0.18 | 0.10 | 3 | 256 |

Worst case over the 16 cabinet, enclosure and mic combinations: B2 and C are both under 1 dB. For the 8x10 ported near case, B is 7.1 dB max and C is 0.18 dB.

**Latency.** Every realisation's impulse peak is at sample 2 (0.04 ms) and its first output sample is non-zero at sample 0, so no realisation has a delay line or a look-ahead. The reported host latency stays zero, as ADR 0003 requires.

**CPU.** Release build, 10 seconds of a DI bass note, one core on the development PC, as a fraction of real time:

| Option | Cost |
|---|---|
| A, IIR (6 biquads) | 0.10 % |
| B, FIR 512 | 2.0 % |
| B2, FIR 2048 | 7.2 % |
| C, hybrid (3 biquads + 256 taps) | 0.98 % |

These are relative figures for one pedal on one machine; the plugin runs several pedals.

**Renders.** Each is a 3-second DI bass note (E1, 41.2 Hz, 16 harmonics, peak-normalised to 0.5 so the levels compare by ear) through a realisation: `00-di`, `01-8x10-ported-near`, `02-4x10-ported-near`, `03-4x10-sealed-near`, `04-1x15-ported-near`, `05-2x12-sealed-near`, `06-4x10-ported-off-axis-far`, and `07-4x10-ported-near-fir512`, `-fir2048` and `-hybrid`. They are written to the scratchpad by `CAB_RESEARCH_DIR=... cargo test --lib cab_sim_research::render_di_bass_notes -- --ignored`, not committed. **These are synthetic and have not been listened to on a real bass or a real cabinet.**

## Options

- **A, parametric IIR.** Exact to its target, 0.1 % CPU, zero latency, six biquads per cabinet, coefficients computed off the audio thread and handed over like the other pedals' settings. Its limit is the target: it can't carry detail the target doesn't have.
- **B, a short minimum-phase FIR of the whole target.** Rejected. At 512 taps it misses the bass by up to 7 dB, because 40 Hz needs more than 10 ms of impulse response. At 2048 taps it is accurate but costs 7 % CPU, and still has 0.6 dB error at the bottom.
- **C, hybrid.** Accurate and cheap (1 %), and the right tool once the target comes from a measured cabinet, because a measured response can be fitted to a short FIR above the enclosure's low end. For the parametric targets, it adds nothing over A.
- **D, ship measured or licensed IR files.** Best fidelity to a real cabinet, but needs a licence that allows redistribution, and a file per cabinet, mic and position. Not proposed for v1.

## Recommendation

**Build option A, the parametric IIR, as a built-in mode of the Cab IR pedal, and keep the IR file as the other mode.** Reasons: it is exact to its target, cheapest, zero latency, and needs no file, so presets carry the whole cabinet as parameters. Option C is the upgrade path when there are measured targets; the same pedal can switch its speaker and mic stage to a short FIR without changing its parameters.

### The design

- **Source:** when no IR file is loaded, the pedal plays the built-in cabinet. With a file loaded, it plays the file, as today. A file that fails to load keeps the built-in cabinet, not silence.
- **New parameters, beside the existing `cab_*` ids (none renumbered or removed):** `cab_type` (8x10, 4x10, 1x15, 2x12), `cab_enclosure` (ported or sealed), and `cab_mic` (on-axis or off-axis, near or far). Mix, Low cut, High cut and Level keep their ids and meaning.
- **Off stays bit-exact:** with the pedal off, nothing changes (`every_pedal_off_is_a_bit_exact_bypass`).
- **No latency**, no allocation in `process`, and no lock on the audio thread (AGENTS.md rules).
- **Presets** save the built-in cabinet's parameters as they save the other knobs (ADR 0020). Presets with the file kept keep their file, as now.

### The Amp Drive's fixed low-pass

The Amp Drive keeps its fixed 6 kHz low-pass (ADR 0016); its behaviour and ids don't change. A user who wants a cabinet after the drive puts the Cab IR pedal after it. The drive's low-pass and the built-in cabinet's top roll-off then both act on the top end, so the built-in cabinet's high-cut should be set with that in mind. This overlap is not measured here.

## Consequences

- **Behaviour change for existing sessions:** a session with the Cab IR pedal on and no file is silent today (bypass). With a built-in default, it gets the built-in cabinet. The alternative is a default of "none" (bypass), which keeps old sessions unchanged. **This is a decision for the user (below).**
- New parameter ids and the `Pedal` number stays 20.
- The cabinet tables (`spec`) and the mic shapes are design values. They need the listening and measurement steps below before they ship.
- No third-party IRs, so no new licence. The code is ours, GPL-3.0-or-later (ADR 0002).

## Next steps

1. **Measure a real cabinet**, one 4x10 or 8x10 on-axis and off-axis, with a sweep, so the targets can be checked against it. Yeh et al.'s DAFx 2008 method is the model for fitting a measured response.
2. **Listen** on a real bass: the built-in 4x10 ported near against the same cabinet's IR file, and a DI note, through the prototype renders.
3. **Build the mode** only after the user approves the design and the default.

## Decisions for the user

1. **Default for the new cabinet mode:** built-in 4x10 ported (the cabinet works with no file, and old sessions with Cab on and no file gain a cabinet), or none (bypass, old sessions unchanged)?
2. **Whether to measure a real cabinet** (step 1) before building, or to build A from these design targets and tune by ear.
