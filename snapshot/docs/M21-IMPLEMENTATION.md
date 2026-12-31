# M21 Minimal graphical text editor

## Editor

Open **Editor** from Menu. Use **Ctrl+O** and a VFS path to open an
existing file. **Ctrl+S** saves it and prompts for a path on a new document.
**Ctrl+Shift+S** saves to another path. **Enter** submits a path and **Esc**
cancels. The status area reports file and edit state. A modified document
requires confirmation before opening another file or closing. Files under
the current RAM filesystem are lost on reboot.

Editor is a separate native process with the standard lookup-only desktop
grant and managed surface protocol. One continuation owns the document,
caret, viewport and frames and services client keepalives between bounded
VFS transfers. Its IPC watchdog owns no document state. Open stages data in
a separate mapping for a regular file and replaces the document after
reading up to the observed size and validating UTF-8. Concurrent edits
follow ordinary VFS read semantics. A funded replacement grows the gap
buffer, so allocation failure leaves the document and caret intact.

Save uses positional writes and truncates to the final length after writing
the document. The current VFS permits a partial update if a save fails or the
process is interrupted. The buffer remains modified on a failed save. Create
uses the ordinary exclusive VFS open. The same VFS paths apply to future
writable filesystem backends.

Editor reads UTF-8 and inserts US keyboard text. Caret movement and deletion
preserve scalar boundaries. LF separates lines. CR and tab occupy blank cells.
Text beyond the right edge pans horizontally with caret navigation. The
viewport caches its last line start for nearby movement. A distant jump can
scan the intervening bytes. The initial editor omits shaping, selection,
clipboard and undo. It uses the shared JetBrains Mono face and publishes a
bounding damage rectangle through the managed surface transport. The event
continuation releases its application state borrow before a surface request
can dispatch another event. Window events received after a file action is
queued wait in order until the surface reply is complete. Editor performs
the action before replaying those events, including any further file actions.
If the queue cannot grow, Editor applies the retained prefix, resets input
state, and reports the loss in its status area.

## Menu and scrolling

Menu opens without a selected application. Pointer motion over a row
highlights it. Up starts at the last row and Down starts at the first.
Enter activates the selected entry. Escape and an outside click dismiss
Menu and restore client routing.

Both applications use the same beveled control. Arrows move a line, a
track click pages, and the thumb tracks a drag until release or input reset.
The active client under the pointer or holding a pointer grab receives
vertical wheel events. Editor keeps its caret while scrolling. Editing or
keyboard navigation brings it back into view.

Terminal keeps a 1 MiB history budget per window. It discards the oldest
attributed rows at capacity. History allocation is lazy. On failure the
live terminal continues and can try again after clear or resize. History
reflows separately from the live screen on resize. The viewport stays
detached as output arrives and returns to live on a key press or when
the thumb reaches the bottom. Native clear/home and RIS drop history.
ANSI display erasure affects the live grid. The window is widened by the
scrollbar width to retain its 48-column default geometry.

Exactly two confident ELAN contacts produce a wheel gesture while the
physical button is released. Their vertical centroid yields a standard
detent per approximately 2 mm of travel. Upward finger movement scrolls toward
earlier lines by default. The compositor reverses vertical touchpad detents when
`/etc/compositor.jsonc` sets `"natural_scroll": true`. Mouse wheel direction
stays the same. A held physical click clears the wheel baseline and keeps
pointer motion active. With two confident contacts, the current finger
steers unless the other moves clearly farther over a short interval.
Finger IDs preserve motion through report reordering. Changing the
steering finger starts from that finger's current position to avoid a
pointer jump. Framing recovery and seat changes clear the tracking state.
A gesture suppresses pointer motion and tap recognition
while physical button transitions remain independent. Physical swipes and
virtio wheel input use the same raw input and seat path. The C and Rust
bindings already expose axis bit and code 8. The virtio transport consumes
advertised legacy gear release records paired with wheel detents.
[Syscall reference](SYSCALLS.md) · [QEMU HID input source](https://github.com/qemu/qemu/blob/master/hw/input/virtio-input-hid.c)

## ThinkPad click-drag diagnostics

Build the optional diagnostic USB image from the repository root.

```sh
GULTALL_TRACKPAD_HANDOFF_TRACE=1 PYTHONPATH=tools python3 -c 'from pathlib import Path; from flash_gultall import usb_image; from gultall import build; usb_image(build(diagnostics=True, firmware_desktop=True), Path("build/m21-trackpad-handoff-v2-usb.img"))'
```

Select **Gultall** at boot to use the desktop. Start dragging a window by its
title bar with one finger for about a second. Keep the click held as you put
the second finger down, lift the first finger, and move the second finger.
Then release the click. After eight seconds, open `/data/trackpad-handoff.txt`
in Editor with **Ctrl+O**. The file is in RAM, so take photos before rebooting.

The first physical click held for at least 200 ms on consecutive reports starts
one eight-second capture per boot. The trace records changes and samples
steady state at 250 ms intervals, up to 64 rows. The header identifies the
raw click bit, the driver's button state, the raw contact flags, the selected
motion contact and seat resets. Each row also sums absolute motion along
both axes since the previous row, in emitted pointer pixels and in raw
sensor units for each finger ID. Matching IDs across reports preserves
motion across record reordering, and a new touch starts with a fresh
baseline. Writes follow input publication. The normal image excludes the
capture.

## Anonymous memory

The VM sleeping lock owns a slab-backed AVL tree of disjoint regions.
Cached first, last and maximum interior gap values bound first-fit
placement to one descent. By-address and exact lookup, insertion and
removal are logarithmic. Slab owners move with AVL links. Removal and
retirement require no allocation.

Eager commits validate the request, then obtain and zero private data
frames outside the VM lock. A second lookup accounts for calls that
completed during funding. The final transaction makes every table path
available before publishing any present leaf. Failure prunes empty paths
and reclaims private backing. Cancellation is checked during funding and
table preparation. Infallible publication and synchronous release run to
completion after admission. Demand faults and software user copies retain
the existing VM serialization and permissions.

Release clears bounded groups of leaves and any emptied ancestor tables,
then uses the active-root acknowledgement protocol before returning the
backing. The frame allocator detaches and returns batches under short lock
holds. Zeroing and TLB waits run outside the allocator lock. The VM lock
covers table mutation and acknowledgement for the whole region. Siblings
wait through the final mapping or release transaction. Different spaces
retain independent VM locks. VM register assignments, error codes,
first-fit placement, W^X, and release and commitment contracts remain
consistent with the syscall reference and both native libraries.

## Qualification

Run the graphical check with `python3 tools/qualify_m21.py`. Its native probe
creates a multi-megabyte file through the VFS and verifies the saved prefix
and original tail through a separate open. It also creates a sparse file
whose observed length exceeds guest RAM and checks recovery of the open
document after the allocation fails. Pass `--ordered-input-only --cpus 4`
to check rapid typing across Save and Open against saved VFS contents.
Run the Menu regression with
`just qualify-m18a`. Run `python3 tools/qualify_m21_vm.py` for the focused rollback, demand,
cleanup and SMP regressions. Its M21 lines report population, metadata
frames, lookup visits, times and invalidation batches. For sustained memory
pressure build with `GULTALL_M15E_TESTS=1`, boot to a text shell, and run
`/tests/console_probe oom`. The probe reports progress per GiB, final byte
and region counts, and exact frame and slot recovery.

Boot the firmware-desktop image on the designated ThinkPad. Open Menu with
the pad cursor over its button, verify all launcher rows are unhighlighted,
and select using pointer and keyboard. Launch both applications and scroll
long content with arrows, track, thumb and two-finger swipes in both
directions. Confirm single-finger pointing, tap, click and drag. While
dragging a title bar, keep the click held and move the other finger with
both fingers down. Verify it can steer, then lift the original finger and
confirm the drag continues until release. Repeat the physical memory
pressure run with separate allocation and release times.
