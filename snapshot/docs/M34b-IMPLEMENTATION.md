# M34b window switching

Hold Alt and press Tab to show **Switch windows**. The highlight starts on
the previously active window. Keep Alt held and press Tab to move toward older
windows or Shift+Tab to move in the opposite direction. The list wraps. Release
the last held Alt key to activate the highlighted window. Escape dismisses the
overlay and cancels the gesture, including any further Tab presses before Alt
is released. Either Alt key works. Hold Shift on the first press to start in
reverse. If every window is minimized, the first forward press selects the
most recently active window; reverse selects the oldest.

The switcher includes each taskbar window as its own card. Larger lists page
automatically to keep the selected card in view. The taskbar keeps showing the
active window while the overlay is open. A minimized window keeps its last
committed client image and is restored only when activated. An application
that continues to commit frames can update its preview while the overlay is
open. Editor titles use the current file's basename after a successful Open or
Save As, so separate documents can be identified in the switcher and taskbar.

## Window and input ownership

The compositor records activation recency under the existing scene mutex.
Never-activated tasks enter at the end of the list. On the first Tab it copies
the current order into storage funded at connection admission. New windows
are excluded until the next gesture, and creation does not move focus while
the overlay is open. A closing task is removed from the current list before
its connection slot can be reused. If the selection closes the following card
takes its place, or the previous card if it was last. If the active task closes,
the existing visible-window fallback applies. If every candidate closes, the
rest of that Alt chord is consumed without switching.

The input worker routes physical transitions using aggregate seat state.
Entering the overlay dismisses Menu, cancels pointer capture and typematic,
and sends the active client an ordered reset that preserves its active state.
The overlay consumes navigation and pointer actions during the gesture.
The global Ctrl+Alt+Escape recovery chord exits the compositor even while the
overlay is visible or a cancelled gesture is waiting for Alt release.
Activation uses the same focus and restore path as a task button. Seat recovery
and display geometry changes cancel the gesture and reset input. No kernel
input or syscall ABI change is needed.

## Composition and resource bounds

The renderer pins each candidate's immutable committed client image and
optional icon in the ordinary compositor snapshot. Preview scaling and drawing
happen outside the scene lock. The renderer releases those pins outside the
lock before presenting. Selection, order and visibility changes damage the
overlay bounds. When only a visible card's title or image changes, the renderer
also damages that card, including when its window is minimized. Thumbnails
sample the committed client image directly, without reading back the composed
desktop or allocating thumbnail buffers.

The order buffers and renderer pins grow with existing managed connection
admission. Opening and cycling a gesture require no new allocations. Page
capacity follows the available screen size and affects only presentation.
Optional artwork is decoded by the owning connection worker outside the scene
lock, with the existing 256×256 PNG decode bound. A 24×24 decoded icon fits
inside one page-backed image allocation. Missing artwork, invalid PNG data or
allocation failure falls back to the generic application icon. The icon and
title are display metadata scoped to that connection. Neither grants any
authority. Built-in apps submit artwork from the same assets used for M34a
launcher icons.

[Managed desktop IPC contract](M18a-IMPLEMENTATION.md#window-decoration-metadata)

## Qualification

Build the production disk, then use a disposable copy of a data partition
enrolled by the M33 Bitblast fixture.

```sh
just test-window-policy
python3 tools/gultall.py build --system --system-image build/m34b.img
just qualify-m34b build/m34b.img PATH-TO-ENROLLED-DISK build/m34b-qualification --accel kvm
```

The guest driver signs in, opens Terminal and two Editors from Menu, and saves
the named documents from the milestone scenario. It captures the initial
selection while the original task stays active, checks card artwork and image
content, then exercises both cycling directions, release, cancellation, rapid
switching, taskbar minimize and restore, and restored keyboard input.
The driver then verifies compositor exit through Ctrl+Alt+Escape with the
overlay open and, in a separate boot, after Escape cancellation with Alt held.
