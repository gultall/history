# DESKTOP-041 — Confirm permanent deletion once when Trash is unavailable

**Open. Suggested milestone [M47a](../../milestones/47/47a.md).** It
already covers File Manager deletion and cancellation through DESKTOP-033.

When moving an item to Trash fails because the volume lacks Trash support,
File Manager asks whether to proceed with permanent deletion. Accepting
that prompt opens a second confirmation for the same action. Use one
confirmation that explains the deletion is permanent and identifies the
target or selection.
[Founder notes](../evidence/m45e/amd-ac-retest/notes.txt) · [Trash fallback](../../payloads/file_manager.rs#L2205) · [DESKTOP-033](DESKTOP-033.md)

## Closure criteria

- On a writable volume without Trash, confirm that accepting the permanent
  deletion warning removes only the intended items without a second prompt.
- Cancel that same warning and verify that all selected items remain.
  Exercise a single item and a multi-selection, including a folder.
- Verify that normal Move to Trash still works on a volume that supports
  it, and that deletion errors remain visible.
