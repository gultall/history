# M39c Clipboard and application Edit menus

The graphical login session owns a volatile, MIME-based clipboard history.
Editor copies or cuts a selection through **Edit**. Paste inserts the newest
entry's UTF-8 text at the caret or over the selection when available.
Font Viewer copies the selected mapped Unicode character.
File Manager and Find offer **Copy Path**
as exact UTF-8 text and a percent-encoded local file URI. Their file Cut and
Copy commands also carry a native transfer offer. File Manager resolves that
pathname under its own VFS permissions. Copy is repeatable. A confirmed move
claims the current offer once before starting the existing transfer worker.

## File transfer representations (v1, v2 and multi-URI)

Single-item Cut and Copy publish `application/x-gultall-file-transfer`
version 1: four little-endian `u32` fields (`version = 1`, `intent` `1` copy
or `2` move, native `kind`, `path_bytes`) followed by the counted absolute
NUL-free path. When the path is valid UTF-8, the same entry publishes
`text/plain;charset=utf-8` (the exact pathname) and `text/uri-list` (one
percent-encoded `file://` URI followed by CRLF).

Multi-item Cut and Copy in File Manager publish
`application/x-gultall-file-transfer` version 2: three little-endian `u32`
fields (`version = 2`, `intent` `1` copy or `2` move, `count >= 1`) followed
by `count` records of `(kind: u32, path_bytes: u32, path: [u8; path_bytes])`
with exact total byte length. Every path must be absolute, NUL-free, and
paired with a regular-file or directory kind. When all paths are valid UTF-8,
the same entry also publishes newline-separated paths in
`text/plain;charset=utf-8` and one CRLF-terminated `file://` URI per item in
`text/uri-list`.

When pasting without a native transfer representation, File Manager decodes
every non-empty, non-comment (`#`) line of `text/uri-list` as a local
`file://` URI (rejecting malformed escapes, encoded `/` or NUL, or nonlocal
authorities) and queues them as copies. Before issuing the single one-use
`Claim` for a Cut offer, File Manager shows a scrollable move confirmation
disclosing every source path and intended destination path in the offer with
an explicit replacement warning. Cancellation or navigation before confirmation
leaves the clipboard offer and all files intact. After a successful claim,
queued items execute sequentially with per-item collision and error reporting.

Managed application textboxes support pointer drag, Shift with the arrow
keys, Home or End, and Ctrl+A for selection. Use Ctrl+X to cut, Ctrl+C to
copy, or Ctrl+V to paste. The right-click menu offers the same actions and
checks whether the clipboard contains compatible text before enabling Paste.
Cut removes selected text after the clipboard confirms publication. Paste
replaces the selection or inserts at the caret. Numeric fields retain their
digit and range checks. Path fields can still edit native filenames that
contain invalid UTF-8, and only valid UTF-8 selections can be copied as text.

Image Viewer copies the full decoded frame, including alpha. Paint copies a
canvas rectangle with its **Select Rectangle** tool. A pasted PNG stays at
native size and is composited over the canvas. A text paste opens an editable
draft. Position the draft, press Enter to apply it as one undoable edit, or
press Escape to discard it.

Open **Clipboard Viewer** from Programs or run `clipboard`. The left pane
lists entries newest first with their payload sizes and MIME types. The right
pane previews text and PNG images. Select a MIME line to inspect that
representation. Right-click an entry to delete it. Use **App → Clear** or
Ctrl+Shift+K to empty the history. Set the retained count separately from
**Menu → Preferences → Clipboard** or run `clipboard-preferences`.
Copy and Cut publish an item even if its bytes duplicate an earlier entry.
Paste always queries the newest remaining item. The session retains the
history through launcher restart and lock. The compositor suspends access
during trusted authorization and lock handoffs, invalidates outstanding
reads, and retires staging. Logout ends the history. Graphical `runas`
windows share the login session clipboard with the ordinary desktop.

Graphical Terminal accepts valid UTF-8 through **Edit → Paste**, Ctrl+V or
Ctrl+Shift+V. Its default policy rejects line breaks, even one trailing
newline. Ctrl+Alt+Shift+V allows them in the current paste. Open
**App → Settings** in Terminal, check **Allow command-like pastes**, and
choose **OK** to save that choice for all Terminals in the login session.
Cancel discards edits. Escape, tabs and other controls remain invalid.
An admitted paste reaches the foreground
program through ordinary console input. The shipped `cat` flushes each
successful console-input read so a pasted glyph is displayed immediately.
The interactive shell inserts a complete paste as one editable block and
still requires keyboard Enter to submit it.
[Hosted console paste](SYSCALLS.md#m39c-hosted-console-paste)

## Session ownership and wire contract

The compositor admits a private exchange from a managed window's update
capability. Setup carries the dedicated reply endpoint and a 64 KiB
packet size. The response carries a private request endpoint and no pixel
surface. Each direction has one packet slot. The client serializes requests
with an absolute action deadline. The desktop window continues to use its
own events and watchdog. Exchange shutdown releases staging; an unacknowledged
Commit or move claim has an uncertain result. Clients discard stale results
and leave a Cut's source intact without acknowledgment.

The exchange header follows the desktop v1 envelope. Its three payload words
are operation, request ID, and argument for a request, and request ID, signed
status, and zero for a reply. Each item stores one or more representations in
ascending canonical MIME order. A representation is a little-endian u64 MIME
name length, u64 byte count, the MIME name and its counted bytes. The
compositor charges these bytes and the stable u64 item identity to the
history budget. Oversized items fail before staging. A separate allowance of
the same size funds one staged item. The staging deadline is five seconds
from Begin. Allocation and validation of incoming items occur outside the
history lock. The reserved staging slot remains occupied until an in-flight
allocation or validation releases its storage, even if Clear cancels it.

Append carries the next exact offset and the corresponding bytes. Commit
checks that all representations fit and transfer completed before assigning
an identity or evicting anything. Query takes NUL-delimited preferred MIME
names and returns item ID, revision, byte count and MIME name for the first
match. Read takes item ID, revision, offset and MIME name, and returns the
same revision and offset, the chunk count and exactly that many bytes.
List takes a newest-first index, expected revision and representation
cursor and returns revision-bound metadata pages. Stable IDs do not depend
on which position an item occupies in the history. Drop and one-use file
move claims compare identity before removal. The history lock serializes
revision checks, publication, removal, and suspension. IPC sends and waits
take place outside it.

## Preferences

The version-1 defaults ship in `/etc/clipboard.jsonc`. Machine preferences in
`/data/etc/clipboard.jsonc` overlay those defaults. Account preferences in
the authenticated login home at `~/etc/clipboard.jsonc` overlay the machine
values. The defaults are four retained entries, a 64 MiB history budget and
line breaks disabled for Terminal paste. The budget takes effect on the next
login. The Clipboard applet saves the entry count as a personal override.
Terminal Settings saves the paste option in the same personal settings
file through the compositor. Clipboard contents remain volatile.
