# DESKTOP-024 — Use consistent clipboard icons in File Manager context menus

**Resolved in [M47a](../../milestones/47/47a.md).** See the [independent review](../../MILESTONE_REVIEW.md) for evidence.

In the M39c File Manager, the file-list context menu draws artwork for
actions such as Cut and Copy. The address bar uses the shared textbox
context menu, which renders its clipboard actions as text alone.
[File menu artwork](../../payloads/file_ui/popup.rs#L22)

Use the same icon for each corresponding **Cut**, **Copy**, and **Paste**
action wherever it appears in these menus. Share the artwork so the
icons stay consistent as the file and textbox menus evolve. Preserve
readable labels and make disabled actions visually distinct.

Verify both menus with a selection and a compatible clipboard item, then
with no selection or usable clipboard item. Compare the enabled icons and
check that disabled rows retain their existing behavior.
