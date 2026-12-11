# Editor review before 0.7

The standalone on `next-0.7`, at the default size (1120 x 700) and the minimum (900 x 600), with the default board, a board of the four new pedals, and a split board. Ranked by impact. "Fixed" means fixed on this branch; the bigger changes are proposed in ADR 0074 and ADR 0075.

| # | Finding | Where | Status |
|---|---|---|---|
| 1 | At 900 x 600 every pedal display was 11 pixels high (compressor, octaver, filter, chorus and delay readouts drawn on top of each other); on a split board's page the displays had negative height and footer switches sat on the knobs' values. The scene bar took the 30 pixels the layout of ADR 0024 counted on. | `before-minimum-size.png`, `before-minimum-split-main.png` | Fixed: compact pedals under 280 pixels, smaller margins. `after-minimum-size.png`, `after-minimum-split-main.png` |
| 2 | The DI preamp's seven knobs share one row: labels and values run into each other at every size, and its two footer switches overlapped. | `before-minimum-di-preamp.png`, `before-default-new-pedals.png` | Fixed: level, blend, drive on top; the tone bands and the three switches in the display, as on the Amp Drive. `after-default-new-pedals.png`, `after-minimum-new-pedals.png` |
| 3 | The MIDI window's 24 targets ran off the bottom of the window, so the expression pedal (target, heel, toe, curve, invert) couldn't be reached. | `before-midi-window.png` | Fixed: the targets scroll. Discoverability of Learn: ADR 0075 |
| 4 | At 900 pixels the update menu covered RESET and the header's pedal lights. | `before-minimum-size.png` | Fixed: RESET at the end of the scene bar; lights only where they fit |
| 5 | The A/B compare buttons have no label and use the same letters and style as the split board's paths A and B. | `before-default.png` | Labelled COMPARE. Renaming them: ADR 0074 |
| 6 | Output column: MONO LOW wrapped onto two lines over SMALL SPK, and the off switches (gray 40 on the column's gray 38) didn't read as buttons. | `before-output-column.png` | Fixed: the four listening tools fold into one TOOLS button that opens a menu with each tool's description; it lights with a count whenever a tool is on. AUTO stays in the column. `after-output-tools.png`, `after-output-tools-open.png` |
| 7 | Multiband has the Split's colour, and the DI preamp is a shade from the pitch shifter's; the picker and the overview tell pedals apart by colour. The colour tests skipped the four 0.7 pedals. | picker | Fixed: new colours; tests cover every pedal and check no two are closer than 14 delta E (but Fuzz and NAM, ADR 0068) |
| 8 | The multiband's readout ("REDUCTION LOW 0.0 HIGH 0.0 dB") ran into its caption in a narrow pedal, over an empty display. | `before-default-new-pedals.png` | Fixed: a bar per band |
| 9 | "New version" looked exactly like the idle "Updates" menu. | code | Fixed: lit when a release is out |
| 10 | The "PATH A + B" label under a split board's main row was half under the pedals' shadows. | `before-minimum-split-main.png` | Fixed: drawn above the pedals |
| 11 | On a split board's page at 900 x 600 the Amp Drive's and DI's tone knobs still spill below their 27-pixel display. | `after-minimum-split-main.png` | ADR 0074 (one strip for overview and tabs; tiers by height) |
| 12 | MIDI and Updates take 182 pixels of the header for things set up once. | header | ADR 0074 (one settings menu) |
| 13 | A single pedal on a path page stretches to the full width (660 pixels at 900 x 600), with a mostly empty display. | path page | Not changed; worth a maximum width |

Not checked here: a screen reader (ADR 0068 found the window opaque to them), the update notice with a real release (the check is off by default and needs the network), and MIDI with a controller. The tests only cover processing; everything above was checked by looking at the standalone.

Local builds show `v0.1.0` in the header, since the build workflow stamps the version in CI ("Set the version"); not a bug.
