# DESKTOP-014 — Remove the standalone Open button from Image Viewer

**Resolved in the combined debt qualification, 2026-12-05.** In the installed
QEMU guest, the expanded viewport occupied the former button area before and
after loading. Clicking that area left the viewer open. File → Open… loaded
a JPEG, and Ctrl+O opened the picker.

Image Viewer shows an **Open…** button directly below the menu bar. Remove the button and its click target, and use the freed space for the image viewport. Keep **File → Open…** and **Ctrl+O** available. [File menu](../../payloads/image_viewer.rs#L62) · [Button rendering](../../payloads/image_viewer.rs#L562)

Verify that the button is absent both before and after loading an image, and that the menu command and keyboard shortcut still open the image picker.
