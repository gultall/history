# Shared graphical dialogs

The statically linked `gultall_ui` library provides file pickers and message
boxes. Editor, Paint, Image Viewer, Font Viewer, JSON Editor, Appearance, File
Manager and Find use the owning application's compositor client. The application
thread drives its owned dialog through the existing window protocol and uses
its ordinary filesystem grants.

## File selection

Open and Save start in the current document's folder when available, with Home
and Computer as navigation shortcuts. The folder pane lists directories first.
Use Back, Forward or Up, edit the location field, or double-click a folder to
navigate. The Open and Save list shows Name, Size, Type and Modified. Size
and timestamps come from the VFS for visible rows and use the caller’s
metadata permissions. Use Tab
to move between controls and the arrow keys to select rows. Open and Save accept
a file name, an absolute path or a path starting with `~/`. Relative names use
the browsed directory. A selection carries counted path bytes, including spaces
and filenames that came from a directory listing.

Find's Browse button chooses a directory for the editable Start in field.
File Manager uses the directory picker for Copy To and Move To. Change Icon
uses a picker restricted to regular files directly inside the folder. File Manager
validates the basename and decodes the image from a no-follow open before preview
and again when applying the icon. Shipped Icons remains an application gallery of
stable icon IDs. Appearance Browse changes only the draft path until Apply.
Screenshot automatically allocates its output filename.

Save opens an explicit overwrite question for an existing regular-file
destination. No is the default. Escape dismisses the overwrite question and
returns to the filename. Escape from the picker or Close on its title bar cancels
the picker. Cancelled selection leaves the application document and filesystem
unchanged. The picker checks the VFS under the caller's authority and passes a
path and explicit overwrite intent. Selecting a path leaves the target intact.

Editor and Paint use the existing exclusive create operation when a new
destination was selected. If another process creates the name in the meantime,
the save fails with the collision and can be retried through the picker.
They require an existing regular-file open for an approved replacement and
retain their current in-place write and truncate behavior. Existing document
buffers and paths stay owned by the application on failure. JSON Editor
captures the destination's contents before asking about overwrite. It retains
its own original-document and destination conflict checks, permission policy
and staged publication. A selected path can change before the application
performs its authorized open, write and rename calls.

The dialog owns fallibly grown directory names and rows, the edit fields and its
private frame mappings. Directory listing uses a counted VFS enumeration for
each folder and grows storage with the entry count. A failed navigation retains the
previous usable listing. Listing runs on the owning UI thread and renews both
window leases between returned entries. One slow or stalled filesystem call
can still delay that window. Limits on native pathname and component length
come from the VFS. Other applications keep their own connections and continue
to receive input.

## Message boxes

The API accepts a title, text lines, an icon, a standard button set and a
default from that set. Information, warning, error and question use stock-style symbols. The
button group is centered, with the keyboard default shown by its focus outline. A result distinguishes dismissed, cancelled and
explicitly selected choices. Enter uses the focused choice while Tab and Left
or Right move focus. Escape, title-bar Close and parent retirement yield dismissal. Paint confirms New with Discard and Cancel.
Editor uses a standard error message after a failed file operation. JSON Editor
uses Save, Discard and Cancel for unsaved changes, and File Manager confirms
permanent deletion. Resource Monitor uses the shared confirmation for ending
a process and a warning with only OK for protected Init.

The application keeps document state on the window continuation and calls the
dialog without holding a parent state borrow. The compositor reserves input for
the owned dialog, restores focus through the normal window policy and retires
orphaned descendants. The shared runner uses the existing serial configure,
frame damage, watchdog and heartbeat mechanisms. It frees the dialog's frame
mappings and connection on dismissal, error or completion. Application-level
dialogs are scoped to the owning window. The compositor's session security
dialog retains its separate shell protocol.

## Qualification

`just qualify-m39b SYSTEM ENROLLED OUTPUT --accel kvm` drives the installed guest
through QMP input and checks scanout and saved VFS contents. Use
`--workflow` to repeat a single scenario. `just test-ui` runs focused host
checks for path handling and message dismissal. The independent boot-time
comparison follows the [standard procedure](BUILD-QUALIFICATION.md#boot-time-comparison).
