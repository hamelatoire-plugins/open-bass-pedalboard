---
status: accepted
---

# Gain staging across the board: measure the levels, keep the nonlinear slope, and add an input reference

The board has no shared level. Each pedal has its own Input, Output or level knob, the defaults are not set against one another, and some pedals are strongly level-dependent. This research measures what each nonlinear pedal does to a bass DI at typical levels, and asks whether the board needs a shared calibration, an input trim or per-pedal unity makeup. Its answer: **no shared calibration yet**. Keep each pedal's level slope (it is most of the sound), set a nominal operating point of −12 dBFS peak for a bass DI, and document it in the editor. A later change can add a −18 dBFS = 0 dBu reference for the meters. Nothing in the plugin is changed by this ADR; the prototype is test-only in `src/gain_staging_research.rs`.

## Method

- **Signal.** A 55 Hz sine (the bass fundamental; its harmonics fall on exact bins) at sine peak levels of −36, −24, −18, −12 and −6 dBFS. Peaks of −12 to −6 dBFS are a typical bass DI. Two seconds per run: the first second settles the pedal, the second is measured.
- **Chain.** Each pedal runs alone, with every other effect off (a bit-exact bypass, `every_pedal_off_is_a_bit_exact_bypass`). Input, Output and auto gain are at their defaults (0 dB, off). Pedals not under test sit after the one under test in a default-order layout, so they don't change the result.
- **Metrics.** *gain dB*: output RMS minus input RMS over the measured second. *d vs −36*: the gain at each level minus the gain at −36 dBFS, which is the level slope. *h2, h3*: the second and third harmonics relative to the fundamental. *out peak*: the output's peak level in dBFS.
- **Run.** `cargo test --lib gain_staging_research::tests::research_table -- --nocapture` (about 5 s in a debug build). The bypass check (`bypass_is_unity_at_every_level`) passes at 0.00 dB.

## Results

**Bypass:** 0.00 dB gain and no harmonics at every level (the harness is sound).

**Compressor (4:1, default input 6 dB, output 6 dB)**

| peak dBFS | gain dB | d vs −36 |
|---|---|---|
| −36 | +12.00 | 0.00 |
| −24 | +7.75 | −4.25 |
| −18 | +3.25 | −8.75 |
| −12 | −1.25 | −13.25 |
| −6 | −5.75 | −17.75 |

The comp adds 12 dB of gain at quiet playing and takes 6 dB back at a hot DI, so its *output* is almost flat across 30 dB of input (out RMS −27 to −15 dBFS). Its 6 dB output and 6 dB input defaults are what make a quiet bass sound loud. Its harmonics stay below −60 dB (the compressor adds no distortion).

**Drive (default 0.4; hot 0.8)**

| peak dBFS | drive 0.4 gain | d vs −36 | drive 0.8 gain | d vs −36 |
|---|---|---|---|---|
| −36 | +6.65 | 0.00 | +19.91 | 0.00 |
| −24 | +6.61 | −0.04 | +18.78 | −1.13 |
| −18 | +6.47 | −0.18 | +16.32 | −3.59 |
| −12 | +5.97 | −0.68 | +11.98 | −7.94 |
| −6 | +4.43 | −2.23 | +6.88 | −13.04 |

At 0.8 the drive's output peaks at +1.8 dBFS for a −6 dBFS DI, so the clipper pushes the next pedal and the host above full scale. The 2nd harmonic grows from −52 to −27 dB (0.4) as the level rises, so the even-harmonic colour is level-dependent too.

**Fuzz (default 0.5)**

| peak dBFS | gain dB | d vs −36 | out RMS dBFS | out peak dBFS |
|---|---|---|---|---|
| −36 | +26.74 | 0.00 | −12.3 | −9.1 |
| −24 | +20.70 | −6.04 | −6.3 | −3.8 |
| −18 | +15.66 | −11.08 | −5.3 | −3.4 |
| −12 | +10.60 | −16.15 | −4.4 | −3.4 |
| −6 | +6.04 | −20.70 | −3.0 | −1.6 |

Fuzz is the most level-dependent pedal here: 21 dB of gain slope. Its output settles near −3 to −5 dBFS whatever goes in, so after a fuzz the board's level is set by the fuzz, not the DI.

**Crusher (6 bit, 6 kHz)**

| peak dBFS | gain dB | d vs −36 |
|---|---|---|
| −36 | −6.07 | 0.00 |
| −24 | +0.50 | +6.57 |
| −18 | +0.16 | +6.24 |
| −12 | +0.05 | +6.12 |
| −6 | +0.01 | +6.08 |

The bit depth gives a quantiser with a 1/32 step (about −30 dBFS), and a sine below that step is partly rounded away: the quiet sine is 6 dB down and the rest is unity. This is a real level dependence below about −30 dBFS, most visible on the quietest notes. It stays within 0.1 dB above −24 dBFS.

**Phaser (JFET)**

The gain is −0.27 dB at every level, and the harmonics stay below −93 dB. The phaser is linear at these levels and needs no calibration.

**NAM Amp input calibration:** not measured. A NAM capture needs a model file, which this research does not carry. From `src/amp.rs`, `NamSettings::input_db` is a plain gain before the model (default 0 dB), so the capture's own training level sets the operating point; a capture recorded at one level will saturate or thin out at another. This needs a measurement with a real capture before it is changed.

## Considered options

- **Shared calibration (−18 dBFS = 0 dBu).** It gives the meters and the knobs one reference. But every pedal here is level-dependent, so a shared reference only moves the operating point; it cannot make drive or fuzz linear. Worth doing for the meters, not for the pedals.
- **An input trim (one knob in front of the board, or per-pedal input).** The board already has Input (−24 to +24 dB), and the comp's Input sets its threshold crossing. A second trim would duplicate Input. Rejected for now.
- **Per-pedal unity makeup (fix each pedal's gain to 0 dB at the nominal level).** It would hold the level at −12 dBFS and only there. The fuzz's 21 dB slope and the drive's 13 dB slope at 0.8 are the sound (compression and clipping), so flattening them would remove the pedal's character. Rejected as a default; a per-pedal "level match" would be a later option.
- **Keep the slopes, set a nominal point (recommended).** Each pedal keeps its level response. The board is designed to run with a DI peaking around −12 dBFS, and the existing auto gain (ADR 0022) keeps the output loudness steady across a note's level changes. Document the nominal point in the README and check the comp's +12 dB quiet gain in the editor's display.
- **Crusher dither.** The quiet-note step could be removed with a dither at the quantiser. It adds noise, so it is a sound decision for a later ADR, not a calibration one.

## Recommendation

1. **No shared calibration yet.** Keep each pedal's level response, and treat −12 dBFS peak as the board's nominal bass DI level in the README.
2. **No input trim.** The existing Input knob covers it.
3. **Watch the drive at 0.8 and the fuzz before the next pedal:** the drive's output reaches +1.8 dBFS and the fuzz sits near −3 dBFS. A later change could add a soft clip at the Output or a meter warning, decided by listening, not here.
4. **Measure the NAM Amp with a real capture** before setting its input default.
5. **Consider the crusher's quiet-note step** in its own ADR.

Limits: these are sine measurements at 55 Hz, with default knobs and a debug build. They don't cover a real bass's transients or the editor's meters. The comp's Input and the drive's tone stack change the slope, so they need checking on a real bass.

## What was built

- **No shared calibration, no input trim, no per-pedal makeup**, as recommended. Each pedal keeps its level response.
- **The nominal point is documented in the editor**: the Input knob's hover text says a bass DI that peaks near −12 dBFS is the board's nominal level.
- **Nothing else changes in the DSP.** The level slopes are kept by regression tests in `src/pedals.rs` (`gain_staging_tests`): the bypass is unity at every level, the compressor's quiet-to-hot slope is over 15 dB, and a fuzz's output moves by under 12 dB for a 30 dB input change.
- The prototype `src/gain_staging_research.rs` is deleted; its table is in this ADR's results.
- Not built: the −18 dBFS = 0 dBu meter reference, a soft clip at the output, and the crusher's quiet-note step. Each is a later decision.
