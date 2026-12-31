# M18b window states and task buttons

The M18a managed connection remains the owner of its top-level window and
committed image. The compositor's window manager owns visibility, stacking,
focus and geometry. The desktop shell provides the layout used by pointer
hit testing and taskbar painting. All of this state lives in the existing
userspace compositor.

## Interactions

- The title bar places Minimize, Maximize or Restore, and Close from left to
  right. A control activates on left-button release inside the same control.
  The retained visible title width allows a normal window to be dragged back
  from either side of the display. All control glyphs are white. Minimize
  and Maximize or Restore use the active title bar's base blue. Close is red.
- Double-clicking the title bar toggles Maximize and Restore. The left-click
  releases must occur on the same window within 500 ms and four pixels on
  each axis, using the seat report timestamps. Crossing the four-pixel
  threshold while pressed starts a drag on normal windows and cancels the
  click on both window states. A focus change, menu transition, seat
  recovery or window removal clears a pending click.
- Maximizing fills the work area above the taskbar and saves the whole
  normal outer rectangle. The maximize control becomes Restore, and title
  and border drags have no effect until the window is restored. Restore
  reuses the saved rectangle. If the work area changes, window management
  fits the saved rectangle into the new work area and recomputes the
  maximized bounds.
- Minimizing hides the window and retains its rectangle, image and
  maximized state. A minimized window is skipped by painting, hit testing
  and focus fallback. The next visible window in stacking order gains focus.
  If all windows are minimized, the desktop has no focused window.
- The taskbar lists windows in connection-slot order. Buttons use window
  titles and have visible active, inactive and minimized states. Crowded
  buttons share the available width, clipping labels as needed. A task
  click brings an inactive window forward, minimizes an active window, or
  restores a minimized window in its previous geometry and mode. An open
  Menu consumes the dismissal click first.
- A failed launch displays `Launch failed` in red in the Menu button's slot
  until the next launch attempt starts. The button still opens Menu. Task
  bounds and hit targets are independent of launcher status, including while
  a task click is in flight.
- Middle-clicking a task button sends the same ordered Close request as the
  title control. It works for minimized windows and leaves focus in place
  until the client acts. Releasing over a different task cancels the click.
  Closing still asks the client to close. The task button remains until the
  connection's window is removed, including on direct client exit. Retirement
  cancels any capture owned by that window before a slot can be reused.
  A task click requires the release to hit the same window as the press.
  Windows with identical titles still have independent buttons.

## Protocol, synchronization and resources

Pointer, focus, geometry and connection teardown are serialized by the scene
mutex. Focus changes use the existing ordered `WINDOW_RESET` boundaries.
Maximize and Restore use the same coalesced `WINDOW_CONFIGURE` dimensions as
border resizing. Minimization alone changes visibility and focus. The
renderer copies each window's chrome into its snapshot once and pins
committed images while holding the mutex. Drawing, IPC sends and image
allocation remain outside it. Fixed-placement M17 surfaces remain below
managed windows and have no task buttons.

This adds a saved rectangle and visibility flag per existing managed
connection. The taskbar introduces no independent admission limit or
allocation. Minimization retains the existing image charge. Redrawing at
the new size uses the existing transaction validation, memory budget and
ENOMEM response. The previous image stays visible and is clipped to the
client area while a resize is pending or an update fails. The demo retries
allocation failures through its usual frame loop. These rules apply to
multiple simultaneously maximized windows, whose committed and staging
images all share the existing image allowance.

The managed desktop wire format and kernel syscall contracts remain as
documented. There are no changes to syscall arguments, results, descriptor
layouts, clobbers or errors. The syscall reference and the C and Rust
bindings match the existing calls used by the compositor.
[Managed desktop protocol](M18a-IMPLEMENTATION.md#desktop-ipc-v1-managed-extension)
