# EDITOR-006 — Safe document saves in Editor

**Resolved in [M45d](../../milestones/45/45d.md).** Independent KVM tests verified shorter and longer replacement, full and late failures on Save and confirmed overwrite, ACLs, aliases, denied writes and complete draft recovery to ramfs. See the [independent review](../../MILESTONE_REVIEW.md).

## Original issue

Identified by [source review](../../GAPS.md#1-protecting-unsaved-edits--partial).

[Save and Save As](../../payloads/editor.rs#L631) use a [save loop](../../payloads/editor_buffer.rs#L255)
that writes directly into the destination before truncating it to the final
length. If a later write fails, the file can contain a new prefix and an
old suffix. Editor retains the draft, but the previous document may be lost.

## Closure criteria

- On a nearly full volume, open a known file, change its first paragraph
  and append enough text to exhaust the remaining space. Exercise both
  Save and a confirmed Save As overwrite. Also test a late I/O failure.
- After each failed replacement, reopen the destination independently.
  Verify the original bytes, length, ownership and ACLs are unchanged.
  Show the error, keep the draft editable and marked unsaved, and verify
  Save As to another volume preserves the complete draft.
- Verify successful replacement with both shorter and longer documents.
  Preserve access controls, honor denied writes and clean up temporary
  files. Check hard-linked destinations and document how aliases behave.
- Where safe replacement is unavailable, leave the existing file intact
  and offer Save As to a new path.

[JSON Editor](../../payloads/json_editor/save.rs) provides a native staged
replacement example. Detecting conflicting edits from another window is
a separate issue.
