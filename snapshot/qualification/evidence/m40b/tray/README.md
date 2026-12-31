# M40b installed qualification

The runtime commit is `d9c10f7865c28bb586feea86f0c2a10de60c1c40` on
`milestone_40b_dev`, based on the published M40a acceptance
`03d8f39b0beaed02a5ed155988061464d4f910d5`.

## Guest demonstrations

Two independent native processes connected to the tray through the
user's public session directory. The fixture verified EACCES for an
ordinary reply endpoint, a missing reply attachment, byte-only send
to the protected rendezvous, and export of the process-local RECEIVE
right through both message attachments and startup grants.

The installed KVM driver verified each icon's pixels, the owner's primary
activation and icon update, an inactive menu item, a keyboard-selected action
and a pointer-selected action routed to their respective owners. An update
replaced the owner's menu. Escape dismissed it. Both icons survived locking
and unlocking the session. The owner then exited with its menu open and its
connection handles live. The icon and menu disappeared while the other
icon stayed available. Logout removed the remaining registration and allowed
the second account to enter its own desktop. Witness files contained the
expected per-process actions.
[Context menu](context-menu.png) · [Before exit](before-exit.png) ·
[After exit](after-exit.png) · [Owner witness](owner.txt) ·
[Peer witness](peer.txt) · [Guest serial](guest-serial.tar.gz)

The guest capture matches the reference's right-aligned status area,
with app icons together immediately left of the divider and the clock
to its right. The fixture uses solid-color artwork so the driver can
distinguish the two owners and verify updates. The clock shows the
current 24-hour time with MST or MDT.
[Desktop reference](../../../../gui_mockups/01-desktop-and-windows.png)

The production image passed the clock and Menu regression in separate
installed KVM runs. The splash showed **Milestone 40b** and both `fetch`
and `/sys/summary` reported **0.40.2**. Pointer and keyboard Lock each
retained the unsaved Editor window. The Security shortcut and Escape
worked. Logout allowed input in a second account. Separate Restart and
Shutdown runs reached guest reset and power-off. ThinkPad transitions
remain unverified in this milestone.
[Fetch](fetch.txt) · [System summary](sys-summary.json) · [Serial logs](power-serial.tar.gz)

`just fmt`, `just lint`, `just test-window-policy` (110 tests),
`just build-system`, and the opt-in qualification build passed. The
first tray fixture used too little native stack. A follow-up scanout
check sampled the icon under the pointer. The final run used a 32 KiB
fixture worker stack and sampled pixels away from the cursor.
[Reproduction commands](../../../../docs/M40b-IMPLEMENTATION.md#installed-qualification)

## Boot timing

Five interleaved KVM boots per image reached graphical sign-in on the first
attempt. Both installed disks used byte-identical enrolled data. The median
was **9,328.88 ms** for accepted M40a and **9,313.78 ms** for M40b, a decrease
of **15.10 ms (0.16%)**. The accepted reference uses the independently
qualified M40a runtime. Its acceptance commit adds records and evidence.
[Summary and image identities](boot-summary.json) · [Ten timing and serial records](boot-runs.tar.gz)
