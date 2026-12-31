# DESKTOP-002 · Terminal and Editor vertical scrolling

**Status** — Resolved by independent M21 review.

Editor must scroll through documents longer than its viewport. Terminal must
retain output scrolled offscreen and let the user move from the live screen
back through that output and forward to the live screen again. Terminal
currently displays the newest rows and has no scrollback. [Terminal implementation](../../docs/M19c-IMPLEMENTATION.md#cell-geometry-and-resources)

Both apps must have a vertical scrollbar. Use Windows 2000 as the interaction
reference. The arrow buttons move one line, clicking the track above or
below the thumb pages in that direction, and dragging the thumb moves
through the available range. The thumb shows the current position and
relative viewport size. Keep the scrollbar legible and visually consistent
with the approved dark chrome and bevels. [Interaction reference](../../gui_mockups/GUI-DESIGN.md) · [Approved dark mock](../../gui_mockups/00-dark-style-reference.png)

Vertical two-finger swipes on the built-in trackpad must scroll in both
directions in Editor and Terminal. The scrollbar must reflect the new
position. Preserve single-finger pointing and clicking.

Before M21 acceptance, use a long document and a Terminal session with more
than one screen of output. Verify arrow, track and thumb scrolling in both
directions, including both ends and a return to the live Terminal screen.
On the designated ThinkPad, verify that swiping up and down scrolls each
app and moves its thumb.

## Independent M21 disposition

One- and four-CPU desktop runs exercised both arrows, page clicks and thumb drags to both ends, wheel input, older Terminal output and return to live, and scrolling a long Editor document. The founder confirmed two-finger scrolling in both directions and thumb movement in both applications on the designated M21 ThinkPad candidate. The physical click-drag handoff was separately confirmed on the corrected USB image.
