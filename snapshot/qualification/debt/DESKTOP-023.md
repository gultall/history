# DESKTOP-023 — Open a context menu over empty space in File Manager

**Resolution verified on the M40d candidate at 29a43920.** An empty files pane offered New Folder and created the directory. A text selection left Paste unavailable. Reopening the folder menu with a cut file kept Paste available, and confirming it moved the file. Right-clicking an entry still opened its own menu. [Independent review](../../MILESTONE_REVIEW.md) · [Guest evidence](../evidence/m40d/review/guest-witnesses.txt)

Original finding and closure criteria follow.

Right-clicking an unoccupied area of the right-hand files pane, including
an empty folder, currently does nothing. File Manager only opens a context
menu when the click hits a file or folder row.
[Pointer handling](../../payloads/file_manager.rs#L763)

Open a folder-level context menu at the click position. Offer **New
Folder…** and include **Paste** when the clipboard contains a compatible
file or directory transfer for the current folder. Use the same New
Folder and file-paste actions as the application menus, including the
existing permission checks, move confirmation, and error reporting.
Checking Paste availability should leave the clipboard entry intact.

Verify empty space below the last row and an entirely empty folder.
Exercise New Folder, Paste with a compatible item, and the menu with an
empty or text-only clipboard. Right-clicking a file or folder row should
still open that item's menu.
