# Hex Editor

Open **Menu → Programs → Hex Editor** or run `hex-editor [PATH]`.
**File → Open** accepts any regular file. Try `/bin/cat`. The first
four pairs should read `7F 45 4C 46` and the ASCII column should show
`.ELF`. Dots stand in for bytes outside printable ASCII.

Click a byte in either pane. The brighter outline indicates the active
pane and both panes highlight the same range. **Tab** changes pane.
Type a pair of hex digits or a printable ASCII character to overwrite
the outlined byte, even with a selection. The first digit is a preview.
Escape or navigation cancels it.
Gold bytes differ from the last saved version. **Ctrl+Z** reverses one
edit, including a whole paste. The window shows a star and **Modified**
while any bytes differ from the saved copy.

Use the wheel or scrollbar to browse. Arrows, Page Up/Down, Home/End
and Ctrl+Home/End move the cursor. Shift extends the selection. The grid
reflows to fewer bytes per row when narrowed.

| Action | Keys | Input |
| --- | --- | --- |
| Find hex | Ctrl+F | Pairs such as `7f454c46` or `7F 45 4C 46` |
| Find ASCII | Ctrl+Shift+F | Exact, case-sensitive printable ASCII |
| Find next | Ctrl+N | Repeat from the next byte, wrapping once |
| Go to offset | Ctrl+G | Zero-based decimal or hexadecimal with `0x` |
| Copy or paste | Ctrl+C or Ctrl+V | Hex text in Hex, printable text in ASCII |

Press Enter to submit a query or Escape to cancel. Copy arbitrary bytes
through the Hex pane. Paste starts at the lowest selected offset and
must fit entirely. Editing never inserts or deletes bytes. Empty files
can be inspected and copied with Save As.

## Ownership and failure handling

The managed window owns the current bytes, a saved snapshot and an undo
log of overwritten ranges and their old bytes. Memory use grows with file
size and edits. Reads, searches and writes are synchronous and large files
can delay input. The window allocates a replacement document before
switching and reserves undo storage before modifying bytes. Clipboard
traffic uses the existing asynchronous text transfer and invalidation
on input, so a late paste cannot edit a new selection or document.

**Ctrl+S** and **Ctrl+Shift+S** share the [JSON Editor publication
policy](M36e-IMPLEMENTATION.md#publication-and-permissions) and the
[shared file picker](M39b-IMPLEMENTATION.md). Replacing an existing file
requires a writable, owned native regular entry and directory mutation
rights. A new name gets owner-only access and defaults to a .bin suffix.
A cancelled dialog, stale contents or failed write leaves the original
and the unsaved edits available. The final name check and rename are
separate operations. Another authorized writer can race them. Hard links
continue to refer to the previous inode.

## Qualification

Run `just test-hex-editor`, `just build-system` and
`just qualify-m47c build/gultall-system.img build/m47c --accel kvm`.
The driver boots a disposable live image, checks the release, opens the
editor from Programs, navigates an ELF header, tries a protected save,
edits a binary copy and checks the result and source through Terminal.
