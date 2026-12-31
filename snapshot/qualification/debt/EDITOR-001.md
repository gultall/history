# EDITOR-001 — Configurable tab width

**Closed in independent M36b review. Both the M28e and M36b gates are satisfied.**

Before M28e, Editor displayed each literal tab in one cell. The M28e production
guest displayed four-column stops by default, honored machine and personal
settings, and restored inheritance after pin removal. Offline readback confirmed
that saving preserved literal tabs. The remaining UI work is due at M36b. [Editor source](../../payloads/editor.rs)

- **M28e** uses Editor's tab width as a real consumer of layered settings.
  Verify that a new profile uses four columns, that a machine override takes
  effect, that a personal override wins, and that removing the personal override
  restores the inherited width. Open a document with tabs and check that the
  visible alignment changes with the effective setting. [M28e](../../milestones/28/28e.md)
- **M36b** exposes tab width as an editable setting inside Editor. Verify that
  the user can change it, reopen Editor with the preference retained, and restore
  the inherited width. Check that caret placement and click positioning agree
  with the visible tab stops and that saving still preserves the tab bytes.
  [M36b](../../milestones/36/36b.md)

The M36b candidate implements Settings → Tab Width. The installed KVM
demonstration changed the width from four to eight columns, reopened the
document at eight, inserted at the drawn tab stop, restored inheritance and
read back the saved literal tab. The independent production KVM run repeated all of these checks and read back the exact bytes A, tab, c, b. The four-column default, persistence, inheritance and caret criteria passed.
