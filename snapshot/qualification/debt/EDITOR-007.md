# EDITOR-007 — Allow overwriting when safe replacement is unavailable

**Open. Suggested milestone [M47a](../../milestones/47/47a.md).** Editor
already has save and dialog follow-up work there.

Editor refuses to save an existing file when it cannot guarantee safe
replacement and directs the user to save under a new name. The founder
wants Save to be able to overwrite the existing file even when the
filesystem cannot guarantee replacement safety. This changes the policy
for the unsupported case documented in EDITOR-006.
[Founder notes](../evidence/m45e/amd-ac-retest/notes.txt) · [Editor save error](../../payloads/editor.rs#L1293) · [EDITOR-006](EDITOR-006.md)

## Closure criteria

- Use safe replacement where supported. When the destination supports
  writing but safe replacement is unavailable, allow Save and confirmed
  Save As to overwrite the existing file. Make clear that an interrupted
  overwrite can leave a partial document and honor access controls.
- Verify shorter and longer overwrites and confirm that a successful save
  leaves exactly the intended contents and length.
- Inject a failure during the overwrite. Report the error and keep the
  complete Editor buffer marked unsaved so the user can retry or save it
  elsewhere. Verify that a failed safe replacement still preserves the
  original.
