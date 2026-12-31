# M39b qualification evidence

The tested production runtime is `40872409053ef46e558babea7a7bc77258f96b51`.
Use `just qualify-m39b SYSTEM ENROLLED OUTPUT --accel kvm` for all
graphical cases, or add `--workflow NAME` to repeat one case. The driver
uses QMP input, scanout captures and readback from the guest VFS on a
disposable installed image. [Guest results](guest-results.txt)

- Editor browsed and edited a document, then preserved its existing
  destination through cancellation and ACL denial. The shell read the
  approved saved copy. [Open](editor-open.png) · [Save As](editor-save-as.png) ·
  [Overwrite](editor-confirm-overwrite.png) · [Denial](editor-save-denied.png) ·
  [Readback](editor-shell.txt)
- Paint preserved the stroke after both dismissal paths and cleared the
  canvas only after Discard. [Title-bar Close](paint-new-close.png) ·
  [Escape preservation](paint-new-escape-preserved.png) ·
  [Close preservation](paint-new-close-preserved.png) · [New canvas](paint-new-blank.png)
- Find selected a starting directory and searched it. The Viewers, JSON
  Editor, Appearance and File Manager used the same file picker.
  [Find](find-browse-success.png) · [Image Viewer](image-viewer-rendered.png) ·
  [Font Viewer](font-viewer-opened.png) · [JSON Editor](json-editor-save-as.png) ·
  [Appearance preferences](appearance.jsonc) · [Folder icon](manager-local-icon-rendered.png)
- Resource Monitor used the shared confirmation. Enter selected its
  safe default and the explicit End Process choice retired the selected
  guest workload. [Default](monitor-end-default.png) · [Process ID](terminated-pid.txt)
- The kernel splash and installed system reports identified the M39b
  development image. [Splash](version.png) · [Fetch](fetch.txt) · [Sysfs](sys-summary.json)

## Boot time

The reference is the installed M39a image from independent review.
Its measured kernel and all installed executables match the accepted
runtime. The M39a acceptance commit adds review documentation and evidence.
The M39b image uses identical enrolled data bytes.

The summary includes both source commits, image hashes, VM settings,
firmware hash and medians. The archive retains each attempt's monotonic
checkpoints, exact QEMU command and serial and stderr logs.
[Boot comparison](boot-summary.json) · [Per-boot records](boot-runs.tar.gz)
