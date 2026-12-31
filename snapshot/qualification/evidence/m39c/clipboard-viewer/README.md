# Clipboard Viewer follow-up

Runtime `90be8c88978d350092713ff358276c18e806dd7b` removes the desktop
menu's Clear Clipboard action. **Menu → Preferences → Clipboard** launches
`clipboard-preferences` to save the retained entry count. **Clipboard
Viewer** opens from Programs or by running `clipboard`. The viewer lists
entries and MIME types on the left, previews text and PNG on the right,
and shows a placeholder for unsupported types. Delete uses the selected
entry's stable ID. **App → Clear** and Ctrl+Shift+K use the existing
session clear operation. The two applications share the existing settings,
history, and managed clipboard authority. PNG decoding runs on the
clipboard worker with the existing native decoder and retains only a
preview-sized raster.

The production build, formatting, Clippy, and focused window and desktop
policy regressions passed. In installed KVM, the PNG preview matched the
expected colors and checkerboard transparency, and Paint still received
the original image and undid it. The file workflow verified a placeholder
for a URI representation and the exact Copy Path bytes in Editor. The
installed text workflow launched Preferences from the desktop menu,
saved the count, opened Viewer from the launcher, previewed Ω, deleted
the newest entry from its context menu, and cleared the remaining entry
with Ctrl+Shift+K. A subsequent paste in Editor left the document intact.
Physical hardware was unverified.
[Preferences](preferences.png) · [Text preview](text-preview.png) ·
[PNG preview](png-preview.png) · [Unsupported format](unsupported-preview.png) ·
[Delete menu](delete-entry.png) · [Empty history](empty-history.png) ·
[Image fingerprints](images.sha256)

Matched boot qualification used five fresh installed KVM boots per image.
The median time to graphical sign-in was 9,367.1 ms for accepted M39b and
9,372.5 ms for this M39c image. The 5.4 ms (0.06%) increase was within
the qualification threshold. [Boot summary](boot-summary.json) ·
[Timing and serial logs](boot-runs.tar.gz)
