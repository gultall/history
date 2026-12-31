# M36h Screenshot

## Source state

The preview implementation and guest driver originated in `c5a1c4d5`
from accepted M36b. The founder approved integrating Screenshot after
M36f, ahead of M36g Desktop Appearance.

## User operation

Choose **Screenshot** in Menu → Programs, search for it in Menu, or press
Print Screen. The launcher and any earlier shell confirmation are dismissed
before capture. The desktop shell reports the saved `~/Screenshot-…png`
path or the capture or save error. Screenshots include the cursor and
composited taskbar. Use Image Viewer to inspect the captured file.

Screenshot uses UTC for `Screenshot-YYYY-MM-DD-HHMMSS.png`. If the RTC is
unavailable, the name uses a boot-monotonic label. Exclusive creation and
a numeric suffix resolve collisions in the authenticated home, including
same-second captures. The original login environment supplies the counted
home path. The saved file follows normal VFS permissions and inheritance.

## Capture and save contracts

An installed authenticated session's compositor owns the Print Screen
gesture. The input worker routes a plain key press to its attached shell.
The Security dialog, lock handoff and Alt+Tab retain their input priorities.
The authorized system descriptor registers Screenshot as a desktop shell
action. The ordinary Programs, search and Quick Launch paths resolve that
same action.

The private role request carries the current input epoch. The compositor
requires the init-admitted role, an authenticated session, a matching epoch
and popup-free normal shell presentation. The role worker funds one request
under the existing output-frame capacity and wakes the renderer. Once the
expected shell frame reaches scanout, the renderer copies the complete
output to the private destination outside the scene mutex. Ownership
moves back only if the capture sequence and authorization remain valid.
The bounded role stream sends dimensions and ordered BGRX byte chunks.
The receiver validates the complete range before transferring ownership
to the shell's VFS worker.

The VFS worker converts BGRX to RGB and encodes PNG with the existing
vendored LodePNG. The file handle pins the exclusively created inode while
handling short writes. After a write error, cleanup attempts to truncate
that handle and retains the reserved name. The reservation may be empty or
contain a partial prefix after I/O failure or interruption. A subsequent
attempt chooses a distinct name. Allocation, transport, timing and write
errors are reported through the shell notice. The VFS worker serializes
saves and the shell queues subsequent actions until the worker is available.
The compositor owns no encoder or VFS writes.

The screenshot operations extend the private compositor/shell protocol in
`payloads/shell_protocol.rs`. They use the existing kernel IPC, memory,
clock and VFS contracts, so the syscall reference and C and Rust wrappers
already specify the calls used by the implementation.

## Qualification

- `just --tempdir /tmp fmt`, `git diff --check milestone_36b...HEAD`, and
  the configured freestanding Clippy checks for the compositor, desktop
  shell and M17 compositor variant passed.
- `just --tempdir /tmp test-window-policy test-card-games` passed 45
  compositor, 15 shell and 20 game tests. Focused cases include stale
  and unauthorized capture, Security filtering, filenames and RGB PNG
  output. `cargo test -p gultall-core --lib
  ps2::tests::transitions_extended_printscreen_pause` passed.
- `SOURCE_DATE_EPOCH=1795737600 python3 tools/gultall.py build --system
  --system-image build/gultall-m36h-final.img` built and checked the
  installed image. SHA-256
  `f92ce8702dedf11cc2473380648fa196692a7a3efa7504e5d97ecdef1ea88773`.
  The packaged version and launcher descriptor matched their sources.
- `python3 tools/qualify_m36h.py build/gultall-m36h-final.img
  /tmp/m36a-smoke-__mo3ygs/fixture.img build/m36h-final-verified --accel kvm
  --viewer-elf build/image_viewer.elf` passed.
  The startup display showed **Build M36h (2026.11.27)**. Alice invoked
  Screenshot through Programs and search, then pressed Print Screen twice
  in quick succession. After logout, root invoked Screenshot through search
  and Print Screen. All six files had distinct names within their account,
  decoded as 800 × 600 and matched the original overlapping Terminal and
  Editor desktop, including taskbar pixels. The two launcher results under
  Alice and two results under root reopened in native M36c Image Viewer with
  matching sampled pixels. The separately built M36c ELF with SHA-256
  `201b2f5899f07b58d68054aacab95a3a7cb710c8269240546840609384eb5138`
  was staged only in disposable test media. The opened image captures
  preserve their original path and visible dimensions.
- The same guest driver with output `build/m36h-denied-verified` and
  `--accel kvm --deny-home` passed. The user received **Save failed**
  and **Permission denied**, and the denied home contained no new screenshot.

[Boot splash](../qualification/evidence/m36h/version.png) ·
[Alice capture 1](../qualification/evidence/m36h/alice-1.png) ·
[Alice capture 2](../qualification/evidence/m36h/alice-2.png) ·
[Rapid Print Screen 1](../qualification/evidence/m36h/alice-print-1.png) ·
[Rapid Print Screen 2](../qualification/evidence/m36h/alice-print-2.png) ·
[Alice Viewer 1](../qualification/evidence/m36h/alice-viewer.png) ·
[Alice Viewer 2](../qualification/evidence/m36h/alice-viewer-second.png) ·
[Root Viewer 1](../qualification/evidence/m36h/owner-viewer.png) ·
[Root Viewer 2](../qualification/evidence/m36h/owner-viewer-second.png) ·
[Permission denied](../qualification/evidence/m36h/permission-denied.png) ·
[Guest serial](../qualification/evidence/m36h/serial.log.gz)

The [DESKTOP-008](../qualification/debt/DESKTOP-008.md) implementation
has installed QEMU evidence. The founder accepted the app with the
physical Print Screen check on the ThinkPad P16 Gen 2 still open.
