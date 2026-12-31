# DESKTOP-044 — File artwork and image previews in File Manager

**Resolved in [M47e](../../milestones/47/47e.md).** See the
[independent review](../../MILESTONE_REVIEW.md) for guest and host evidence.

Extend File Manager artwork beyond programs and folders. Give common
file types recognizable icons and use image previews where appropriate.

## Closure criteria

- Show a thumbnail for a readable PNG and a PDF icon for a PDF. Check
  both List and Icons alongside existing program and folder artwork.
- Load previews asynchronously with bounded reads and decoding. Respect
  access checks and fall back to ordinary file artwork for unsupported,
  unreadable, malformed or oversized inputs.
- Verify that replacing a file, changing folders or switching tabs during
  loading never displays another item's preview. Opening a folder must
  not execute the files it contains.
