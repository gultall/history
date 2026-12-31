# DESKTOP-028 — Default clipboard support (Cut, Copy, Paste) in all text boxes

**Resolved in [M47a](../../milestones/47/47a.md).** See the [independent review](../../MILESTONE_REVIEW.md) for evidence.

Every graphical text box in Gultall—whether single-line or multiline, in
applications, system dialogs, settings windows, or the future M47a shared UI
toolkit—should support standard clipboard operations (**Cut** with Ctrl+X,
**Copy** with Ctrl+C, **Paste** with Ctrl+V, and the text-box context menu
where applicable) by default.

Clipboard support should only be omitted when there is a specific, documented
reason. Password and secret-entry fields are the primary exception (and even
there, be explicit about whether Cut/Copy are blocked while Paste is allowed or
blocked). Any other text box that omits Cut, Copy, or Paste requires a crisp,
documented justification.

Audit existing graphical applications and dialogs that define custom text
fields instead of reusing the shared handler (for example, Find, Font Viewer,
JSON Editor, Appearance, Date & Time Settings, File Manager dialogs, and Menu
search), migrate them to a shared text-box clipboard path, and make clipboard
support enabled by default in the M47a toolkit's text-field controls.

Verify in an installed guest that representative text boxes across applications
and dialogs support Ctrl+X, Ctrl+C, and Ctrl+V (including UTF-8 text and
replacing an active selection), that confirmed Cut removes text only after
clipboard publication, that stale asynchronous pastes cannot mutate a
dismissed or replaced field, and that password fields do not expose secrets to
the clipboard.

[Shared text-box clipboard handler](../../payloads/textbox_clipboard.rs) ·
[Shared text-edit helpers](../../payloads/text_edit.rs) ·
[M39c clipboard design](../../docs/M39c-DESIGN.md) ·
[DESKTOP-027](DESKTOP-027.md)
