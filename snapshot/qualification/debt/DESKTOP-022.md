# DESKTOP-022 — Append a glyph to the Font Viewer sample on double-click

**Resolved in [M47a](../../milestones/47/47a.md).** See the [independent review](../../MILESTONE_REVIEW.md) for evidence.

## Current behavior

In Font Viewer, a click in the glyph grid selects the cell. The click
handler has no double-click action that edits the sample. [Glyph selection](../../payloads/font_viewer.rs#L495)

## Expected behavior

Double-clicking a mapped glyph appends its Unicode character once to the
end of the editable sample text and refreshes the preview. A single click
still selects the glyph. Existing sample text is preserved, including
when the sample has a selection. Missing glyphs and invalid Unicode
scalars leave the sample intact.

Verify with a mapped non-ASCII glyph and a nonempty sample. Check that a
single click and clicks on two different glyphs leave the sample intact,
and that a double-click appends the exact character once.
