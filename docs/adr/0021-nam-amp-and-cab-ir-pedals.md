---
status: accepted (built)
---

# A NAM amp pedal and a cabinet IR pedal

Two more effects for the slots: **NAM Amp** plays a Neural Amp Modeler capture (.nam) of a bass amp or preamp, and **Cab IR** plays a speaker cabinet from an impulse response (.wav). Together they're the bass player's amp-and-cab DI chain, and either works alone.

## Reused, not rewritten

Both come from Open NAM Player, which already runs NAM networks in Rust and convolves cabinets with zero latency:

- `src/nam/`, `src/resample.rs`, `src/convolver.rs`, `src/ir.rs` and `src/engine.rs` are copied unchanged (its ADRs 0003, 0004, 0006 and 0008; the convolver and IR reading come from Open IR Loader through it). A fix to them goes to Open NAM Player too. The network code follows NeuralAmpModelerCore, so the README keeps NAM Core's MIT notice.
- `src/loading.rs` is its loader, adapted: files are read, parsed, resampled and prewarmed on nice-plug's background thread (or the host's thread in `activate()`), and each finished engine is handed to the audio thread through a lock-free `Mailbox`. A new engine crossfades with the old one for 30 ms; the old one goes back to be freed, so the audio thread never allocates or frees (`nam_and_cab_never_allocate_even_while_swapping_engines`).
- The file paths are saved with the session in the `nam-path` and `ir-path` persisted fields. A file that fails to load keeps the current one playing and shows why on the pedal.

## The pedals

- **NAM Amp:** Input (how hard the capture is driven), Output, **Clean** (dry bass under the capture, a DI beside the amp), and NORM/RAW: NORM brings every capture to the same loudness from its file's metadata. The model is mono: it plays the channels' average.
- **Cab IR:** **Mix** (the cabinet against the direct bass, the classic DI blend that keeps the low end tight), Low cut (20–200 Hz), High cut (2–16 kHz) and Level. A stereo IR plays each channel; a mono one plays their average, blended into each channel against that channel's own dry signal.
- Both have arrows to step through the other files in the same folder, and a LOAD button with the system's file dialog.

## Chunks

A NAM network is much faster on a block of samples than one at a time, so the board now runs in chunks of 64 samples (NAM's block size). Every other pedal still runs a sample at a time within the chunk, so they sound exactly as before (`chunks_sound_the_same_as_one_sample_at_a_time`). A change of board is made at the end of a chunk, so its fade through silence can be up to a chunk (1.3 ms) longer.

## Latency: the one exception to ADR 0003

A capture trained at another sample rate than the session's is resampled, and that adds a few samples of delay (Open NAM Player's ADR 0004). Then, and only then:

- The plugin reports that delay to the host whenever the NAM pedal is on the board, so the host lines the track up (`a_resampled_model_reports_latency_and_keeps_it_when_switched_off`).
- With the footswitch off, the pedal still delays the bass by the same amount, so the board's timing doesn't change with the footswitch.
- On a split board (ADR 0019), the path without the NAM pedal is delayed to match before the paths merge, so they stay in line (`the_path_without_the_nam_pedal_waits_for_it`).

At the capture's own rate (most captures are 48 kHz) there's no delay at all.

## Considered Options

- **Running the board a sample at a time and the network one sample at a time:** simpler, but the network's per-sample cost would make a bass capture several times as expensive.
- **Writing a smaller NAM player for the board:** the family's player already matches NAM Core on real captures; copying it keeps one implementation.

## Consequences

- New parameter groups `nam_` and `cab_`, the persisted `nam-path` and `ir-path`, and `Pedal` numbers 19 (NAM) and 20 (Cab). All are saved in sessions.
- Presets (ADR 0020) save the pedals' knobs but not their files: a preset file is plain numbers, and a path from one machine rarely exists on another. Loading a preset keeps the loaded capture and IR.
- New dependencies, as in Open NAM Player: `hound` (WAV reading) and `rfd` (file dialogs), both MIT or Apache-2.0.
