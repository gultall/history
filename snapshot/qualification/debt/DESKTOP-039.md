# DESKTOP-039 — Free icon layout in File Manager

**Resolved in [M47d](../../milestones/47/47d.md).** See the
[final independent review](../../MILESTONE_REVIEW.md) for evidence.

Keep the current [File Manager](../../payloads/file_manager.rs)
list view and offer a Windows 95-style icon view where users can arrange
items freely, as on the [desktop](../../payloads/desktop_shell/icons.rs).

## Closure criteria

- Let users switch between List and Icons in the same folder. Show the
  same files, folders and [hidden-file preference](DESKTOP-036.md) in both.
- In icon view, drag icons to chosen positions within the folder. Verify
  that rearranging icons on empty space changes only their layout and
  leaves file names, contents and parent directories unchanged.
- Verify selection, keyboard navigation, double-click opening and context
  menus in both views. Resize the window and check that all items remain
  reachable, including those outside the visible area.
