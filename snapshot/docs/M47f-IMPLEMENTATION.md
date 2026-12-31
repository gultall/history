# Taskbar previews and window commands

## Hit testing and preview lifetime

The [private shell protocol](../payloads/shell_protocol.rs) extends the
FRAME body to four little-endian 64-bit words. The input epoch is followed
by the horizontal range for right-click capture (tasks through tray), the
horizontal range occupied by task buttons and the top-level snapshot
revision. Each range packs its inclusive start and exclusive end with
`pair`. The compositor checks that both ranges lie inside the panel, with
the task range inside the capture range. A malformed frame gets EAGAIN
and leaves the published frame intact. Both endpoints ship together.

The shell decides how much room remains for tasks after Menu, Quick
Launch and status controls. Both endpoints divide that strip in top-level
snapshot order with `task_button`. The scene lock protects hit testing,
window lifetime and hover state. During a revision mismatch the compositor
waits for updated geometry before resolving a new target. A window's
monotonic ID distinguishes it from later occupants of the same slot.
Removing that window clears the hover before the slot can be reused.

The ordinary shell poll wakes the renderer on the first poll after
500 ms over a button. After a visible card, moving directly between
buttons uses a 100 ms delay. The card disappears immediately in the gutter,
with a 120 ms allowance for crossing to another button. Leaving the strip,
a click, menu capture, Alt+Tab, a seat reset or shell retirement cancels
the gesture. Hover takes no input grab and never calls window activation.

The renderer uses the same immutable image and icon pins as Alt+Tab.
It scales the current content into 280 × 180 pixels within the work area,
retaining aspect ratio. Minimized windows keep their last available image.
A missing image leaves the icon and title. Old and new card bounds contribute
to output damage, as do changes to the previewed client, including hidden
content. No client pixels cross the taskbar protocol. The hover state and
overlay add no per-window allocations.

## Window commands

The [shell menu](../payloads/desktop_shell/window_menu.rs) stores the
top-level ID selected by a matching right press and release. The normal
shell popup capture handles keys and outside clicks. Up, Down or Tab move
between enabled commands. Enter activates the selection. Pointer activation
requires the same enabled command at press and release. A missing window
dismisses the menu.

WINDOW state adds bit 2 (maximized) alongside bit 0 (minimized) and bit 1
(active). Maximizing changes the snapshot revision. WINDOW_ACTION adds
MAXIMIZE and UNMAXIMIZE. Both request a specific geometry state so a stale
command cannot toggle a window in the opposite direction. Restore on a
minimized window uses the existing RESTORE operation and retains its
previous normal or maximized geometry. Maximize can also activate a
minimized window. Menu Close sends ACTIVATE_AND_CLOSE. Under the same
scene lock, the compositor brings the selected family forward and then
queues the normal Close request to its root. This lets the application
present an active confirmation even when the window was minimized or
covered. Middle-click still sends CLOSE without activating the window.
Background applications opening dialogs independently cannot take focus.
The compositor checks the input epoch, role and live ID under the scene
lock. Stale, missing or denied actions are dropped by the shell. The public
window protocol and syscall interfaces are unchanged.

## Checks

Run `just test-window-policy` and `just build-system`, then
`python3 tools/qualify_m47f.py build/gultall-system.img build/taskbar-check`.
The driver copies the image and exercises the production desktop under
QEMU. Use `--pre-tabs` only when testing the parallel development branch
before integrating M47e. The compositor tests also cover precise deadline
boundaries, small work areas, slot reuse and the minimized window with
no published image.
