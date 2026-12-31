# M40f Markdown editing and preview

Editor selects the initial preview state from the final path component,
using the same case-insensitive Markdown suffixes as the installed MIME
registry. Opening another document clears the previous preview and its
scroll position. Save As detects a change into or out of the Markdown
suffixes. View → Markdown Preview can toggle the pane for any UTF-8
document. The source keeps its existing format, buffer, Undo history,
clipboard, caret navigation, file dialogs, and save and discard semantics.
The preview owns independent scrollbars. Wheel input follows the pointer.
The bottom bar pans wide tables and code while ordinary prose stays wrapped.

## Parser and layout

The freestanding adapter embeds the pinned [MD4C port](../vendor/md4c/README.md)
with pipe tables and task lists enabled. It emits borrowed, counted parser
events and decodes named entities through MD4C's entity table. The renderer
converts these events to owned, styled glyphs and indexed rows. It wraps
prose at the pane's actual text width. Code preserves line breaks and tabs.
Table cells share a measured column width across their rows. The view
draws only intersecting rows and horizontally visible glyphs.

HTML arrives through MD4C's HTML events and is drawn literally. The preview
shows image alt text and underlines links. It prefers the configured static
Bold, Italic and Bold Italic faces with matching fixed-cell geometry. Each
face owns its cache on the Editor thread. If a style face is unavailable
or lacks the glyph, the preview synthesizes the missing attributes. For
combined emphasis it tries Bold Italic, Bold with slant, Italic with
thickening, and finally Regular with both. The fixed-cell layout and
line wrapping are independent of the face selected for painting. Links
are display-only. The native
layout and clipped drawing live in a shared module for use by the future
[Gultall Help Center](../qualification/debt/DESKTOP-040.md). The viewer can supply structured content to the layout
rather than passing an ELF bundle through the Editor parser. The existing
strict manual grammar, validators, and terminal renderer retain their
separate implementation.

The parser uses independent native mappings for its scratch allocations.
Resize keeps the old allocation if replacement fails. The adapter's sort
uses an in-place bounded-stack heapsort, and label lookup uses binary
search. Parser cleanup runs on allocation and callback failure. The
preview's 16 MiB source budget leaves room for growth in MD4C's 32-bit size
and signed mark indices. The limit applies to preview snapshots only.
The renderer's collections grow fallibly and report exhaustion without
changing the source document or its history.

## Update ownership

The Editor thread copies the two parts of its gap buffer into one owned
snapshot. At most one preview worker per Editor instance owns a snapshot
and builds a layout. Changes arriving while it runs coalesce into a single
next update, including changes in pane width. The previous layout remains
visible while a replacement is prepared. New documents and preview
toggles invalidate previous work and request cancellation. Workers poll
in the parser and renderer, publish completion with release ordering,
and wake the Editor through its existing local event channel. The Editor
joins before taking the result or destroying shared storage. No worker
borrows the document, the window surface, or a font. A failed update
displays a preview diagnostic while keeping source editing available.

The port uses existing mapping, native thread, IPC, and graphical interfaces.
The syscall reference and C and Rust wrapper contracts continue to apply.
