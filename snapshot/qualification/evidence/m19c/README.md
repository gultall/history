# M19c implementation evidence

QEMU 11.1.3 ran with the pinned OVMF image, q35 TCG, 1 GiB RAM and
1280×800 virtio-gpu scanout. The one- and four-CPU runs used the same image.
The resident console probe was enabled with `PONDEROSA_M19B_TESTS=1`, the existing
opt-in switch for that probe. Both guests displayed the exact configured
`Milestone 19c` version on the boot framebuffer.

- `python3 tools/qualify_m19c.py --no-build build/m19c/terminal.img` passed on
  both CPU counts. The driver sends ordinary keyboard and pointer events via
  QMP and checks scanout after the existing shell runs native programs.
  [One CPU](terminal-cpu1.json) · [Four CPUs](terminal-cpu4.json)
- Both runs checked cursor movement, screen and line erasure, hidden/restored
  cursor pixels, a one-byte-at-a-time sequence, unsupported and malformed
  recovery, and default style restoration. Mixed weights and colors survived
  scrolling and narrowing. The first Terminal kept a partial CSI while the
  second presented split sequences. Resuming the first applied the remainder
  and returned to an editable shell after the child left a partial OSC.
  [Two windows](two-sessions.png) · [Styled scroll](styled-scroll.png)
- Both runs exercised the existing shell, destructive editing, history,
  independent geometry, ordinary VFS commands, rich `man` and session close.
  The plain hosted-console probe passed with its original zero feature mask.
  The ANSI probe checked unknown feature rejection, reset ordering with a full
  queue, coalescing, an invalid drain destination, destination preservation,
  native clear during a fragmented sequence, and authority after close.
- `just build` passed for the normal image. Its SHA-256 was
  `3ce49409dc0afdc55b88798d828117535d4ad19f3565e75d3cdbfb9eb53261f7`.
  The normal-image framebuffer regression on four QEMU CPUs with PS/2 input
  verified the version, exact bitmap cells for the split and controls demos,
  and the restored shell prompt and Backspace behavior. The historical M15a
  driver stopped at its blank-row assertion because the current shell prompt
  occupies that row. The focused rerun explicitly verified that prompt and
  compared the remaining ANSI pixels with the M15a fixture's reference cells.
- `just fmt lint test-terminal-grid` passed, including the configured Clippy
  matrix and eight parser/grid tests. The tests include invalid and failed
  resize allocation while keeping the old grid intact.

The full Bold face caused a pre-kernel Limine allocation failure in the initial
128 MiB guest and booted at 256 MiB. The founder directed using 1 GiB or more
for current development, so the shipped image retains both original font faces.
The shipping image contains 2,014,497 bytes of embedded VFS assets and a
2,704,976-byte stripped boot ELF in the 64 MiB FAT32 container.

Physical desktop qualification is scheduled for M20.
