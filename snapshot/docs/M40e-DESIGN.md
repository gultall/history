# M40e file associations

The packaged `/etc/file-associations.jsonc` has three independent JSONC
objects. `types` maps MIME names to readable labels, `extensions` maps
filename suffixes to MIME names, and `defaults` maps MIME names to launcher
descriptor paths. The M39a types and shipped defaults are data in this file.
Both MIME names and extensions are case-insensitive. A final dot alone or
an initial dot with no preceding basename does not supply an extension.
Classification uses the filename, with content probing deferred.

**File Associations** edits a sparse profile at
`~/etc/file-associations.jsonc`. It can add a MIME type, edit its display name
and extensions, remove a type, and set an application or **Ask each time**.
MIME identifiers are keys. To replace an identifier, remove the old type and
add the new one. Adding an extension that already belongs to another type
reassigns it. Removing a type hides its active aliases. Existing default
preferences for that MIME key are retained if it is added again.

Launcher JSONC accepts a case-insensitive `mime_types` array alongside the
existing `file_types` extension array. A legacy declaration for any alias
counts as registration for its MIME type. Unknown extensions still match
legacy registrations directly. As in M39a, descriptors that opt into file
handling can be chosen manually for other types.

Resolution tries an existing per-extension preference first, then a
registered MIME type's personal default, then its shipped handler or sole
registered handler. A saved handler that is malformed or unavailable leads to
Open With, as do ambiguous or unregistered types. Unknown extensions keep the
legacy preference and sole-handler behavior. A file without an extension can
be opened once. Open With's Set as Default edits an existing extension
exception when present and otherwise saves the MIME default or unknown
extension default.

The personal file uses the same objects. A missing entry inherits the
packaged entry. A `null` type or extension hides the packaged mapping.
A `null` default selects the shipped policy and masks any older per-MIME
preference. A string value of `"ask"` explicitly opens the chooser.
Older per-MIME preference files still apply when their MIME key has no
personal default entry. Older per-extension files remain separate and
take precedence. The UI can edit or reset an existing extension exception.

Classification and default updates publish together in a same-directory
replacement. A conditional replacement pins the prior file identity and
reports a conflict if another editor publishes first. Type edits apply only
their display-name and extension changes relative to the editor's baseline,
preserving disjoint edits already saved in another window and reporting a
conflict before overwriting a competing change to the same field or mapping.
An invalid personal document leaves the shipped type list available and directs
recognized files to the chooser until the document is repaired. File Associations
shows an owned error and disables Add Type, Edit Type, and MIME default changes
for that snapshot. Separate extension exceptions can still be edited or reset.
When File Associations selects an unreadable individual MIME default or
extension exception, it opens an owned error with Reset guidance. Dismissing
the error returns to the selected entry. Reset masks the older MIME default
with an inheritance entry or removes the extension exception file.
Open operations reread configuration and launcher discovery on each request.
Windows own their chooser snapshots until dismissal.

File Manager, Find, desktop shortcut activation through File Manager,
and the new command call the same file Open implementation. The command
looks up the caller's compositor through its session and uses a standalone
instance of the same chooser if needed. It supplies one counted absolute
path to the application after the descriptor's configured arguments.
A successful spawn completes Open. Cancellation, dispatch timeout, and
lookup or launch failures return a nonzero status.

A shell command is a terminal job leader. Returning from that command
retires the job and cancels its ordinary descendants. For command launches,
the authenticated account service starts the packaged Open helper in the
same signed-in login, outside the terminal job. Init verifies the live
origin and effective principal and rejects delegated identity transitions.
Init uses the protected service loader for the fixed helper. The caller's
executable is resolved after the helper adopts the signed-in principal.
The helper receives only session lookup and the two request endpoints. It reopens the document and descriptor and launches
under ordinary signed-in VFS, quarantine and session checks. It uses the
signed-in environment and passes the original absolute operand literally.
Login teardown revokes the helper and any launched application.

The request uses the existing authenticated account endpoint and carries
a private reply endpoint and a carrier with the payload length and bytes
already queued. The helper receives the descriptor ID and file path without
waiting, validates the counted lengths and replies after spawn. The caller bounds its reply wait
and does not automatically retry an uncertain launch. No kernel or syscall
interface changes are needed.

## File dialogs

Open and Save retain Computer and Home in the sidebar and show the
nearest three path components when there is space, with the current
folder highlighted. Click an ancestor, use Up or Alt+Up, or enter a
location. Directory-only pickers retain their existing tree.

Open starts with All Files. Select a supplied format filter with
the mouse or focus Files of type with Tab and use Enter and the arrow
keys. Filtering applies to the listing across navigation and keeps
folders available. A typed filename remains a literal selection.

Typed Save dialogs supply their default extension with the format.
An extensionless destination receives that suffix before the picker
looks for an existing file and requests overwrite consent. An
explicit extension is preserved. Editor adds `.txt`, Paint adds
`.png`, and JSON Editor adds `.json`. Editor explains UTF-8
validation failures when explicitly given a non-text file.
