# M19a shared TrueType rendering

The native font library runs inside the application. Font Demo chooses the
system default or a named VFS font and paints its own XRGB8888 pixels. It sends
them through the existing managed surface transaction. The compositor resolves
its own chrome font and draws window titles, Menu and taskbar labels at 13 ppem
inside their existing clip rectangles. The close glyph is a bitmap control icon.
The specimen uses dark content and high-contrast type at 14, 18 and 28 pixels.
Early splash, diagnostic and framebuffer terminal rendering retain their
bitmap paths.
[GUI palette and ownership](../gui_mockups/GUI-DESIGN.md)

## Rasterizer and license review

The port uses FreeType 2.15.0 under the FreeType License. FreeType provides
TrueType outline and composite glyph processing, grayscale rasterization,
and caller-owned memory hooks with recoverable failures. It can build
without host libc, a kernel font interface, or a native GPU driver. The
pinned build selects the base, SFNT, TrueType and smooth modules. The port
disables TrueType bytecode, automatic hinting, variable axes, embedded
bitmaps, color layers, SVG and compressed wrappers. The port clears the
native hinting and COLRv1 macros derived by the upstream config header.
The font shim checks those effective macros at compile time and uses both
FreeType no-hinting flags so the driver keeps hinting disabled for tricky
faces. The platform shim provides limited freestanding functions and a
continuation-local SysV jump buffer for FreeType's cmap validator. The vendored archive is unchanged.
[FreeType port and attribution](../vendor/freetype/README.md)

The ramfs seeder installs unmodified Liberation Sans Regular 2.1.5 and JetBrains
Mono NL Regular v2.304 under `/usr/fonts`, along with both SIL OFL 1.1 notices and
the FreeType License. The latter face also supplies the source for the console's
generated regular masks. An application can open any accessible TrueType file
by path through its own VFS context.
[Sans font source and license](../vendor/liberation-sans/README.md) ·
[Mono font source and license](../vendor/jetbrains-mono/README.md)

## Font selection

- `/etc/fonts.jsonc` defines the shared UI default with `version: 1` and an
  absolute `default_font` path. `Font::open_default` opens that font with the
  caller's work and cache limits.
- `/etc/compositor.jsonc` holds compositor settings. Its optional absolute
  `font` path overrides the shared default only for the compositor. A missing
  compositor configuration or absent override inherits the shared default.
  A rejected configuration, unavailable font, allocation failure or unsuitable
  chrome face logs a diagnostic and selects the built-in bitmap.
- Both configurations use the native JSONC tokenizer shared with init. They
  accept a flat object with optional comments and trailing commas and reject
  unknown or duplicate keys. The limit is one 4 KiB page per policy file.
  The compositor reads these settings when its process starts. An app using
  `open_default` resolves the current shared setting on each open.
- `FontFiles::read` snapshots regular `.ttf` paths under `/usr/fonts` in
  directory enumeration order. Fonts remain fallible to open because files
  can be removed, replaced or malformed. Catalog storage grows fallibly.
- Font Demo starts at **System default** and uses the catalog for the named
  choices. Click the dropdown or press Enter or Space, then use the mouse or
  Up/Down and Enter to select. Arrow keys scroll a longer list. Escape, a
  click outside, and loss of focus dismiss it. A failed choice keeps the
  last specimen and displays an error. If the shared default is broken at
  startup, the demo starts with the first face it can open and shows the error.

## Native interface

`payloads/lib/text.rs` builds as `gultall_text`, a Rust userspace library over
the native FreeType port. `payloads/lib/font.h` documents the lower-level C
interface. A font has one exclusive owner. Independent font instances have
independent caches, allocators and FreeType objects. Operations use a native
thread with a 128 KiB stack. Font Demo starts such a thread through the
existing thread API and joins it from the entry continuation. FT's
composite glyph recursion and grayscale raster scratch use this stack.

- Open pins a regular VFS file, sizes a fallible committed copy, reads
  positional chunks and closes the file. The face retains the private copy
  until destruction. As with other VFS reads, callers that require a coherent
  version must avoid concurrent writes to the source. A concurrent truncate
  can produce a malformed-font result.
- A caller selects a positive integer ppem up to 65535. Y increases down
  the destination, so a glyph bearing above the baseline subtracts from
  the baseline Y. Metrics and advances are signed 26.6 pixels, including
  the negative descender. On a monospace face, a grid can choose the rounded
  advance of a known glyph as its cell width. Round ascent and descent out
  from the baseline as needed for cell height. `Surface::draw_line` keeps
  a fractional pen and rounds each glyph origin down to a pixel. The
  single-glyph API allows a terminal to pass explicit cell origins.
- A caller can measure or draw a UTF-8 line. Lines use one Unicode cmap
  lookup per scalar. Glyph zero supplies both the advance and the image
  for missing scalars, and callers can detect a missing glyph or count
  them in a line. Printable ASCII is the initial qualified repertoire.
  Other individual scalars supported by the font, such as precomposed
  `é`, can render. Initial layout has no shaping, bidi, kerning, combining
  behavior, fallback, color emoji, or paragraph handling.
- The reusable surface operates on a caller-owned slice and clips to its
  width and height, including with negative bearings, partially offscreen
  text and a padded row stride. It blends 8-bit grayscale coverage into
  XRGB8888. A failed draw can leave an already-painted prefix in that
  private buffer. The caller controls when the buffer is submitted.
- The font reports VFS errors unchanged. A rejected or unsupported font
  or outline returns `-74` (EBADMSG), invalid size or surface geometry
  returns `-22` (EINVAL), a representation or raster limit returns
  `-75` (EOVERFLOW), and failure to commit or charge an allocation returns
  `-12` (ENOMEM). A font can still be used after an individual glyph
  operation fails. A failed open discards its partially initialized state.

## Memory and lifetime

The working limit covers the file, the FreeType heap and its transient
bitmap. Each native allocation charges whole committed VM pages and
carries an aligned header with its exact release interval. Resize keeps
the original allocation on failure. A separate byte budget caps the
move-to-front glyph cache, keyed by face instance, ppem and glyph index.
Each retained glyph charges its whole mapping and has an owned copy of its
mask. Least recently used masks are released before admitting a new one, and
callers can release every cached mask while retaining the face. A glyph
larger than the cache budget can use FreeType's transient slot directly.
The Rust mask borrow prevents any subsequent font operation until the
borrow ends. Font Demo uses a 2 MiB working limit and a 128 KiB cache. It
rasterizes a replacement specimen in private staging on selection. It submits
new surface contents when the selection, dropdown state or window geometry
changes. While the content is static it sends the existing client heartbeat
so the connection stays live without resubmitting the surface.

Page-per-allocation is the initial policy. It makes VM commitment and
reclamation explicit, at the cost of at least one page per retained glyph.
There is no fixed global face, glyph or process count. The Font Demo's
specimen has fixed layout. Shrinking clips it and expanding exposes more
background. The compositor warms printable ASCII at 13 ppem on its renderer thread.
It allocates a separate 2 MiB working budget and a 512 KiB cache, and accepts
chrome glyphs up to 2 KiB each so every warmed glyph fits in one cache page.
Repaints reuse those cached masks without holding the scene lock.

The demo's connection watchdog remains live until the
connection retires, and its synchronization objects remain owned until
the watchdog exits.

These paths use existing VM, filesystem, thread, process and IPC calls.
The kernel seed adds only directory and file data. The living syscall
reference and native C/Rust wrappers describe the calls and layouts used
here, so this change requires no ABI or binding edits.
[Syscall reference](SYSCALLS.md)
