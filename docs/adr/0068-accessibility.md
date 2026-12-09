---
status: accepted
---

# Accessibility: make the editor usable from the keyboard, readable by contrast, and understood without colour

The editor is drawn entirely with egui's painter and `ui.interact`, so almost nothing is announced to assistive technology, and some controls cannot be reached or changed without a mouse. This research audits the editor against the keyboard, screen-reader, contrast, colour-vision and scaling needs, and lists the gaps with fixes. Nothing in the plugin is changed by this ADR. The measurements were made by a test-only prototype, since moved into `src/accessibility.rs` and the editor's tests; the script that produced the first table is outside the repo.

## Method

- **Code audit.** Every `ui.interact`, `Sense`, `on_hover_text`, `key_pressed` and `FontId` in `src/editor.rs` was read. No `widget_info`, `labelled_by`, `accesskit` or `enable_accesskit` call exists in the editor.
- **Upstream reading.** The egui 0.37 source, the egui-baseview 0.9 window code and the nice-plug-egui 0.6 editor (nice-plug `93940e8`) were read to see what reaches the OS.
- **Contrast.** WCAG 2.x relative luminance and contrast ratio, computed from the RGB constants in `editor.rs`. Normal text needs 4.5:1; the largest text in the editor (19 pt, the title) would need 3:1 as large text, but every other label is smaller.
- **Colour vision.** The 21 pedal colours were run through the Machado, Oliveira and Fernandes (2009) matrices at severity 1.0 for protanopia, deuteranopia and tritanopia, then compared by CIE76 ΔE in Lab. CIE76 is cruder than CIEDE2000, so the numbers are a guide; a follow-up should recheck the close pairs with CIEDE2000.

## Findings

### Keyboard

- **Focus reaches the widgets.** egui-baseview forwards Tab, the arrow keys, Space and Enter to egui (`translate.rs`). Every `Sense::click()` and `Sense::click_and_drag()` widget is focusable (`sense.rs`).
- **Space and Enter click a focused widget.** `egui` `context.rs:1761` fires `clicked()` for Space or Enter on a focused widget. So the footswitches and the preset and tab buttons can be used from the keyboard once they have focus.
- **Knobs and faders have no keyboard path.** They respond only to drag, Shift-drag and double-click. Arrow keys, Page Up and Page Down do nothing, so a keyboard user cannot change a value.
- **No visible focus.** The painter-drawn pedals, knobs and footswitches never draw the focus state. A keyboard user cannot see where focus is.
- **Tab order is the paint order.** egui orders focus by when widgets are created, which is the pedal order from the paint loop. This is acceptable for the chain, but it has not been checked on a split board, where pages change what is drawn.
- **Escape closes the effect picker** and nothing else. Only the picker handles Escape.

### Screen readers

- **AccessKit is off.** `Context::enable_accesskit()` is never called by the editor, nice-plug-egui or egui-baseview, so egui builds no tree (`context.rs:3197` builds one only when enabled).
- **Nothing reaches the OS even if it were on.** egui-baseview never reads `platform_output.accesskit_update`. The window code handles commands, cursor icons and clipboard only.
- **baseview has no adapter.** The `accesskit_winit` and `accesskit_windows` crates in the registry belong to egui-winit. A host gives the plugin a child window (a baseview HWND on Windows, an NSView on macOS, an X11 window on Linux), and no accessibility adapter is attached to any of them.
- **Labels exist only as hover text.** `on_hover_text` gives the tooltip, but egui does not expose it as an accessible name without the tree above.

Conclusion for hosts: a plugin window is opaque to a screen reader in every host and every OS today. This is an upstream-style gap that we would have to close ourselves.

### Contrast

Measured with the RGB constants in `editor.rs`:

| Pair | Ratio | Verdict |
|---|---|---|
| LABEL (150,156,168) on BOARD | 6.37 | pass |
| LABEL on BODY | 5.49 | pass |
| LABEL on SCREEN | 7.09 | pass |
| LABEL on gray 50 (utility buttons) | 4.65 | pass, barely |
| DIM gray 90 on BOARD | 2.55 | **fail** |
| DIM gray 90 on BODY | 2.19 | **fail** |
| DIM gray 90 on SCREEN | 2.84 | **fail** |
| TEXT gray 232 on BODY | 12.34 | pass |
| Black on each lit pedal colour (21) | 5.3 to 17.5 | pass |
| ON label mix(colour, white, 0.5) on the lit body (21) | 5.4 to 5.7 | pass |
| Off LED gray 45 on BODY | 1.10 | **fail** (1.4.11, 3:1 for a state) |
| Off badge gray 60 on BOARD | 1.59 | **fail** (1.4.11) |

The DIM failures carry the most text: the OFF footswitch label, slot place names ("PATH A + B", the `SLOT n` headers), the knob captions on the display screens and the meter dB scale. Several labels are 8 to 10 pt, so the failure is at the size people read the least easily.

### Colour alone

- **On and off are not colour alone in the pedal footer.** Each pedal's footswitch prints `ON` or `OFF`, the gate prints `OPEN` or `CLOSED`, and the path switch prints `A` or `B`. This part passes.
- **The pedal body and the LED do rely on colour.** The OFF body is `mix(BODY, colour, 0.07)` and the ON body `mix(BODY, colour, 0.30)`, which differ by little, and the LED is lit colour against gray 45. A user who cannot see the colour difference must read the text label.
- **Pedal colours collide under colour-vision deficiency.** The normal-vision closest pair is FUZZ and NAM (ΔE 7.9). Under deuteranopia, FUZZ and NAM fall to ΔE 1.0. Under protanopia, FUZZ and NAM fall to 4.1, OCT and FLANGER to 5.4, and GATE and PHASER to 5.9. Under tritanopia, CHORUS and TREMOLO fall to 4.5. There are 8 pairs under 10 for deuteranopes and 5 for protanopes, against 1 for normal vision.

### Size and scaling

- **Fixed point sizes.** Fonts are `FontId::proportional` at 8, 9, 9.5, 10, 11, 12, 13, 19 and 22 pt. The smallest, 8 pt, is the gain-reduction ladder tick; most labels are 9 to 11 pt. Text does not change with the window size.
- **Window.** The editor opens at 1120 × 700 and is resizable down to 900 × 600 (`editor.rs:77`, `:88`). The layout is not checked here at that size; the code says it is, but this research did not run the editor, so that check is still open.
- **Zoom.** nice-plug-egui stores a zoom factor (`editor.rs:139`, `:168`, `with_zoom_factor`), so a host zoom scales egui's pixels-per-point. Text and layout scale with it; nothing overrides it. The zoom path has not been tested in a host.

## Options

**Keyboard**

1. *Arrow keys and focus ring on every control.* Give each knob, fader and footswitch a focus state (a 2 px outline in LABEL when `response.has_focus()`), and let the arrows and Page Up/Down step a focused knob by one percent, with Shift for a tenth. Cost: about 60 lines in `knob`, `slider` and `pedal`, no new dependency. Risk: keys may clash with a host's shortcuts; egui consumes the key only while the widget has focus.
2. *Leave keyboard control to the host's automation lanes.* Cheaper, but no keyboard user can play with the board.

**Screen readers**

1. *Enable AccessKit and bridge it per OS.* Call `enable_accesskit()` on the editor context, read `platform_output.accesskit_update` in our own copy of the egui-baseview window code, and push it through `accesskit_windows` (Windows), `accesskit_macos` (macOS) and `accesskit_unix` (Linux) to the host's child window. Cost: a vendored change to egui-baseview (GPL-compatible, MIT or Apache), platform code per OS, and testing in each host. This is the only route to a real screen reader.
2. *Label the controls with `widget_info`.* egui calls `widget_info` to fill a node even without a bridge, but nothing outside the process reads it, so this helps only once option 1 exists.
3. *Accept no screen-reader support, and document it.* The honest default today.

**Contrast**

1. *Lift DIM to grey 141.* The smallest neutral grey that passes 4.5:1 on all four panels; the test `the_smallest_dim_grey_that_passes_aa_is_141` checks it. One constant in `editor.rs`, and the OFF state still reads as quieter than ON.
2. *Lift DIM to grey 177 (7:1 AAA).* Also passes, but the OFF label then looks almost like LABEL, which blurs the ON/OFF difference.
3. *Keep DIM and make the OFF label a tinted LABEL.* Keeps the hierarchy, but needs a per-pedal colour check.

For the non-text marks (off LED gray 45, off badge gray 60), raise the off LED to about gray 110 (about 3:1 on BODY) and the off badge to gray 100 or more. Each is one constant.

**Colour vision**

1. *Move the close pairs apart by hue or lightness.* FUZZ and NAM are the worst pair: shift NAM toward a brown-orange with lower lightness (for example, (200, 110, 40)), then recheck under all three simulations. Changing a pedal colour is a visible change and a session-level choice, so it needs the user's sign-off.
2. *Add a pattern, not just a colour.* A stripe or a glyph in each pedal's badge would separate any pair, but it is more painting.

**Text size and scaling**

1. *Raise the 8 and 9 pt labels to at least 10 pt* where space allows, and test the 900 × 600 minimum with the larger text. The fixed layout may not fit, so this needs a screenshot check at minimum size, which this research did not do.
2. *Add a user text-scale setting.* A multiplier stored with the editor state, like zoom. It is a new saved preference, so it needs the same care as the saved identities in AGENTS.md.

## Recommendation

1. **Now, no bridge needed:** lift DIM to grey 141, lift the off LED and badge to meet 3:1, and add a focus ring plus arrow-key stepping to knobs and faders. These are small constant and input changes in `editor.rs`, none change a saved identity or the sound, and they cover most of the contrast and keyboard gaps.
2. **Next:** move FUZZ and NAM apart, after a user decision on the colour, and recheck the close pairs with CIEDE2000.
3. **Later, as its own ADR:** screen-reader support through AccessKit. It needs a per-OS bridge into the host's child window, which is the largest piece of work and cannot be verified without each host and each screen reader.
4. **Check before any of this ships:** run the editor at 900 × 600 and at a host zoom above 100%, with a screenshot in the pull request.

## What was built

- **Contrast.** `DIM` is grey 141 (was 90), the smallest neutral grey that passes 4.5:1 on all four panels. The off status light and the off badge are grey 116, at 3:1 or more against their panel (the smallest grey that does it on the body). Dimmed screens (`mix(colour, DIM, 0.75)`) get the lighter grey too.
- **Focus.** Knobs, sliders and footswitches draw a focus ring when they have keyboard focus (`focus_ring`, slider cap outline).
- **Arrow keys.** A focused knob or slider steps by 1% on an arrow key, 10% on Page Up or Down, and a tenth as far with Shift (`accessibility::key_step`). Space and Enter already click a focused footswitch.
- **Labels.** Each knob, slider and footswitch gives egui a `WidgetInfo` with its name and state (`"<pedal> footswitch, on"`). The names come from the pedal and parameter data, so a new pedal gets one without a new label table. As the ADR says, nothing reaches the OS yet: the labels wait for the AccessKit bridge.
- **Tests.** The prototype's contrast and colour-vision tests moved to `src/accessibility.rs` (arithmetic) and the editor's tests (real palette constants). The prototype is deleted.

Not built: the AccessKit bridge (a later ADR), the FUZZ and NAM colour change (needs the user's choice of colour), and a text-size setting. The host zoom path is not tested.

## Open checks

- The editor was not run; the 900 × 600 layout and host zoom are unverified.
- The contrast figures use the palette constants, not the pixels on screen. Alpha and gamma_multiply at draw time can change them slightly.
- CIE76 was used for colour difference. CIEDE2000 should confirm the close pairs before a colour is changed.
- No screen reader was tested. The finding that the window exposes nothing is from the source, not from a running Narrator, VoiceOver or Orca session.
