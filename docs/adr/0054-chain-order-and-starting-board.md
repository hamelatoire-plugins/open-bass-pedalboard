---
status: accepted
---

# Chain order: keep the starting board, and don't warn on octaver order

A new session starts with the board `Comp, Oct, Drive, Filter, Chorus, Delay, Eq` (`DEFAULT_ORDER` in `src/chain.rs`). This research asks which orders bassists use, whether the order changes how the effects sound or track in the plugin's own code, what the starting board should be, and whether the editor should warn about orders that break tracking. Its answer: **keep `DEFAULT_ORDER` as it is, and don't add an editor warning for octaver order**, because the measured orders track as well as the rest. The one order that matters for loudness (compressor after drive, for headroom) is recorded as a trade-off, not a change. Nothing in the plugin is changed by this ADR. The prototypes are test-only in `src/chain_order_research.rs`.

## Sources

What players and makers recommend, as a starting point:

- Boss's bass signal-chain guide ([Katana Bass articles](https://articles.boss.info/order-of-operation-a-guide-to-bass-effects-signal-chain/)) calls the order "hotly contested" and gives a common chain: tuner, compression, wah or filter, octaves, overdrive or fuzz, noise suppressor, EQ, modulation, volume, delay, reverb, amp.
- Guitar World's [pedal-order primer with Juan Alderete](https://guitarworld.com/gear/juan-alderetes-primer-on-pedal-order) and its [bass effects feature](https://www.guitarworld.com/features/bass-effects-pedals-top-players-and-industry-heavies-reveal-their-favorite-fx-and-pedal-secrets) put time effects last and say anything that reads dynamics or pitch goes before anything that distorts (from search summaries; the pages weren't read in full).
- Player forums disagree on the two points that matter here. On the envelope filter and compressor, some find a compressor ahead of the filter gives it a steadier trigger, others find the MXR envelope filter dislikes a compressed signal ([TalkBass: envelope filter pedal order](https://www.talkbass.com/threads/envelope-filter-pedal-order.1580757/)). On octaves, a compressor ahead helps the octaver hold notes; fuzz before the octave is reported to work for some rigs ([TalkBass: pedal change order](https://www.talkbass.com/threads/thoughts-on-pedal-change-order.1381518/), [BassChat: synth bass pedal order](https://www.basschat.co.uk/topic/507998-synth-bass-pedal-order)).

The sources agree on the broad shape: dynamics and pitch-tracking first, distortion next, filters and modulation after, time effects last. They don't agree on the details, so the measurements below decide what the plugin can say.

## Method

- **Real board, real order.** Each case builds a `Board` with `set_block` and `set_order` (the same path the editor uses), with the other slots empty (the tuner in a slot is an empty slot). Mono, 48 kHz. No change to the DSP.
- **Octaver tracking.** Sub-octave only (dry 0). Input: a plucked bass note (fundamental, 2nd at 0.5, 3rd at 0.3), decaying with a 2.5 s time constant, at 0.2 amplitude, for 41.2, 55 and 82.4 Hz. Fuzz at 0.9, compressor on. The output's rising zero crossings are counted over 200 ms windows from 1 s to 3 s: median error in cents, and the share of windows within 25 cents.
- **Synth tracking.** The synth's own detected note (readout) on a 55 Hz sine, after fuzz or without it, dry 0, synth 1.
- **Compressor and drive.** A two-level note: 1 s at −34 dBFS, 1 s at −10 dBFS, 1 s at −34 dBFS, 55 Hz. Drive 0.7, compressor 4:1 at its defaults. The output's span is the loud RMS minus the soft RMS (the input's span is 23.5 dB).
- **Envelope filter.** The same two-level note. The filter's cutoff span is the log2 of its loud peak over its soft peak, read from the board's readout.

Run: `cargo test --lib chain_order_research -- --nocapture --test-threads=1`.

## Results

**Octaver tracking, plucked note, fuzz 0.9, compressor on** (median cents off the target / share within 25 cents)

| order | 41.2 Hz | 55 Hz | 82.4 Hz |
|---|---|---|---|
| Oct alone | 0.1 / 100% | 0.1 / 100% | 0.1 / 100% |
| Comp, Oct | 0.1 / 100% | 0.1 / 100% | 0.1 / 100% |
| Oct, Comp | 0.1 / 100% | 0.1 / 100% | 0.1 / 100% |
| Fuzz, Oct | 0.1 / 100% | 0.2 / 100% | 0.1 / 100% |
| Oct, Fuzz | 0.1 / 100% | 0.1 / 100% | 0.1 / 100% |

No order broke the octaver's tracking in this case. The fuzz-before-octave order (the one forums warn about) tracked as well as the octaver's own input. A harsher case (a quieter note against a loud fuzz, or a sustained note with a compressor after the octave) is not measured here and is the one to listen to.

**Synth detected note on a 55 Hz sine** (after 1 s): 55.00 Hz with no fuzz, and 55.00 Hz with fuzz before or after it. The synth tracked in all three orders.

**Compressor and drive** (output span, loud and peak in the loud part)

| order | span dB | loud dBFS | peak in loud part |
|---|---|---|---|
| Comp alone | 9.1 | −15.9 | −0.7 |
| Drive alone | 17.3 | −3.2 | +1.0 |
| Comp, Drive | 5.4 | −3.9 | **+1.3** |
| Drive, Comp | 4.3 | −13.3 | **−1.6** |

Either order cuts the span from 17 dB to about 5 dB. The difference is the peak: compressor after drive holds the output 2.9 dB lower at its peak than compressor before drive, and stays under 0 dBFS. Compressor before drive gives the drive an even level (the drive sounds the same on a soft and a loud note) but lets its peaks reach over 0 dBFS in this setting.

**Envelope filter cutoff span, two-level note** (soft peak Hz, loud peak Hz, span in octaves)

| order | soft Hz | loud Hz | span oct |
|---|---|---|---|
| Filter alone | 149 | 1283 | 3.10 |
| Comp, Filter | 447 | 1030 | 1.20 |
| Filter, Comp | 149 | 1283 | 3.10 |
| Drive, Filter | 676 | 1400 | 1.05 |
| Filter, Drive | 149 | 1283 | 3.10 |
| Comp, Drive, Filter | 1400 | 1400 | 0.00 (capped) |

Two readings. A compressor before the filter cuts the sweep from 3.1 to 1.2 octaves, so the filter responds to the level more evenly. Drive before the filter does the same (1.05). With the filter first, the drive after it doesn't change the sweep at all (3.10). The two rows at 1400 Hz are the filter's top, so the "0.00" for "Comp, Drive, Filter" is the cap, not a flat filter: the true span there is at least that, and this table can't say how much. The cap needs checking before any number from these rows is quoted.

## Options

1. **Keep `DEFAULT_ORDER` (recommended).** `Comp, Oct, Drive, Filter, Chorus, Delay, Eq`. It's the order the sources give (dynamics, octave, distortion, filter, modulation, time, EQ), and the measurements show nothing in it that breaks tracking. Its one weakness is loudness after drive, which is a trade-off, not a fault.
2. **Move the compressor after the drive.** Holds the output under 0 dBFS in the case above, at the cost of an uneven drive on soft and loud notes, and it loses the even sweep of the envelope filter it gives in front of it. Only worth it if the peak issue shows up on a real bass.
3. **Put the envelope filter before the drive.** This keeps the full 3.1-octave sweep, the order some players report for their rigs. The measurements don't show a case it gets wrong, but they show a wider sweep, not a better one.
4. **Warn in the editor on orders that break tracking.** Not recommended now. No measured order broke the octaver or the synth, so a warning would be advice without evidence. The editor could show a hint instead (for example, "compressor after drive keeps the output below 0 dB") if listening tests show the peak matters.

## Recommendation

- **Keep `DEFAULT_ORDER` unchanged.** Don't change the starting board for new sessions.
- **No tracking warning in the editor.** Revisit only if a listening test on a real bass finds a fuzz or drive order that makes the octaver or synth lose the note.
- **Record the compressor-and-drive peak trade-off** for the output headroom work (ADR 0022, auto gain), not as an order change.

## Limits

- Single notes, mono, sines and plucked harmonics. No chord, no slap, no hard attack from a pick.
- The octaver and synth were measured on clean tracking. Whether a fuzz-before-octave *sounds* worse is a listening question, not a tracking one.
- The envelope filter cutoff is capped at 1400 Hz, so its span is an underestimate when the loud note hits the cap. The filter's own range should be checked before a cap is picked.
- Forum and magazine sources are opinions from players and makers, not measurements. They set the questions; the tests answer only the ones they can.
- Modulation and time effects (chorus, delay, reverb) were not measured. Their position is the sources' consensus (last), not a measured result.
- Nothing has been heard on a real bass. The tests check that the board runs and what the numbers are, not how it sounds.

## What was built

Nothing. The recommendation was to keep the starting board and add no tracking warning, so no code changed. `src/starting_board_tests.rs` pins `DEFAULT_ORDER` so a change to the starting board fails a test. The research prototype `src/chain_order_research.rs` is deleted.

