# DESKTOP-021 — Managed window titles lose non-ASCII characters

**Resolved in standalone correction DESKTOP-021.** Independent installed-guest review verified UTF-8 initial titles and updates, title bar, taskbar and switcher clipping, and pixel-identical partial repaint of a combining accent. [Corrective review](../../MILESTONE_REVIEW.md#desktop-021-corrective-review--utf-8-managed-window-titles)

## Reproduction

Open a UTF-8 text file with a Greek basename such as `ααααα` in Editor.
The reported screenshot shows `????? — Editor` in the title bar and the
Greek basename correctly in the document status line. The screenshot
shows the effect in Editor. Other applications have not been checked
in the running OS.

## Cause and scope

Editor substitutes `?` for each character outside printable ASCII and the
em dash when building the title. The compositor uses the shared
`Title::new` validator for managed window titles and title updates. It
accepts that same character set and rejects other Unicode scalars, so
the restriction applies to managed titles across applications. The title
bar, taskbar, and window switcher display the admitted title. Chrome
currently warms glyphs only for the existing character set.
[Editor title construction](../../payloads/editor.rs#L952) ·
[Shared title validation](../../payloads/desktop_geometry.rs#L90) ·
[Chrome font cache](../../payloads/compositor/paint.rs#L67)

## Expected behavior

Preserve printable UTF-8 titles through construction, validation and
rendering. Render Greek and other supported scalars in the title bar,
taskbar and switcher. Preserve the title's byte bound and truncate on a
UTF-8 boundary. Handle invalid native filename bytes, unsafe control
characters and missing glyphs without losing nearby printable text.
Preserve clipping and bounded resource use during repaint.

Verify an Editor document with a Greek basename and a title containing
mixed ASCII and Greek. Exercise both initial titles and updates, including
a long title near the byte limit and a title that exceeds the available
display width. Check the taskbar and switcher as well as the window.
