# M15a text-terminal contracts and focused design review

This implementation is submitted for independent review, not accepted. The
source-font decision is already founder-approved in ARCHITECTURE.md. No PTY,
graphical terminal, terminal input protocol or new syscall is introduced.

## Placement and ownership

`core::terminal::Parser` consumes a byte and produces a semantic action; it has
no framebuffer, allocation, scheduler or process dependency. M19c can reuse this
parser while supplying a graphical renderer and its own terminal instance. The
current single terminal parser lives inside the existing `Text` renderer in
`kernel::framebuffer::OUTPUT`. Cursor, styles, pending erasure/scroll work and
pixels have the same owner and framebuffer lock. The ordinary call-0 stream
enters `terminal_write`; diagnostic formatting enters the original `write`.
Diagnostics use the original bitmap font, white on black, and shared coordinates,
without feeding or resetting an incomplete userspace sequence or SGR state.
Serial still receives original bytes (with the existing destructive-BS encoding)
and independent bounded UART failure handling. It is never parsed in the kernel.
Boot/splash/status rendering retain their original font and paths.

The focused placement review favors keeping the existing kernel renderer for
this milestone: moving it to userspace would require the graphics/authority
contracts of M16–M19c. A shared reusable parser avoids putting process-owned ANSI
state in syscall dispatch. No separate special-purpose demo sink exists.

No lock is held over an entire write, erasure or scroll. A lock interval performs
at most a glyph/cell clear/cell copy plus removal of a 12-pixel cursor underline.
The existing WC fence precedes every unlock; the RAM shadow stays authoritative
for reads, including saved cursor pixels. All writers drain pending work before
changing cursor or style. Erasure stores its background color when requested;
scrolling copies actual rendered pixels, retaining regular/bold/color attributes.
No allocator, task, VM, or serial lock is acquired under the framebuffer lock.

Concurrent writers may interleave bytes, including sequence bytes; callers must
coordinate when they require logical-message atomicity. This preserves the
existing console concurrency contract. Diagnostic output does not become ANSI
parameters, though it can move the shared cursor between terminal bytes. Terminal
state persists after process exit, as required for terminal-owned state. Consumers
must restore styles/visibility; a killed application can leave them changed.

## Byte-stream subset

All coordinates below are cells in the unchanged 12x16 grid, with complete cells
only; right/bottom partial pixels are outside ANSI erasure/cursor addressing.

| Sequence | Behavior |
| --- | --- |
| `CSI m`, `CSI 0 m` | Default style: normal weight, foreground 7, background 0 |
| `CSI 1 m`, `CSI 22 m` | Bold / normal weight, independently of color |
| `CSI 30..37 m`, `90..97 m`, `39 m` | Normal / bright / default foreground |
| `CSI 40..47 m`, `100..107 m`, `49 m` | Normal / bright / default background |
| `CSI row;column H` or `f` | Absolute cursor position, 1-based |
| `CSI n A/B/C/D` | Relative up/down/right/left, clamped, never scrolls |
| `CSI n G` | Absolute 1-based column |
| `CSI 0/1/2 J` | Erase cursor-to-end / beginning-through-cursor / whole display |
| `CSI 0/1/2 K` | Same ranges within current line |
| `CSI ?25 h/l` | Show/hide a steady underline cursor (underlying RGB bits inverted) |
| `ESC c` | Reset parser/style/visibility, clear black and home |

CSI is `ESC [`; only its 7-bit encoding is supported. Omitted/zero movement and
position parameters mean 1; omitted erase mode means 0; empty SGR fields mean 0.
Coordinates clamp to the visible grid (and below splash-reserved rows while
startup owns them). Erasure includes the cursor cell, leaves the cursor and style
unchanged, and fills with spaces in the current background. Unsupported SGR
parameters reject the **whole** SGR, avoiding interpreting extended-color operands
as unrelated color codes. The palette is explicit in `core/src/terminal.rs`.
Default colors match conventional ANSI white (170 gray) on black. SGR reset does
not clear, home or change cursor visibility.

Lazy wrapping preserves the existing editor: writing the last column leaves the
cursor logically just past it; the next printable cell wraps and scrolls if needed.
Movement/positioning cancels that pending wrap. CR homes the current row. LF keeps
the preexisting console behavior: home the next row and clear it; bottom LF
scrolls upward. Thus LF is deliberately newline rather than strict VT index.
Backspace destructively clears the predecessor, crossing a wrapped row, without
reverse scrolling. HT writes four spaces, as before (not VT tab stops). These
compatibility choices preserve shell history/editing. Printable ASCII 32–126 is
supported; other printable bytes render `?` individually, without UTF-8 decoding.
Other C0 controls are ignored except ESC, CAN/SUB and string BEL termination.

Malformed CSI is discarded through a final byte or a 128-byte budget; it stores
at most 16 u16 parameters. Numeric overflow, excess parameters, intermediate
bytes and unsupported private modes invalidate the whole sequence. ESC restarts
an incomplete CSI; CAN/SUB cancels any sequence. OSC/DCS/SOS/PM/APC strings are
ignored through BEL or ST (`ESC \\`), or 4096 bytes; no title/clipboard action is
performed. Budget expiry returns to ordinary text; remaining input can therefore
be visible. An incomplete sequence persists without allocation or timeout until
completion/cancellation/restart/budget expiry. Unknown ESC commands consume their
following byte. This is a documented subset, not full VT/xterm compatibility.

Native call 44 still clears the complete visible framebuffer to black and homes
it; it preserves ANSI parser/style/visibility. It cancels pending rendering work.
No descriptor, register, error, clobber or pointer-validation contract changes.
Both language libraries document the changed call-0 stream semantics.

## Font and resource behavior

Source: JetBrains Mono NL v2.304, Regular and Bold, vendored with OFL attribution,
source hashes and generator pins. The build rasterizes grayscale masks with
Pillow 12.3.0 / FreeType 2.14.3, BASIC layout, 14 px, x=2, common baseline y=13.
Each ASCII glyph occupies exactly 12x16 pixels; the generator rejects clipping or
missing glyphs in either weight. Runtime rendering blends coverage with palette
foreground/background and packs through the existing validated RGB layout.
No runtime TTF parsing or ligature substitution occurs. The generated masks are
part of read-only kernel image data. `core/build.rs` regenerates from vendored
inputs offline and fails clearly on a tool/hash mismatch.

No runtime allocation is added: parser values, cursor backup (48 bytes), tab
count and pending ranges live in `Text`. Display dimensions derive from the
validated firmware layout; there is no fixed maximum terminal population/grid.
Shadow allocation failure retains the established direct-renderer fallback;
there is no new resource-exhaustion or partial-initialization path. Pixel tests
exercise 16/24/32-bit packing, padding, coordinate clamps, overlays and scrolls.

## Demonstration and physical qualification

`just qualify-m15a` boots a normal image, executes native `/bin/ansidemo` from the
init-started shell, and compares real framebuffer captures. It checks each ANSI
color, both font weights, controls, fragmented/malformed/unsupported input,
scroll attributes, hidden/restored cursor, prompt recovery and M14 regressions.
`ansidemo font` displays every supported character and the ambiguous/punctuation
sample in both weights; `ansidemo palette`, `controls`, `scroll`, `cursor`, `split`
are independently repeatable. `incomplete` deliberately leaves CSI state across
program exit; `recover` sends CAN before restoring defaults/visibility.

For the ThinkPad, build/prepare the normal USB image using the established
hardware tooling, record hashes and use the built-in keyboard through init's
shell. Run all the demo modes; assess actual readable regular/bold distinction,
clipping, punctuation and `0O 1Il {} []` at native resolution. Confirm cursor
hidden for three seconds then visible for three seconds. Run `recover` after
`incomplete`, and verify history, wrapped Backspace, files, environment/PATH,
`now`, startup version and failure diagnostics per M14. Record photos/results
and image identity; QEMU and glyph-bounds checks do not qualify panel readability.
The founder subsequently confirmed ThinkPad validation after the supplied
checklist; see [the physical report](../qualification/evidence/m15a/physical/founder-confirmation.md).
This is founder-reported physical evidence; independent milestone acceptance
remains pending. No additional physical measurements or photographs are inferred.

No blocking debt condition in ALLOC-002, FS-002, HANDLE-001, API-001 or ENV-001–003
is reached: this milestone adds no IPC population, filesystem sharing, handle
population, environments or API removal. Earlier console/history/startup findings
are independently closed; targeted regression coverage preserves those behaviors.
No debt is declared closed by this implementation.
