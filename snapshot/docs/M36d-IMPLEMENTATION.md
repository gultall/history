# M36d Font Viewer

Font Viewer opens from Programs, Menu search, or `font-viewer [PATH]` in
Terminal. The left pane lists installed TrueType faces, the middle pane lists
named blocks from Unicode 17.0.0 alphabetically, and the right pane displays
glyph coverage. Path entry and the editable specimen are above the panes.
Every pane owns its own scrollbar, viewport and selection. The wheel
scrolls the pane under the pointer. Page Up, Page Down, Home and End operate
on the focused pane. In the two lists, wheel, scrollbar and page scrolling
move the viewport. Up, Down, Home and End select and immediately open the
font or jump to the first code point of the selected block. The jump field
also accepts a name, a unique prefix or a
hexadecimal code point. The grid marks missing scalars and surrogates.
[Unicode data provenance](../vendor/unicode-blocks/README.md)

A cmap-only lookup reports coverage even for mapped characters with no
visible ink, such as space. The sample reports how many of
its scalars are absent. M19a's scalar-at-a-time rendering and desktop US
keyboard mapping apply. The viewer does not change any font preference.
[Application help](../payloads/commands/definitions/font_viewer.md) ·
[M19a text renderer](M19a-IMPLEMENTATION.md)

The combined M36 preview installs DejaVu Sans, DejaVu Sans Mono Regular and
Bold, and DejaVu Serif under `/usr/fonts`. Select
**DejaVuSans** in the catalog and **Emoticons** in the center pane
to see the grinning face in grayscale. The shipped faces include their
upstream license. [Font provenance](../vendor/dejavu-sans/README.md)

## Ownership and failure behavior

The window continuation owns the catalog snapshot, counted paths, text fields,
pixel staging mappings and both faces. It runs font operations on the
established 128 KiB renderer stack. The control face and selected face have
separate workspaces and caches. A proposed replacement owns its source copy
until validation completes. An open, metrics or allocation failure releases the
candidate and leaves the previous face available. The windows use the existing
managed protocol, only publishing complete frames or damage rectangles derived
from the last successful commit. The watchdog retires after the window
connection. No kernel or session authority changes are required.

Per-face budgets charge committed pages for the file, FreeType working
memory and cached masks. Preview work allows up to 8 MiB per face and the mask
cache up to 512 KiB. Oversize files and allocation failures produce a readable
error. Frame allocation failure ends the affected process with an error. The
catalog, path and sample storage grow fallibly. The grid uses 16 columns.
All three panes derive their page length from the number of complete rows
that fit.

Editor and Terminal resolve their font settings when each window opens.
Each window owns its loaded faces. The applications use the same per-face
budgets as the viewer. An invalid or unavailable regular face falls back to
JetBrains Mono NL. Terminal uses a loaded bold face only if it matches the
regular face's cell width, line height and baseline. [Font settings](../config/README.md#terminal-and-editor-fonts)

The `gultall_font_covers` entry point extends the existing native text
library and performs a Unicode cmap lookup without creating a raster.
`Font::covers` keeps the existing exclusive owner rule. No syscall or ABI
contract changed. The syscall reference and C and Rust syscall bindings remain
consistent with their unchanged call sites. M39b can replace the path field
with shared file selection, and M39c owns copying a selected character.
[Native font interface](../payloads/lib/font.h) ·
[Rust text library](../payloads/lib/text.rs) ·
[Syscall reference](SYSCALLS.md)
