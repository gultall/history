# M40d File Manager drag and drop

A drag starts after the primary button moves beyond click distance from a file
or folder row. Drag onto a folder row, or onto the unoccupied files pane to use
the displayed folder. File Manager highlights the destination and shows Copy
or Move before accepting a release. Same-volume transfers default to Move.
Cross-volume transfers default to Copy. Hold Ctrl to copy or Shift to move.
Holding both uses the volume default.

Escape cancels a drag. Releasing over a file, another application, obscured
content, a different folder than the one highlighted, or a File Manager busy
with another action cancels the folder transfer. Drops onto exposed desktop
space retain the existing shortcut behavior. A transfer between separate
windows asks for source-owned confirmation with the full source and target
paths. Cancel is the default. This lets the user verify a pathname proposed
by a different compositor client before the source process acts on it.

Regular file collisions use the [shared conflict dialog](M39a-IMPLEMENTATION.md#file-conflicts)
before overwriting. A drop into the original parent or a directory's own
subtree is invalid. Copies retain quarantine marks using the ordinary file and
tree copy code. Ext4 within-volume moves use conditional rename,
which preserves the inode and its mark. An approved replacement checks
both identities. Cross-volume regular-file moves and approved FAT
overwrites copy before conditional source removal. An error before source removal
retains the source. A partial destination can remain on copy failure. As in
Copy To, Move To and Paste, a cross-volume directory move reports EXDEV.
The host filesystem has no conditional rename support and reports
EOPNOTSUPP for same-volume drag moves. Users can choose Copy there.

## Gesture and transfer ownership

Desktop IPC keeps one drag per physical pointer. When a registered client has the
primary grab, it receives a press serial and can arm the drag once the pointer
has moved. The compositor decides which visible, unblocked window content gets
hover and release events. The source keeps the source path and inode handle.
Hover carries the source volume identity and the active modifier choice. The
destination client checks its own content coordinates, presents a preview, and
can submit one counted destination proposal after release. The compositor
checks the release serial, both window identities, the proposing connection,
and expiry before relaying it. It issues no filesystem handle or extra rights.
The counted destination field fits the same 4 KiB pathname budget as the shared graphical folder picker. Seat reset,
focus loss, peer loss, a new gesture, and cancellation retire old input.

Cross-window confirmation is displayed before dispatch and the transfer worker
rechecks the proposed directory identity under the source's own VFS authority.
The source handle pins the dragged inode across confirmation and through the
mutation. Checked copy opens verify that inode and same-volume rename matches
it in the VFS transaction. The worker uses the ordinary pathname-based
authorization and transfer rules for filesystem calls after that recheck.

## Automatic refresh and the folder background

A native listing samples the opened directory's generation before enumeration,
then starts a separately cancelable wait on that open description. This covers
changes during initial enumeration. The kernel orders waiter registration and
generation advancement under the inode condition. It wakes watchers after
successful directory-entry or mount publication. A wake may cover several
changes. It holds no VFS mutation lock or process VM guard over the wait.
File Manager owns one subscription for its displayed directory, and cancels and
joins it when replacing the listing or closing the window. This retained open
pins its mount while the folder is displayed. Backends without native
notifications, including virtio-fs, use a one-second, asynchronous comparison
when idle. A refresh preserves surviving selection and scroll position. It
waits for any pointer gesture or dialog to finish before replacing rows.
If a displayed directory loses metadata access while enumeration is still
allowed, the background scan keeps the displayed absolute path. Explicit
navigation uses the ordinary authorized pathname lookup.

Right-click in the files pane background for New Folder and, when the clipboard
has a usable file transfer, Paste. The availability query leaves the entry
intact and applies only to the menu that issued it. Paste fetches through the
ordinary action, including confirmation and one-use claiming for cut items.
Right-clicking an entry still opens that entry's actions.

[Milestone requirements](../milestones/40/40d.md) ·
[File Manager transfer contract](M39a-IMPLEMENTATION.md) ·
[Directory watch ABI](SYSCALLS.md#filesystem-calls-2736-m9c)
