# DESKTOP-017 — Add the default extension in Save dialogs

**Resolution verified on the M40e review candidate.** In installed Editor and Paint, first Save and Save As produced the expected .txt and .png files, preserved explicit extensions, and requested confirmation before overwriting an auto-suffixed destination. Cancelling preserved the existing files. [Independent review](../../MILESTONE_REVIEW.md#2-independent-validation)

Save dialogs display a file type but accept an extensionless filename as entered. When the user supplies a filename without an extension, append the default extension for the active Save as type. Editor should save `notes` as `notes.txt`, and Paint should save `sketch` as `sketch.png`. Preserve extensions the user supplies. [Editor save flow](../../payloads/editor.rs#L1033) · [Paint save flow](../../payloads/paint.rs#L984)

Have each typed Save dialog supply its default extension explicitly to the shared picker. Resolve the final filename before checking for an existing file so overwrite confirmation applies to the path the app will actually write. [Picker destination handling](../../payloads/lib/ui/picker.rs#L436)

Verify first Save and Save As in Editor and Paint with an extensionless name and with a name that already has an extension. Repeat with the auto-suffixed destination already present and check that the overwrite confirmation protects that file.
