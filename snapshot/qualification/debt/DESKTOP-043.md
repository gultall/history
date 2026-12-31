# DESKTOP-043 — File Manager folders first

**Resolved in [M47e](../../milestones/47/47e.md).** See the
[independent review](../../MILESTONE_REVIEW.md) for guest and host evidence.

File Manager currently always groups directories before files. Add a
per-account **Show folders first** checkbox to File Manager Settings,
enabled by default.

## Closure criteria

- With the option on, show folders first and apply the selected
  [sort order](DESKTOP-045.md) within each group.
- With it off, sort folders and files together. Check both directions
  with interleaved names and verify the choice survives a new sign-in.
- Check List and automatic Icons layout in multiple tabs. Preserve
  selection by item and keep manually placed icons in place.
