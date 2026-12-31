# M19c ANSI escape support in the graphical Terminal

Terminal consumes its existing hosted output queue with one M15a parser per
window. The renderer thread owns the parser, cursor, visible grid and both
TrueType faces. The output wake worker observes readiness and signals the
renderer. It never reads or changes presentation state. Bytes from either
console write interface retain FIFO order at the record boundary. Writers
must coordinate writes that form one logical sequence.

## Supported sequences

CSI is the two-byte prefix ESC `[`. Parameters are decimal.

| Sequence | Behavior |
| --- | --- |
| `CSI m`, `CSI 0 m` | Restore regular weight, foreground 7 and background 0 |
| `CSI 1 m`, `CSI 22 m` | Select bold or regular independently of color |
| `CSI 30..37 m`, `90..97 m`, `39 m` | Select normal, bright or default foreground |
| `CSI 40..47 m`, `100..107 m`, `49 m` | Select normal, bright or default background |
| `CSI row;column H` or `f` | Address a one-based row and column |
| `CSI n A/B/C/D`, `CSI n G` | Move up/down/right/left or address a one-based column |
| `CSI 0/1/2 J`, `CSI 0/1/2 K` | Erase through the end, through the beginning, or the whole display or line |
| `CSI ?25 h/l` | Allow or suppress the focused cursor underline |
| `ESC c` | Restore default style and cursor visibility, clear and home |

Position and movement default omitted or zero parameters to one and clamp
to existing cells without scrolling. Erasure defaults to mode zero, includes
the cursor cell, preserves position and pending wrap, and fills with the
current background. Erasing an entire row clears its soft-wrap marker. Empty
SGR fields mean zero. Unsupported SGR rejects the entire command. The shared
[M15a palette](../core/src/terminal.rs) gives the graphical Terminal its
default light gray on black, including the black viewport padding.

Terminal keeps M19b's lazy wrap, CR, destructive Backspace, eight-column tabs
and LF behavior. LF homes the next row and preserves its cells when it
already exists. The bottom row scrolls and a new row is initialized in the
current background. Movement and CR cancel pending wrap. ASCII 32–126
renders directly. As of M39c, the graphical renderer decodes UTF-8 after
ANSI parsing and keeps incomplete scalars across writes, resize and native
clear. An interrupting control byte or foreground reset flushes an incomplete
scalar as U+FFFD. Malformed UTF-8 produces one U+FFFD per maximal malformed
subsequence, and decoding resumes at the following byte. Each printable
scalar occupies one clipped cell, including wide and combining characters.
Braille keeps its dot renderer. Other scalars use the configured font and its
missing-glyph fallback. Eight-bit controls, extended colors, alternate screens,
query responses and shaping are outside this subset.

The shared parser stores at most 16 unsigned 16-bit parameters and caps
CSI processing at 128 bytes. Malformed or unsupported CSI is discarded
through its final byte or the processing budget. ESC restarts CSI and
CAN/SUB cancels a partial sequence. Unsupported OSC/DCS/SOS/PM/APC strings
are consumed through BEL, ST, CAN/SUB or a 4096-byte budget. LF in a
partial sequence follows the shared parser's recovery rules. Incomplete state
survives writes and resizes. It also survives native clear/home, which
clears to black without changing the active style or visibility.

## Foreground recovery and feature discovery

Terminal advertises bit 0 at hosted-session creation. Plain hosts retain
their existing feature query and output records. The kernel uses the mask
only to report presentation features and order recovery boundaries. It
does not interpret escape sequences or own graphical terminal state.
The existing `man` feature check enables its rich renderer and pager
over the same endpoint and existing foreground input lease.

Before admitting the next foreground owner, the session orders a reset
after previously queued output under the FIFO lock. The renderer flushes
a pending UTF-8 prefix as U+FFFD, cancels partial ANSI sequences, and restores
default style and visibility at that boundary. This recovers the shell even if a
foreground program exits with a hidden cursor or incomplete OSC. A bitmap
of the gaps between queued records holds at most one idempotent reset per
gap. A full data FIFO can therefore record a boundary without allocating,
parking under the session lock or displacing output. An unsuccessful drain
consumes neither a data record nor its boundary. Separate sessions have
independent FIFOs and locks. [Hosted console ABI](SYSCALLS.md#m19b-hosted-consoles)

## Cell geometry and resources

Terminal opens the vendored JetBrains Mono NL Regular and Bold through
M19a's shared renderer at 16 ppem. It requires both faces to agree on the
monospace advance, rounded cell height and baseline. Both weights clip to
the same 10×22 cell geometry on the pinned faces. Rendering paints the cell
background before blending the foreground glyph. The focused cursor uses
the cell's foreground, with an inverted color when foreground and background
are identical. The parser and renderer remain on the userspace path. The
early-boot console, bitmap text rendering and serial diagnostics retain
their existing paths.

Each cell stores the Unicode scalar and its foreground, background and weight. A row
ring preserves those cells during scrolling. Reflow preserves occupied
cells, including colored erased blanks, significant printed spaces and
text below a repositioned cursor. New unused cells have the default
background. M19c kept the newest visible rows. M21 adds bounded scrollback through the
[Terminal scrollbar](M21-IMPLEMENTATION.md#menu-and-scrolling).
The replacement grid and frame are funded before geometry changes. On
allocation failure the previous viewport and parser remain usable and the
renderer retries on the next wake. A font open or metric mismatch fails
before the host session is created. Font mappings and partial initialization
are released by the existing owners.

Run `just qualify-m19c` for one- and four-CPU QEMU qualification at 1 GiB. Physical
desktop and ANSI integration is scheduled for M20.
