# PAINT-001 — Custom colors and Fill tool

**Resolved in [M47a](../../milestones/47/47a.md).** See the [independent review](../../MILESTONE_REVIEW.md) for evidence.

Paint offers a fixed palette and drawing tools for Brush, Eraser, Circle,
Rectangle, and Text. Users need a way to choose a custom drawing color
and fill a contiguous region with the selected color.

Verify that a custom color outside the preset palette works with drawing
tools and Fill. Fill a bounded region and verify that its boundary and
disconnected regions of the same color stay intact. Verify that Undo
reverts the fill as one edit.

[Paint manual](../../payloads/commands/definitions/paint.md)
