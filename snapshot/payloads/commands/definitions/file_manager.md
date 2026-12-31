Launch File Manager from Menu, Programs, or the shell. With no path it
opens your home. A directory path opens that folder. Use --properties PATH
to inspect an item directly. Use --activate PATH to follow a shortcut and
use the target's usual File Manager action. Use --trash by itself to open the
signed-in user's Trash view.

Use Ctrl+T, the + button or a double-click on empty tab space to open a tab.
Switch with Ctrl+Page Up or Ctrl+Page Down. Use the arrows to reach more
tabs. Click a tab's close button or press Ctrl+W to close the active tab.
The new tab opens in the current folder. Each tab keeps its own
navigation history, selection and scroll position.

Double-click folders to navigate in the same window. Use Back, Forward,
Up, the address field or the side links to browse. New Window opens an
independent window at the current folder. Ctrl+L selects the address,
Ctrl+N opens another window, F5 refreshes, and Ctrl+H toggles Show Hidden Files.

Open File Manager > Settings (Ctrl+,) to choose the default folder view and whether
to show hidden files. Initially folders open in List with hidden files
hidden. OK applies your defaults to this window and saves them for future
windows and sign-ins.

Show folders first starts enabled. Turn it off to mix folders and files.
Choose Name (initially A to Z), Size or Date (last modified) and either
direction. Ties use ascending names and unknown values come last.
Sorting affects List and automatic icon positions. Manually placed icons
stay put.

Use List (Ctrl+1), Icons (Ctrl+2) or Show Hidden Files (Ctrl+H) in View
to override a setting just for the current window. Other windows continue
to follow changes to each default until you override it there.

List and Icons show file-type artwork, program icons and PNG or JPEG
previews when available. Names wrap onto up to three lines. A trailing ... indicates more text. Select the item
to see its name in the status bar. To arrange items,
drag a file or folder onto empty space in the same window to position it.
This leaves files and folders in place on disk. Positions last while the
window stays open. Use the arrow keys to select items and scroll with the
mouse wheel to reach more icons.

In List or Icons, click empty space to clear the selection. Drag from
empty space to select items inside or touching the rectangle. In a full
list, start in the right margin. Hold Shift to add items or Ctrl to toggle
them. Keep the pointer near the top or bottom to scroll. Press Esc before
releasing the mouse to restore the previous selection.

Double-click a file to open it with its associated application. Right-click
an entry or press the Menu key on a selected entry for its actions. Open With
offers Open Once and Set as Default. The default applies to this account
and file extension. Copy To and Move To open the shared destination folder picker.
Listings refresh automatically as entries change. Right-click the files pane
background for New Folder or to Paste a file or folder from the Clipboard.

Open ordinary Lua, Python or JavaScript source in Editor by double-clicking
a .lua, .py, .js or .mjs file. To execute trusted source instead, right-click
and choose **Run**. The interpreter starts in the file's directory.

For executable files, Open and Run both launch the program. An executable
script uses its first line, for example `#!/bin/lua`. Console programs
open in Terminal with an interactive prompt after the program finishes.
Graphical programs with the GUI marker open their own windows. Use
Open With to edit an executable script.

File icons follow the MIME type in the file associations database.
Custom folder icons and embedded program artwork take precedence.
Visible PNG and JPEG files get background previews. If a file is too
large or cannot be decoded, its type icon remains visible.

Open Settings (Ctrl+,) and choose Thumbnails. Local only previews files
on native disks and RAM filesystems. Choose Always to include shared
filesystems or Never to disable previews. The default maximum file size
and disk cache size are each 16 MiB. Choose Off for memory-only previews.
Select Clear cached thumbnails on OK and confirm to remove disk previews
and saved failures. The folder remains usable during cleanup.

Drag a file or folder onto a folder row or into empty space in another
File Manager window. The destination highlights and shows the operation.
A drop moves within a volume and copies across volumes. Hold Ctrl to copy
or Shift to move. Press Escape to cancel. Confirm the destination when moving
or copying between windows. Dragging leaves existing names intact. A directory
can be copied across volumes. Moving it across volumes reports an error.

Delete and Move to Trash move the selected entry to Trash on its source
volume. Shift+Delete and Delete Permanently ask for confirmation before
permanent deletion. For a symbolic link, these operations affect the link
itself. Deleting a folder permanently includes its contents.

In the Trash view, right-click an item to Restore or Delete it. Restore
first tries its original path. If that fails, choose a different folder in
the picker. Empty Trash asks for confirmation. Hold Shift while clicking
Empty Trash to clear the view's items immediately.

Properties lists the owner and permissions. To give an item you own to
another local user, open the General tab, choose Change Owner, enter the
account name, and select Transfer. The new owner receives the existing
owner permissions. A folder transfer applies to the selected folder, and
its children keep their current owners. Private-home traversal rules still
apply, so use a shared folder when the recipient needs to reach the item.
Cancel discards the ownership change.

Apply in the Permissions tab commits the active ACL policy. On folders,
New files and New folders edit independent defaults for future children.
In Change Icon, use Browse Images to preview an image inside the folder.
Choose Use Selected Image to apply it. Shipped Icons opens the system gallery
and Use Default restores the stock icon.
