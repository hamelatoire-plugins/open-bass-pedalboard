---
status: accepted
---

# Making the NAM Amp better for bass

ADR 0021 brought in the NAM Amp pedal from Open NAM Player: a Neural Amp Modeler capture played through a resampler when its rate differs from the session's. It works, but its bass handling is untested, its Clean blend is a full-band dry signal, and the file's own input level is read and never used. This ADR measures five things (input calibration, resampling, CPU per model size, the low end, and EQ) and proposes changes for each. The measurements were made with a test-only prototype, `src/nam_research.rs`, which was removed when the changes below were built (see "What was built").

## Measured on the current pedal

All numbers came from the prototype test run (now removed) on the development machine, one core, so treat the CPU figures as relative rather than as a budget.

**Latency (resampling only, as ADR 0021 says):**

| Capture rate | Session rate | Latency (samples) |
| --- | --- | --- |
| 44.1 kHz | 44.1 kHz | 0 |
| 44.1 kHz | 48 kHz | 42 (0.88 ms) |
| 44.1 kHz | 96 kHz | 81 |
| 48 kHz | 44.1 kHz | 39 (0.88 ms) |
| 48 kHz | 48 kHz | 0 |
| 48 kHz | 96 kHz | 74 |
| 96 kHz | 44.1 kHz | 39 |
| 96 kHz | 48 kHz | 39 |

**Resampler round trip (identity model, steady-state gain):** 0.000 dB from 20 Hz to 10 kHz, and −0.37 dB at 18 kHz, in both directions.

**CPU per model size (one second of 48 kHz audio, blocks of 64):**

| Model | Time | Realtime factor |
| --- | --- | --- |
| Linear, 1 tap | 0.10 ms | 9,950× |
| WaveNet 4 channels, 3 layers | 6.1 ms | 165× |
| WaveNet 8 channels, 10 layers | 44.5 ms | 22.5× |
| WaveNet 16 channels, 10 layers | 127 ms | 7.9× |

**Low end with a thin capture.** A two-tap difference model stands in for a capture that has lost its lows (synthetic; see limits):

| Hz | Current, Clean 0 | Current, Clean 1.0 | 150 Hz crossover, dry lows |
| --- | --- | --- | --- |
| 30 | −48.1 dB | +0.0 dB | −0.0 dB |
| 40 | −45.6 dB | +0.0 dB | −0.1 dB |
| 60 | −42.1 dB | +0.0 dB | −0.3 dB |
| 80 | −39.6 dB | +0.0 dB | −0.8 dB |
| 120 | −36.1 dB | +0.0 dB | −3.1 dB |
| 1,000 | −17.7 dB | +0.2 dB | −17.7 dB |

**Loudness normalise** (the file's `loudness` metadata, target −18) gives the expected gain for each file: a file at −12 gets −6 dB, one at −30 gets +12 dB. A file with no loudness gets unity.

**Input drive.** An untrained WaveNet barely changes level across −40 to +6 dB of input (−34.2 to −33.2 dB), so it's too linear to show what a real capture does when it's driven hard. This needs a real capture to settle.

## Options and what they cost

### 1. Input calibration

The pedal's Input is in dB relative to digital full scale, and nothing in the pedal reads the capture's `input_level_dbu` metadata (it's parsed in `Metadata` and left unused). Options:

- **A. Leave Input as is.** Zero cost. Players set the knob by ear, which is what they do now.
- **B. Show the capture's input level in dBu on the pedal** as information, next to Input. Zero DSP cost, and it tells the player what level the capture was trained at.
- **C. Set Input automatically from `input_level_dbu`.** This needs the dBu-to-full-scale mapping, which I could not verify here (no real capture in the repository and no reference for the mapping). It would also change the sound of every existing session that uses a capture, so it's a breaking change in behaviour.

**Recommendation: B now.** Revisit C once a real capture confirms the mapping, and only as a new preset-free default for new pedals, never silently for saved sessions.

### 2. Resampling quality and latency

The current bridge is a 16-zero-crossing windowed sinc. Its cost is 39–42 samples (0.88 ms) at 44.1/48 kHz and 74–81 samples at 96 kHz, and it's flat to 10 kHz. The latency comes from the kernel's half-width, which scales with the number of zero crossings. A shorter kernel would reduce latency, but the flatness at 18 kHz would drop, and I did not prototype that here.

- **A. Keep it.** Under 1 ms at the common rates, and the round trip is flat in the bass and mids. Nothing to fix.
- **B. A shorter kernel** to save latency. Not worth the in-band loss for a sub-millisecond gain.

**Recommendation: A.** The latency is already reported to the host (ADR 0021), so it's compensated.

### 3. CPU per model size

The real-time limit is per instance, and the figures above put the sizes on a scale: a 4-channel WaveNet is cheap, an 8-channel 10-layer one is still well under realtime (22×), and the 16-channel one uses about an eighth of a core per instance (7.9×). Two NAM pedals on a split board double that.

- **A. Keep all sizes.** The user chooses the capture, so the cost is theirs.
- **B. Warn in the editor** when a loaded capture is above a set size (for example, its channel count times its layer count), so the player knows it's heavy before it stutters. Costs a little file-parsing at load, none on the audio thread.

**Recommendation: B**, with the threshold set from the measurements above on the machines we test on (not measured here, since CI and the user's machines differ).

### 4. A clean-low blend or crossover

The current Clean knob mixes the full-band dry bass back in. The table shows this keeps the fundamental (+0.0 dB at 30–120 Hz), but it also puts the dry top end back in full, which fights the capture's own tone at the mids.

- **A. Keep Clean as it is.**
- **B. A 150 Hz fourth-order crossover:** the low band bypasses the model and the rest goes through it. The fundamental stays within 0.8 dB from 30 to 80 Hz, and the model keeps the whole of the mids and highs. The cost is one crossover per channel (four biquads on the low path, two on the high) and no latency.
- **C. A crossover set by the player (for example, 80–200 Hz).** Not prototyped; 150 Hz gives −3 dB at 120 Hz, so a player who wants the model to handle the low mids would need a lower setting.

**Recommendation: B**, as a new control beside Clean with the Clean knob kept for existing sessions. The default crossover should be measured at 100 and 150 Hz on real captures before it's fixed. Keep the crossover at or below the low-cut point of the cabinet (Cab IR's low cut starts at 20 Hz, so no conflict).

### 5. Pre and post EQ

Not prototyped. Bass captures often carry a steep high-cut from the source; a fixed pre-emphasis would change captures the player has already tuned, so I'd leave EQ out of the pedal and rely on the Cab IR's low and high cuts and the graphic EQ after it.

**Recommendation: none for now.**

## Importing captures from TONE3000

TONE3000 (tone3000.com) hosts community NAM captures. Asked whether the pedal could import from it, the answer is yes in principle, but it's a larger change than the items above, and not one this research should build.

What its API terms and docs say (read from tone3000.com/api/terms, tone3000.com/api and the tone-sharing guidelines, November 2026; not verified against a live key):

- **Access:** OAuth 2.0 with PKCE. A `select_tone` flow lets the user pick a tone in TONE3000's own UI and returns its id, and a `load_tone` flow fetches a known one. Each model has a `model_url` fetched with a bearer token; `.nam` is one of its formats.
- **Keys:** a publishable client id (safe in an app) and a secret key that must never ship in the plugin. Rate limit 100 requests a minute by default.
- **Terms:** "Do not bulk download, scrape, mirror, or cache the TONE3000 catalog. Only download models when a user requests them." Nothing may be bundled or preloaded, and creator names and licence fields must be kept. Independent developers are self-serve and free "provided you cross-promote TONE3000"; a commercial product needs a commercial agreement and sign-off before release. Whether this plugin counts as independent is for TONE3000 to decide.
- **Per-tone licences:** each tone has a `license` field (`t3k`, several `cc-by` variants and `cco`). The meaning of the T3K terms was not on the pages read; check each tone before a player's download is saved or shared.
- **The NAM format** itself is open and free to implement.

Options:

- **A. Keep the LOAD button.** A player downloads a capture from the site and loads the file, as now. No new code, no account, no network in the plugin. Nothing to agree with TONE3000.
- **B. A "Get from TONE3000" button** that runs the `select_tone` flow in the browser, downloads only the chosen model to the player's disk, and loads it through the existing loader. Costs: an OAuth/PKCE client, an HTTP and TLS dependency (which must be GPL-compatible), a token store, and a file-download path that runs off the audio thread. It also needs TONE3000's indie confirmation and the cross-promotion obligation before release, and the per-tone licence check on every download.
- **C. Bulk browse or a built-in catalog.** Ruled out by the terms.

**Recommendation: A now, and B only after TONE3000 confirms in writing that the plugin counts as independent.** B fits the terms if it downloads on request and keeps nothing else. It's a separate feature with its own ADR, not part of the bass changes above.

## Limits of this research

- The low-end measurements use a synthetic thin model, not a real capture, so the 150 Hz figure is a starting point. A real bass capture could behave differently.
- The input-drive test can't show saturation with untrained weights.
- CPU figures are from one machine in release mode.

## Consequences if the recommendations are taken

- A new `nam_` control for the crossover (a new parameter id, added at the end of the group), and the Clean knob stays.
- A dBu readout on the pedal's display: a display change only, no saved state.
- A load-time weight warning in the editor.
- Nothing changes for sessions saved before the crossover exists; their Clean knob still works as now.

## What was built

- **Clean-low crossover (option 4B) in place of the Clean blend.** The mono input is split by a fourth-order low-pass at the new NAM crossover control (`nam_crossover`, 80 to 200 Hz, default 150 Hz, shown as XOVER on the pedal). The lows skip the capture and are added back after it, delayed by the model's latency so they stay in step, and at the capture's level (so normalise applies to them too). The capture gets the rest. The old Clean control (`nam_blend`) is hidden and unused, so old sessions still load. Saved sessions with a Clean blend now hear the new sound: no switch back. The thin-capture test in `src/amp.rs` keeps the 40 Hz fundamental within 0.3 dB of the input.
- **dBu readout (option 1B).** The pedal's display shows "0 dBFS = X dBu in" from the capture's `input_level_dbu`, when the file gives one. It's a display change only.
- **Weight warning (option 3B).** When a model loads with more than 10,000 weights (`HEAVY_WEIGHTS` in `src/loading.rs`), the display says so in the warning colour. The threshold is a first guess from the measurements: the 8-channel, 10-layer WaveNet (about 4,900 weights) is not warned, and the 16-channel, 10-layer one (about 18,700) is. It isn't tuned on the machines players use.
- **Latency (option 2A) and TONE3000 (option A) are unchanged.** No `.nam` files were added and `src/nam/` is untouched.

The prototype's CPU, latency, resampler and loudness measurements stay in this ADR's tables. Its tests on the crossover and latency now live in the pedal's tests (`src/amp.rs`), and the prototype file is gone.
