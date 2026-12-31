# Shared textbox follow-up

Runtime `5f37d440efa504708924ac59d407071497070400` applies the shared editor
to managed application fields in Appearance, File Manager, Find, Font
Viewer, JSON Editor, file pickers, Clipboard Preferences, and Editor
Settings. Selection and hit testing respect UTF-8 byte boundaries. Native
path fields can still edit arbitrary bytes. Numeric fields accept digits
and retain application-level validation. The clipboard worker gates Cut
on acknowledgement, discards late completions after an edit or focus
change, and checks for a compatible text representation before enabling
Paste in the context menu. The controls share the current session
clipboard and use the existing managed connection and syscall SDKs.

Formatting, Clippy, the production build, and focused UI, Editor, window
policy, Find, File Manager, Font Viewer and JSON Editor checks passed.
Additional host tests checked Unicode selection in both directions and
preservation of a native path after a rejected paste.

On installed KVM, the textbox workflow dragged a partial selection,
copied and pasted part of a value in Appearance, cut the leading text,
and used Select All from the right-click menu. The copied result became
a folder name in File Manager's New Folder prompt. The guest changed
directory to verify the exact name. The existing Appearance picker,
Editor Settings, and Editor, Font Viewer, Terminal and Clipboard
Preferences workflows passed on the preceding runtime, `b36d6c40`.
The final folder-picker change keeps the separate header and footer hit
maps. It passed the installed Find Browse cancellation, ancestor
navigation, and folder-row selection regression. The older full File
Manager picker driver stopped at its pre-M39c file context-menu pixel
assumption. The shared textbox workflow verified New Folder on the final
image.
[Drag selection](textbox-drag-selection.png) · [Right-click menu](textbox-context-actions.png) ·
[Created folder](folder-created-from-textbox.png) · [Guest witness](folder-witness.txt) ·
[Image fingerprints](images.sha256)

Five matched installed KVM boots per image used identical enrolled data,
four vCPUs, 1 GiB of RAM, and the same OVMF firmware. Median time to graphical sign-in was **9,344.0 ms for M39b** and **9,372.3 ms for M39c**, up **28.3 ms (0.30%)**, within threshold.
[Boot summary](boot-summary.json) · [Individual boots](boot-runs.tar.gz)
