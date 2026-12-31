# DESKTOP-027 — Use Ctrl+Z for Undo and Ctrl+X for Cut

**Resolved in the independently reviewed M40c runtime, 2026-12-05.**

Use **Ctrl+Z** for **Undo** and **Ctrl+X** for **Cut** wherever those actions
are available in a graphical editing context. Editor currently uses
Alt+Backspace for Undo and Ctrl+Z for Cut. File Manager and the shared
text-box clipboard handler also use Ctrl+Z for Cut. Paint and JSON Editor
already use Ctrl+Z for Undo.

Update the menu labels, shortcut dispatch, user documentation, and
qualification drivers together. Verify in an installed guest that Ctrl+X
cuts the focused Editor or dialog text selection and queues a move in File
Manager's file pane. Verify that Ctrl+Z undoes an edit in Editor and leaves
the clipboard alone. Check that it continues to undo in Paint and JSON Editor
and that Terminal and the recovery shell still use Ctrl+Z to suspend the
foreground job.

[Editor shortcuts](../../payloads/editor.rs#L158) ·
[File Manager shortcuts](../../payloads/file_manager.rs#L122) ·
[Shared text-box bindings](../../payloads/textbox_clipboard.rs#L18) ·
[Paint text clipboard debt](PAINT-002.md)

## Independent disposition

Editor and dialog Cut and Undo bindings, File Manager move confirmation, Paint and JSON Editor Undo, Terminal and recovery-shell job suspension, and the user guide were independently checked. R-M40c-05 tracks a separate Editor clipboard request-lifetime defect. [Second corrective review](../../MILESTONE_REVIEW.md#m40c-second-corrective-review--editor-undo-and-emoji-in-editor-and-graphical-terminal)
