# M47e · Tabs and folder views

Editor, Paint, Terminal and File Manager keep one taskbar entry per window.
Click **+** or double-click empty space in the strip to create a tab.
Click a tab to select it or its close button to close just that tab.
The arrows at the ends of a crowded strip switch tabs. Ctrl+Page Up
and Ctrl+Page Down work from the content and wrap at either end.

| Application | Open | Close | New content |
| --- | --- | --- | --- |
| Editor | Ctrl+T | Ctrl+W | Blank document |
| Paint | Ctrl+T | Ctrl+W | Blank canvas at 1× |
| Terminal | Ctrl+Shift+T | Ctrl+Shift+W | Independent shell |
| File Manager | Ctrl+T | Ctrl+W | Current folder or Trash |

Editor and Paint check each modified tab before closing a window. Cancel
leaves all pages intact, including ones already confirmed. Their File menu
commands work on the active document. In Paint, use Ctrl+= and Ctrl+- to
change magnification from 1× to 8×. Saving writes the original canvas pixels.

## Ownership and input

`payloads/lib/ui/window_tabs.rs` shares strip geometry, double-click timing,
caption bounds, pointer targets and keyboard handling. The active tab stays
visible on resize. Document applications and File Manager store inactive
pages in display order and reserve storage before replacing an active page.
Terminal retains its session collection so each background session continues
to consume output. Actual allocation, shell and handle limits apply.

Editor keeps the undo history, caret, selection, scroll and Markdown renderer
with the document. Paint keeps drafts, undo data, pan, zoom and selection with
the drawing. Switching invalidates pending clipboard targets. Save and discard
requests keep their original target while owned dialogs process parent events.

## Shell directory

With inheritance enabled, Terminal queries the originating shell over a private
endpoint when opening a tab. A shell thread answers from its live working
directory even while a child job runs. Only a send-only reply endpoint and
counted path bytes cross this channel. The shell joins the thread at shutdown.
The child tries the absolute path at startup under its own filesystem rights.
Disabled inheritance, a failed query, the 250 ms reply deadline, a path beyond
the 64 KiB channel budget or a failed directory change leaves the normal startup
directory in effect. Ctrl+Tab still cycles sessions.

## Folder views

Each folder tab owns its history, listing, watches, tree, selection, scroll,
manual positions and asynchronous work. Activating it reconciles view and
hidden-file choices for the window and checks for changed preferences.
Finish active transfers, drag gestures or conflict dialogs before switching.
Small Icons windows give priority to the address field while editing and
to the file pane when only a few rows of pixels fit. Keyboard shortcuts
remain available.

List and automatic Icons initially group folders first and use ascending
names. Disabling grouping interleaves files and folders. Name compares
ASCII-folded bytes then exact bytes. Size uses the filesystem byte count
and Date uses last modification time. The listing worker requests these
values only for the selected key. Missing values follow known ones in
either direction. Equal or missing values use ascending names. Refresh
remaps selection by item and keeps manually positioned icons in place.

For the later PNG and JPEG behavior, see [thumbnail generation](UI-METADATA.md#thumbnail-generation).
In M47e, List and Icons share the asynchronous artwork worker. PNG previews use
bounded reads (4 MiB) and dimensions (2048 per side), with identity checks
on the source. PDF and other file types have static artwork. Unsupported
or inaccessible images retain fallback artwork. No file needs to be
executed to display the folder.

[Account preferences](../config/README.md#tab-and-folder-preferences)
