# M36e structured JSON and JSONC Editor

The Programs launcher and `/bin/json-editor [PATH]` open the same managed
window. The left pane shows containers in document order. The right pane
shows the selected container's direct properties or indexed array items.
A scalar root appears as one editable row. Click a tree row to browse it,
or double-click a container in the table to open it. Tab switches panes.
The two panes scroll independently.

Double-click a scalar to open its type-specific form. Strings and property
names use decoded text. Numbers validate JSON's numeric grammar and keep
their lexical precision. Booleans use True and False radio buttons. A null
value, a new property or an inserted item offers a type selector. Choose
Object or Array to create an empty container and add its contents through
the same editor.

The Edit menu shares actions with the keyboard and with context menus.
Right-click a container to add a value, a property to modify or rename it,
or an array item to insert before it or move it one position. Right-click
empty space in the table to add to the current container. The root cannot
be deleted. File → New (Ctrl+N) starts an untitled empty object in memory.
Its first Save prompts for a path. New, Open and Exit offer Save, Don't Save
and Cancel when there are unsaved edits. When saving an untitled document
before leaving, the requested action continues after the file is written.
A parse, edit or I/O error leaves the current document and unsaved changes
available.

## Lossless source and tree

The editor owns the original UTF-8 bytes and a preorder arena of token
spans, parent indices and subtree endpoints. The M28e lexer reads a writable
scratch copy and reports original token offsets. Its default JSONC option
is unchanged for settings and Init. The editor selects that option only for
`.jsonc`; strict JSON rejects comments and trailing commas. JSON values may
be scalars, arrays or objects. Numeric strings are validated lexically
without rounding. Key edits compare decoded strings and reject new
duplicates. Existing documents retain their members in source order.

Operations splice the selected syntax into a candidate and parse it before
replacing the current document or changing its expansion state. The
surrounding source, including comments and unrelated literals, is retained
byte for byte. Moving an array item swaps adjacent value spans and leaves
separators and the trivia between the items at their original positions.
Comments inside a moved subtree travel with it. Removing a subtree removes
its internal contents and retains comments between members. Opening and
accepting an unchanged string or key retains the original escape spelling.

Undo restores the prior source bytes and selection. It retains source and
arena snapshots, so memory grows with document size and edit history.
Allocation failure preserves the previous document. Parsing and traversal
use no recursive calls or fixed nesting limit. Save As discards undo history
when switching between strict JSON and JSONC so Undo cannot restore a
document invalid for the new file type.

## Publication and permissions

Save requires an existing, owned native regular file, read, write and
metadata access, and VFS authorization to create and replace an entry in
the same directory. Save As to an existing file asks for confirmation and
uses the same replacement path. Saving a copy to a new name validates the
destination's syntax mode, then creates an owner-only file exclusively.
Readers with access to that file can observe a write in progress. A failed
write attempts to remove the new entry after checking its identity. The
original document is unchanged on disk and the current edits remain open.

For replacement, the editor stages complete validated bytes in an
owner-only, create-exclusive temporary file. It verifies that the staged
file and destination have the same owner, then applies the destination's
access ACL. It rechecks the destination's identity, policy and original
bytes before publication. A same-directory rename publishes the full file,
and the temporary owner cleans up on pre-publication errors.

The existing VFS rename acts on directory names. Another authorized writer
can race the final recheck and rename. The editor uses the existing syscall
ABI and native filesystem durability and failure semantics. A replacement
has a new inode identity and ordinary creation metadata. Other hard links
continue to reference the old inode. The editor follows final symlinks and
uses other backends for reads where VFS permits. Save requires a direct
native entry. Path entry is the temporary UI until the shared dialog
milestone.
