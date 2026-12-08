---
status: accepted (built)
---

# The noise gate needs hold, a range and a mains-blind detector

The gate (`Gate` in `src/effects.rs`, ADR 0018) has two controls, Threshold and Release (the research prototype is in the section "How this was measured"; it was built as described under "What was built"). It works on a plucked low E, but it fails in three ways that matter on bass: it chatters on a decaying note, it is held open by mains hum, and it cuts the closed signal to silence with no range. This ADR records the research, the measurements on a synthetic plucked E over hum and noise, and a recommended design. Nothing in `src/effects.rs` or the plugin changes in this ADR. The prototype is test-only in `src/gate_lab.rs`.

## What the gate does now

- **Detector:** a peak follower with a 10 ms release (`env_release = one_pole(0.01)`), so the level is the peak of the last few milliseconds, decaying between peaks.
- **Hysteresis:** opens above the threshold, closes 6 dB below it (`GATE_HYSTERESIS_DB`). Fixed, not a control.
- **Gain:** 0.8 ms attack and a Release one-pole, both in linear gain, to full mute. No range, no hold, no sidechain filter, no lookahead, so no latency.

## What the sources say

Sources are cited by the page I read. I could not reach the text of Reiss and McPherson's *Audio Effects* gate chapter or a DAFX paper on gates in this research, so the points below from those two are not verified here and are marked as such.

- **Hysteresis and separate thresholds.** A lecture module on gate processing describes open and close thresholds that stop the gate switching too often ([York University, module 12 processing](https://wiki.eecs.yorku.ca/course_archive/2018-19/F/4462/_media/module12-processing.pdf)). Sound on Sound gives a -30 dB open, -40 dB close example and says hysteresis lets a plug-in treat a signal crossing from above differently from one crossing from below ([SOS, production techniques with gates and expanders](https://www.soundonsound.com/techniques/production-techniques-using-gates-expanders)).
- **Hold stops chatter.** SOS's advanced gating series says chatter appears mostly with fast attack and release settings, that raising hold usually stops it, and that low bass can chatter too, sounding like distortion because the gate reacts to each waveform cycle. It also notes gates without a hold control often have a fixed few-millisecond hold built in to prevent it ([SOS, advanced gating techniques part 1](https://www.soundonsound.com/techniques/advanced-gating-techniques-part-1)). An older SOS tip gives roughly 50 ms of hold as a starting point, or the shortest value that stops jitter. The tip is device-specific, so it's a starting point only.
- **Range, not a hard cut.** Range sets how much a closed gate attenuates. Maximum range silences the signal. Expanders apply a gentler, level-dependent reduction, and a gate is an expander with an infinite ratio ([SOS, production techniques](https://www.soundonsound.com/techniques/production-techniques-using-gates-expanders)).
- **Peak versus RMS.** Peak responds to brief transients and suits percussive material. RMS averages and tracks perceived loudness, suiting steadier sources ([SOS, production techniques](https://www.soundonsound.com/techniques/production-techniques-using-gates-expanders)). ADR 0004 already chose peak for the threshold to line up with the waveform.
- **Sidechain filtering.** Dead Duck's expander has a sidechain high-pass from 10 Hz to 2 kHz so low content can't trigger gain reduction ([Dead Duck, free effects dynamics](https://deadducksoftware.github.io/free_effects_dynamics.html)). Logic's gate documents its sidechain filters as shaping only the trigger, leaving the gated audio alone ([Apple, Logic Pro noise gate](https://help.apple.com/logicpro-effects/mac/10.1/en.lproj/lgcef1bec259.html)). A reference Rust dynamics crate offers peak or RMS detection with a selectable 2nd or 4th order sidechain high-pass ([math-dsp dynamics_core](https://docs.rs/math-dsp/0.5.11/src/math_audio_dsp/dynamics_core.rs.html)).
- **Hum.** A gate doesn't remove hum; hum above the threshold holds it open, and the fix is to keep the detector from seeing it. Advice is to set the threshold so the amp is hum-free when silent. A 50 Hz notch or detector filter is the usual approach, and a broad high-pass costs bass low end, so filter the detector path only (forum practice found in search, low confidence). I found no source giving a safe detector cutoff for a bass with 50 Hz mains. The gap is narrow: a low E is 41.2 Hz and mains hum is 50 Hz.
- **Noise suppressors.** Boss's NS-2 manual describes a threshold below which suppression starts, a DECAY control for the fade after the signal falls below it, and a reduction-or-mute mode ([Boss NS-2 manual](https://www.adorama.com/col/productManuals/BSNS2.pdf)). ISP's Decimator claims Time Vector Processing with dynamic filtering and low-level downward expansion, and that older designs have a release dead zone that hurts fast and sustained notes. Both are vendor claims without detail, so I've used them only as direction ([ISP product listing](https://www.zzounds.com/item--ISPDECIMATORII)).

## The gaps, measured

The test scene is a plucked E at 41.2 Hz, 0.5 s in, decaying with a 0.9 s time constant from -6 dBFS peak, over 50 or 60 Hz hum with a second harmonic, and white noise at -62 dBFS RMS. Threshold -45 dB, hysteresis 6 dB, as the current gate. Each variant runs the same scene.

| Variant | Hum | Chatter (closes during note) | Note lost (ms) | Residual dB between notes | Stuck open in silence |
|---|---|---|---|---|---|
| Current `Gate` | 50 Hz -50 dB | 18 | 0 | -119.5 | 0% |
| A: 25 ms detector, range -40, no hold | 50 Hz -50 dB | 0 | 0 | -51.9 | 100% |
| B: A + 60 ms hold | 50 Hz -50 dB | 0 | 0 | -51.9 | 100% |
| C: B + 30 Hz detector HPF, 50/60/100/120 Hz notches | 50 Hz -50 dB | 0 | 0 | -91.9 | 0% |
| Current `Gate` | 50 Hz -42 dB | not counted (never closes) | 0 | -44.3 | 100% |
| A | 50 Hz -42 dB | not counted | 0 | -44.3 | 100% |
| B | 50 Hz -42 dB | not counted | 0 | -44.3 | 100% |
| C | 50 Hz -42 dB | 0 | 0 | -84.3 | 0% |
| Current `Gate` | 60 Hz -42 dB | not counted | 0 | -44.3 | 100% |
| A | 60 Hz -42 dB | not counted | 0 | -44.3 | 100% |
| B | 60 Hz -42 dB | not counted | 0 | -44.3 | 100% |
| C | 60 Hz -42 dB | 0 | 0 | -84.3 | 0% |

Onset, from a pluck alone: attack energy against the clean note is -0.10 to -0.18 dB for every variant, and the largest sample step is 1.03 to 1.07 times the note's own. So none of the variants adds a click at the opening or cuts the attack audibly. The 0.8 ms attack and the 25 ms window are fine. The detector filters of C cost -1.6 dB at 41.2 Hz in the key, which the gate sees as slightly quieter. The note itself is not filtered.

What the numbers show:

1. **Chatter comes from the current detector's ripple.** The 10 ms peak follower dips between peaks of a 41 Hz note, so the level crosses the close threshold repeatedly as the note decays: 18 closes. A 25 ms window (longer than the 24 ms period of 41 Hz) removes that ripple. ADR 0004's reasoning holds for low notes too.
2. **The window detector makes hum worse.** The current gate appears to close on hum at -50 dB only because its ripple dips under the close threshold. With a steady detector, hum peaks at about -47 dB, which is above the close threshold (-51 dB), so once the gate opens it never closes. Variants A and B are stuck open 100% of the silence. Hysteresis can't fix this: while the hum stays above the close threshold, the gate can't close, whatever the hysteresis is set to.
3. **Hum has to be filtered out of the key.** C, with the notches and the HPF on the detector only, keeps the gate closed in silence (0% stuck, -84 to -92 dB residual) and loses no note. A 50 Hz notch at Q 8 touches 41.2 Hz by -0.4 dB, so the low E is untouched. (The first attempt used a peaking cut at -40 dB, which dented 41 Hz by 10 dB and lost 600 ms of note. The notch has to be a true notch.)
4. **Hold did not stop chatter in this scene, because the window already did.** A and B both have zero chatter, so this scene can't show hold's benefit. SOS's account of hold on long notes is still the reason to keep it, but this is a result I couldn't reproduce in a measurement, and it needs a scene where the level hovers at the threshold (a note with a long tail near the noise floor, or a sustained note with amplitude ripple) before it's trusted.
5. **Range trades silence for a floor.** At -40 dB a closed gate leaves -40 dB of the input. Residual noise between notes goes from -119 dB (current, full mute) to -92 dB (C) with hum at -50 dB. That's still under the noise floor of a bass amp, but it's a choice the user should make by ear.

## Options

- **Range (floor) instead of full mute.** A `gate_range` control from 0 to -80 dB, with -80 dB as silence. The closed gate sits at the range instead of at zero, so a decay isn't cut to nothing, which is the usual reason gates sound abrupt. Downside: the floor passes some hum and noise when closed.
- **Hold.** A `gate_hold` control from 0 to 200 ms. The gate waits this long after the level drops below the close threshold before it closes. Hold is the standard fix for chatter, and it's cheap.
- **Detector window in place of the peak follower.** 25 ms of peak, in 1 ms blocks, as prototyped. Removes the ripple, which is the chatter source. Needs C's hum filtering to be safe.
- **Mains filter on the detector only.** Notches at 50 and 60 Hz with their harmonics (100 and 120 Hz), plus a 30 Hz high-pass, as one control with Off, 50 Hz and 60 Hz settings. It keeps the bass and the audio untouched, as Logic's and Dead Duck's sidechain filters do.
- **Adaptive threshold (not prototyped).** Track the noise floor so the threshold sits a fixed distance above it. This would handle hum that drifts, noise that changes with the pedalboard, and a player who plays softly. It needs a slow floor tracker with a hold-off so it doesn't learn the note, and it's a larger change. Recorded here as a later step, not part of the recommendation.
- **Keep the current gate and add a preset.** The cheapest option, but no preset can fix chatter or hum holding, since both come from the detector.

## Recommendation

Add three controls beside Threshold and Release, and change the detector, keeping the existing ids:

1. **`gate_range`** (dB, default: silence) so a closed gate sits at the floor. At the bottom of the range the output is exactly zero, as today, so old sessions sound the same.
2. **`gate_hold`** (ms, default 0). Default 0 keeps old sessions the same. Presets set a value for bass, to be chosen by ear: the 50 ms SOS figure is the starting point.
3. **`gate_mains`** (Off, 50 Hz, 60 Hz; default Off). Off keeps old sessions the same. With it on, the detector gets the notches and the 30 Hz high-pass.
4. **Detector window** of 25 ms in place of the 10 ms peak follower. This changes the sound of every gate that is on, because it removes the chatter. It is the only change that alters old sessions, and it's a fix. It should be a decision the user takes, since it changes how existing sessions with the gate on sound.

Every new control gets a new `#[id]` and a default that matches today's behaviour (except the detector), and the new `gate_*` keys are added beside the existing ones (ADR 0013, ADR 0014). Nothing is renamed or renumbered. Latency stays zero: the filters are causal, the window looks back, and the hold and range act on the gain immediately. The window is a fixed array, so `process` stays allocation-free, and the per-sample cost is 25 comparisons.

## Consequences

- **Old sessions with the gate on sound different,** because the detector changes. Old sessions with it off are unchanged. The user should choose whether to take the detector change (see Open questions).
- **The tests in this ADR check the detector on synthetic material.** A real bass hasn't been measured. AGENTS.md asks for a listen on a real bass before a pedal's sound changes, so the defaults and presets need that, not just the numbers.
- **Closing reacts up to 25 ms later than the peak follower did,** because the window holds the peak. Opening is not delayed: the window's peak counts at once. The onset measurement showed no attack loss.
- **Hum above the close threshold still holds the gate open** if the mains filter is off. That is the known limit; the threshold must sit above hum in that case.
- **The range makes a closed gate pass audible noise** if set high. The default is silence.

## Open questions for the user

1. Accept the detector change for old sessions with the gate on (chatter goes away, sound changes), or keep the old detector behind a control?
2. Mains: Off, 50 or 60 Hz as a choice, or detect the mains frequency?
3. Hold and range defaults for the new presets: to be set by ear on a real bass, starting from the values above.

## How this was measured

`src/gate_lab.rs` (test only, `cargo test --lib gate_lab -- --nocapture`) runs the current `Gate` and three variants over the same scenes. With `GATE_LAB_RENDER_DIR` set it writes 32-bit float WAV renders of the output for each variant and scene, plus the input. The renders are not committed. They are in the scratchpad of the research session.

The prototype `src/gate_lab.rs` was deleted when the gate was built (see "What was built"). The measurements above are the record of it; the tests in `src/effects.rs` check the built gate on the same scenes.
