---
status: proposed
---
# The editor's header and pedal layout after 0.7

The 0.7 features were built on parallel branches and each added a piece to the editor: the scene bar and the A/B compare (ADR 0061, ADR 0066), the MIDI button (ADR 0059), the update menu (ADR 0051), four switches in the Output column (ADR 0064, ADR 0065) and four pedals. Looked at as a whole on `next-0.7`, before the release, the editor had three problems that its parts didn't show on their own. The small fixes for them are built on the review branch (`docs/screenshots/v0-7-review/`). This ADR records what they don't fix, and proposes the next step for each.

## What the review found

- **The board lost its height to the scene bar.** The header, the scene bar and their gaps take 66 pixels. At 900 x 600 that left each row of pedals 231 pixels, and a pedal's fixed parts (name 34, knob row 86, footer 42, footswitch 58) take 220, so every display was 11 pixels high. On a split board's pages (ADR 0024) the rows were 199 pixels and the displays had a negative height: the Split's X-OVER switch sat on top of its crossover value. ADR 0024 already said a pedal needs about 245 pixels.
- **The header ran out of width.** At 900 pixels the title, the preset menu, MIDI and Updates reach 780 pixels, and RESET, the seven lights and the count need about 250 more, so the update menu covered RESET and the lights.
- **Two things share the letters A and B.** The split board's paths (ADR 0019, ADR 0024) and the compare states (ADR 0066) are both "A" and "B", in the same header area, with the same button style.

## Built on the review branch (small fixes)

- Rows under 280 pixels use a compact pedal: a tighter knob row (knobs up to 28 pixels), the display from 98 pixels down, the footer and a smaller footswitch in the bottom 86. With slightly smaller margins, a display is about 56 pixels at 900 x 600 and 27 on a split board's page (it was 11 and less than nothing), and 70 at the default size (it was 61).
- RESET moved to the right end of the scene bar; the header's lights only show when they fit.
- The compare buttons are labelled COMPARE.

## Proposed

### 1. One settings menu for MIDI and Updates

MIDI and expression (ADR 0059, ADR 0060) and the update check (ADR 0051) are set up once, not played. They take 182 pixels of the header beside the preset menu, which is played. Put both in one **settings menu** (a gear, 30 pixels) at the right of the header: "MIDI and expression…" opens the existing window, and the update setting and notice move into the menu. A new version still lights the gear, as the update menu now lights its text. That frees about 150 pixels, enough for the seven lights at 900 pixels.

*Against:* MIDI Learn is one click further away. See ADR 0075 for learning from the pedal itself, which would make the window a place to review mappings rather than the only way in.

### 2. Rename the compare states

Show the compare states as **1st** and **2nd**, or as a single toggle "COMPARE: A ⇄ B" drawn as one control with a sliding highlight, so it doesn't look like two more path buttons. ADR 0066 calls them A and B, and the code (`src/ab.rs`, `Slot::A`, `Slot::B`) can keep those names; only the labels change. Nothing about the states is saved (ADR 0066), so no saved identity is touched.

### 3. Pedal displays that scale (ADR 0024's follow-up)

The compact pedal gives a split board's page at 900 x 600 a 27-pixel display. That holds a caption and a readout, but not the Amp Drive's and the DI preamp's tone knobs, which sit in their displays and spill into the footer room under them (harmless today, since neither has a footer switch, but cramped). Two options:

- **A. Tiers by height.** Below about 40 pixels of display, a pedal draws its display as one line (caption and value) and moves the tone knobs into the top row with short labels, as the narrow pedals already do with their knob labels (ADR 0014).
- **B. One strip for the overview and the tabs.** The overview strip (30 pixels) and the page tabs (20) with their gaps take 58 pixels of a split board. The tiles already say which page each pedal is on; grouping them by page under a MAIN, PATH A or PATH B heading, with the group on show highlighted, makes the tabs redundant and gives each of a page's two rows about 12 pixels back. A page with four pedals or fewer already has one row of full height (`pages::rows_of`), so this matters for MAIN, which often has five or more.

**Recommendation: B first**, since it helps every pedal on a split board's main page; then A for the two tone-stack pedals.

## Consequences

- None of this changes the sound, a saved identity or a parameter. The page (`board-page`), the order and the widths are saved as before.
- The screenshots in `docs/screenshots/v0-7-review/` are the before and after of the built part.
