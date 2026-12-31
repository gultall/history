# M36a separate graphical desktop shell

Init starts `/bin/desktop-shell` under the authenticated user's existing launch environment and session. The shell draws the teal desktop, dark panel, task buttons, launcher and Gultall Security. It discovers programs, updates personal Quick Launch preferences and launches applications using the M32a session and VFS rules. The compositor retains scanout, damage, client input, frames, stacking, focus, geometry, window state and Alt+Tab. File Manager remains an ordinary application planned for M39a.

Press Ctrl+Alt+Shift+Esc to restart the shell. The compositor consumes the recovery gesture and asks the current shell to exit. Init observes its completion, shuts down its endpoints and launches a replacement. While no shell is attached, the compositor consumes the chord and drops the request. Ctrl+Alt+Esc without Shift still exits the compositor. The compositor keeps clients and the last accepted work-area reservation throughout shell replacement. Its public binding is published after presentation of the first production shell frame and remains available across replacements. The M17 graphics-only test profile retains its direct publication path.

Task buttons show the window's registered icon and title. Buttons for a minimized window still activate and restore it. Middle-clicking a task button requests its ordinary close operation. Middle-click a Quick Launch icon to unpin it, or use the existing right-click or Menu remove control. Press and release must target the same registration. This operation writes only the signed-in user's shortcut preferences. It preserves the other shortcuts' order and leaves running windows alone.

## Session authority and lock

Init creates a private admission endpoint for each compositor. Only init retains its send right. For every shell incarnation init creates a new command/reply pair and grants the ordinary shell a command sender, reply receiver and session directory lookup. Init retains the shutdown rights. It attaches the other ends to the compositor over the private channel. The grants confer private shell IPC and session lookup authority. Ordinary window clients connect through the existing separate rendezvous.

During logout or compositor teardown init shuts down the pair and the admission endpoint. M32a retires all processes, directory bindings and session rights before the next user's login. Replacing a shell without logging out leaves the compositor alive and starts the replacement with fresh endpoints. Its first top-level snapshot includes minimized windows and the currently active window. Open-window identifiers are monotonically assigned within the compositor and survive shell replacement and allocation-slot reuse. Requests with retired identifiers return ENOENT.

The shell draws and handles the Security dialog. The compositor recognizes the secure attention chord even while the shell is detached. It discards any pending Alt+Tab selection as part of the scene-locked input transfer to Security. The compositor keeps client pixels concealed and retains modal input ownership through shell retirement. It drops inputs received while detached and sends a fresh Security request with the replacement's input reset. A pending shell restart has priority in the old shell's next poll and expires with that incarnation. Cancelling the dialog returns input to the active window. The compositor forwards authorized logout and power requests through its existing trusted M32a identity. A lock request from the current dialog invokes M34d's private init/greeter handoff. The renderer conceals scanout, init suspends the seat, and the compositor resynchronizes input after reacquisition. The shell and applications stay in the same session through unlock.

M40b adds a direct Menu lock request on the same private channel. The shell
sends it in the input epoch of the activation. The compositor requires the
current epoch, an available lock service, and Menu keyboard capture. It takes
modal ownership under the scene lock and starts the existing handoff before
the shell can release Menu capture. A stale request returns EAGAIN. A request
without the required capture or lock service returns EACCES.

## Private wire contract

The protocol uses the existing desktop little-endian header and IPC capability transfers. The header version, operation IDs, event codes and flags reside in [shell_protocol.rs](../payloads/shell_protocol.rs). The role uses the existing public window and syscall interfaces.

- **Poll and snapshot.** A poll returns the viewport, top-level revision, input epoch, lock handoff state, pending panel-click acknowledgment and the ordered batch of input events since the last poll. A revision change requests a complete consistent snapshot. Each record contains the nonreused window ID, active and minimized flags, counted title and optional 24×24 straight-alpha icon. The snapshot ends with its captured revision. The next poll reports any newer change.
- **Taskbar actions.** A [window action list](M47g-IMPLEMENTATION.md#routing-and-lifetime) follows its window record when registered. The shell includes the list revision in each application invocation.
- **Layers and work area.** The shell sends an opaque desktop color plus a transparent viewport raster for the panel and the popup layer. For Security the raster covers privileged modal content over a concealed desktop. A frame begin declares the viewport, bottom reservation, launcher hit width and input epoch. Bounded IPC records carry runs of equal pixels. A commit validates the complete coverage and current epoch before replacing the prior immutable frame. A stale or incomplete update leaves publication unchanged. The compositor allocates staging outside the scene lock and uses the published layer bounds in its existing damage tracker.
- **Input and requests.** The compositor arbitrates pointer and keyboard input against client grabs, the shell panel, Menu and Security. It sends the launcher-key gesture separately from ordinary keys. Seat recovery, display changes and modal transitions invalidate input epochs. Consecutive pointer motion is coalesced. The finite input mailbox follows input-loss recovery semantics and resets a dropped gesture. After a panel release that may change focus, the compositor holds subsequent input reports until the shell acknowledges the processed click. This wait has a 100 ms deadline and runs outside the scene lock. A timed-out click invalidates its epoch. Commands carry the current epoch and stable window identity to activate, minimize, restore or request close.
- **Ownership under SMP.** The compositor scene lock owns role routing, top-level state and frame publication. IPC waits and pixel decoding occur outside that lock. Renderer pins keep published pixels immutable and live. The shell UI owns hit testing and the presentation snapshot. Its one VFS worker owns discovery, spawn and preference writes. A release/acquire mailbox transfers a single work item at a time, and subsequent work remains queued in the shell process. Preference edits retain descriptor identity across catalog publication.

The shell polls every 5 ms during normal use and transfers its pixels with run-length encoding. A poll after a window change transfers a full metadata snapshot. Buffered input, IPC packet size and raster size are bounded by the input policy and the compositor's accepted display budget. Window lists and queued work use fallible, dynamically funded storage. Failed catalog reads retain prior UI state where possible. Allocation or channel failures that end the shell leave window ownership with the compositor and trigger supervision.

## Qualification

Run `just test-window-policy`, `just fmt`, `just lint` and `just build-system`. Then run the installed production image in KVM with a disposable enrolled two-account disk.

```sh
just qualify-m36a build/gultall-system.img ENROLLED_DISK build/m36a-review --accel kvm
```

The guest driver captures the configured startup version, Security across shell replacement, task icons, retained Editor contents, restored and maximized geometry, Quick Launch removal and persisted order, and the power transitions. It uses the process completion's kernel-reported IDs for the compositor and retired shell instances. Use enrollment media with the Gultall native ACL attribute. Archived pre-branding fixtures use a different on-disk attribute name and require a disposable fixture conversion before manual login. The [KEYBOARD-005 gate](../qualification/debt/KEYBOARD-005.md) requires repeated production boots and built-in keyboard and TrackPoint checks on the ThinkPad P16 Gen 2.
