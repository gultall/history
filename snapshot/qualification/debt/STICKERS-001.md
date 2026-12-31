# STICKERS-001 — Copy sticker PNGs to the desktop clipboard

**Resolved in [M47a](../../milestones/47/47a.md).** See the [independent review](../../MILESTONE_REVIEW.md) for evidence.

Selecting a sticker in Stickers and pressing Ctrl+C stores a copy inside the
app for Ctrl+V. The copied sticker is unavailable to other apps because the
copy action leaves the desktop clipboard untouched.
[Stickers copy and paste](../../payloads/stickers.rs#L281)

## Closure criteria

- Select a sticker on the page and press Ctrl+C. Verify that Clipboard Viewer
  shows a valid `image/png` payload for the selected sticker with its
  transparency intact, and that an app accepting PNG clipboard data can paste
  it. Verify the Edit menu's Copy action produces the same result.
- In Stickers, press Ctrl+V after copying and verify that it still creates an
  independently editable sticker object that retains its size, flip, and
  color where applicable.
