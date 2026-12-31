# DESKTOP-033 — File Manager deletes only one item from a multi-selection

**Resolved in [M47a](../../milestones/47/47a.md).** See the [independent review](../../MILESTONE_REVIEW.md) for evidence.

Reported by the founder during M45c ThinkPad qualification.

With several entries selected in File Manager, the founder right-clicked
and chose **Delete**. Only one entry was deleted. Removing the rest required
repeating the action for each entry.

Source inspection confirms that [Delete](../../payloads/file_manager.rs#L1374)
passes a single path and kind to the prompt. The [confirmation](../../payloads/file_manager/dialogs.rs#L1479)
refers to one item and the [worker](../../payloads/file_manager/work.rs#L105)
receives one path. The clipboard actions already collect multiple paths.
This report concerns permanent Delete. Move to Trash is a separate action.

## Closure criteria

- Select several nonadjacent entries in a writable folder, leaving at least
  one unselected. Right-click a selected entry and choose Delete. Preserve
  the selection and show one confirmation covering the full selection,
  including the item count and a warning about folder contents when relevant.
- Cancel and verify all entries remain. Repeat and confirm. Verify all
  selected entries disappear and unselected entries remain after refresh.
- Verify ordinary single-item deletion still works. If part of a selection
  cannot be deleted, report the failure and show the actual remaining entries.
