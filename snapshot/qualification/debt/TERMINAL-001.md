# TERMINAL-001 — Graphical Terminal replaces UTF-8 bytes with missing characters

**Resolved in independent M39c review of runtime `90be8c88`, 2026-12-03.** The installed Terminal and foreground cat preserved the mapped Ω scalar on screen and in saved UTF-8 bytes. Split-scalar, malformed-prefix recovery, mixed ANSI output, reflow and the native foreground record checks passed. The implementation documents one cell per scalar, including combining and wide characters. The full-budget clipboard timeout remains a separate M39c acceptance finding. [Independent review](../../MILESTONE_REVIEW.md) · [Terminal cell policy](../../docs/M19c-IMPLEMENTATION.md)

## Reproduction and cause

In graphical Terminal, run `cat` on a UTF-8 file containing `project’s`.
The curly apostrophe appears as three replacement glyphs. The file bytes are
correct. The current grid stores one byte per cell and substitutes a
replacement glyph for each printable byte outside ASCII. The shared font
renderer already accepts Unicode scalars. [Terminal grid](../../payloads/terminal_grid.rs) ·
[M19c text subset](../../docs/M19c-IMPLEMENTATION.md)

## Required at M39c

- Decode UTF-8 incrementally from the ordinary Terminal output stream and
  render supported Unicode characters. Preserve ASCII and ANSI behavior.
  Define recovery for malformed and incomplete sequences and document cell
  width and behavior for combining marks and wide characters.
- Accept UTF-8 clipboard text in graphical Terminal and deliver its bytes
  through the ordinary foreground input path. Define paste behavior for
  control characters and line breaks in the M39c clipboard design.
- In the installed guest, copy a non-ASCII glyph from Font Viewer or Editor,
  paste it into Terminal, and verify that a foreground program receives the
  original UTF-8 bytes and that Terminal displays the echoed glyph. Also
  verify output with a scalar split across writes, malformed UTF-8 followed by
  valid text, and ANSI formatting mixed with UTF-8.
