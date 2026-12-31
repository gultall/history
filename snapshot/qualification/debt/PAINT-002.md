# PAINT-002 — Cut, Copy, and Paste in Paint text drafts

**Resolved in the independently reviewed M40c runtime, 2026-12-05.**

1. Copy a multiline UTF-8 sample in Editor.
2. In Paint, choose the Text tool, click the canvas, and type a short label.
3. With the draft still active, try to select part of the label, copy or cut it,
   and paste the Editor sample at the caret or over the selection.

**Reported behavior.** Cut, Copy, and Paste appear unavailable in the active
text draft. Source inspection shows that Paint suppresses application menu
shortcuts while a form owns keyboard input. The text draft tracks a caret and
has no selection or text clipboard handler. The canvas already supports
rectangular image Copy and Paste that opens a new image or text draft. Paint's
Open and Save dialogs use the shared file picker. The report has yet to be
reproduced in an installed guest.

**Expected behavior.** Route clipboard commands to the focused text draft.
Copy publishes the selected UTF-8, Cut removes it after the clipboard confirms
publication, and Paste inserts text at the caret or replaces the selection.
Verify transfers in both directions with Editor, including multiline text and
multibyte characters. Verify that a delayed paste cannot change a draft after
it is canceled or replaced, and that canceling the draft leaves the canvas and
its Undo intact. With the canvas focused, verify that image Copy and Paste
still work.

[Paint input and clipboard handling](../../payloads/paint.rs#L826) ·
[M39c clipboard design](../../docs/M39c-DESIGN.md)

## Independent disposition

Paint and Editor exchanged exact multiline UTF-8. The confirmed Cut, canceled Paste across draft replacement, pre-dispatch target change, image transfer and canvas Undo checks passed on the reviewed runtime. [Second corrective review](../../MILESTONE_REVIEW.md#m40c-second-corrective-review--editor-undo-and-emoji-in-editor-and-graphical-terminal)
