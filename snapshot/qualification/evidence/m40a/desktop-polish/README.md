# M40a desktop and Trash presentation correction

Runtime commit `d48b2991` updates the shell and File Manager. The installed
KVM captures show the [default desktop](desktop.png),
[selection and Ctrl multiselect](selection.png), the
[Paint shortcut using its launcher artwork](paint-shortcut.png), and the
[Trash title-bar icon and Trash → Empty menu](trash-menu.png). A populated
Trash shows [confirmation](empty-confirmation.png) before clearing.

The shell measures and centers the labels with its chrome font, draws a
shadow under ordinary labels, and tints the artwork and label on selection.
The shell uses the occupied artwork and label rectangles for pointer hit
testing. The Trash command uses the shared File Manager menu and continues to
honor the Shift bypass.

The desktop stock artwork was generated with the built-in ImageGen tool using
the approved Ponderosa mockup as reference. The transparent sprite sheet was
sliced and downsampled into [Trash](../../../../config/icons/desktop-trash.png),
[Home](../../../../config/icons/desktop-home.png), and
[Filesystem](../../../../config/icons/desktop-filesystem.png).
The window uses a [24-pixel Trash variant](../../../../config/icons/desktop-trash-small.png)
that fits the existing window-open packet.

## Boot evidence

The interleaved KVM comparison is recorded in the [summary](boot-summary.json)
and the [per-run records](boot-runs.tar.gz). The system image, installed
candidate, and enrolled data hashes are in [images.sha256](images.sha256).

## Terminal close diagnostic

The [diagnostic trace](terminal-close-diagnostic.txt) reproduced the message
in `/bin/shell`, after its process was already marked terminating.
Hardware error `0x14` identifies a user-mode instruction fetch for a
nonpresent page. The kernel returned `Vm(Invalid)` and classified the
interrupted executable-page fault as `USER_FAULT`. The trace identifies
the affected process directly, since the virtual address in an uninstrumented
report can fall inside several binaries. Temporary instrumentation was
removed from the worktree and was never part of the shipped image.

The final [installed guest checks](guest-checks.txt) passed, with Terminal
leaving through its shell after the shortcut activation check.

## ImageGen prompt

> Create one original transparent raster sprite sheet for the Ponderosa desktop, with exactly three separate icons in a single horizontal row of three equal width cells, centered in their cells. The supplied Ponderosa mockup is a visual reference for ONLY the three icons at the left. Left: a slightly three-quarter view bright silver tapered recycling bin with white open rim, darker vertical ridges and small green recycling arrows on its front. Middle: a golden yellow manila file folder with the front showing a simple light cream house with a dark door. Right: a compact retro beige computer monitor with a vividly glossy mid-blue screen, dark rim and low beige computer base. Match the mockup's early-2000s illustrated desktop icon look, crisp dark contours, subtle tonal shading and brilliant highlights. Silhouettes and small details must read clearly at 44 pixels. No label or text of any kind, no UI, no wallpaper, no shadows detached from the icons, no framing or gridlines. Wide blank transparent gutters between the three icons, all three similar apparent size. True transparent RGBA background. Landscape composition.
