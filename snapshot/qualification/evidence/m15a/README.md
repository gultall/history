# M15a implementation evidence

2026-11-16. Runtime/tool source `543302cd50f96dffe2ad4a8eb01b41863932fad3`;
subsequent commits change documentation/evidence only. Automated results below
are implementation-agent validation, pending independent review. **Physical
ThinkPad validation is now founder-confirmed** after the supplied review checklist;
see [the physical report](physical/founder-confirmation.md) for the exact statement,
scope and evidence limits. Generated manifests/results retain their original
capture-time status; they do not represent this subsequent founder report.

Executed from the repository root:

- `just test`: 45 Rust core tests and 44 Python tests pass.
- `just fmt lint`: formatting and every configured freestanding/host Clippy
  profile pass, including both language libraries and qualification payload build.
- `just prepare-m14-hardware build/m15a-hardware`: builds the complete OS three
  times for unchanged echo, intentional startup failure, and shell. Uses the
  existing preparer; all contain authoritative **Milestone 15a** version data.
  Final preparation ran serially after lint and from a clean source worktree.
- `just qualify-m15a`: normal system rebuild, then one-CPU virtio and four-CPU
  PS/2 (HPET off), 128 MiB, 1920x1080. Both pass native ANSI/control/font/scroll/
  cursor/recovery plus shell/files/environment/PATH/clock/error regressions.
- `just qualify-m14-usb build/m15a-hardware`: all three **exact hash-verified USB
  images** pass. The shell profile executes the M14 input/PM-clock/UTC/local time,
  namespace, environment/PATH, error, repeated command and respawn checks.
  Measured clock interval: guest 8.001724242 s, host 8.573898404 s.
- `python3 tools/qualify_m13a.py --live-echo-only --no-build --cpus 4`: immediate
  echo before Enter, destructive Backspace, complete wrapped-line erasure and
  subsequent command pass with the generated font/cursor.

The repository build and QEMU platform pins remain in `tools/platform.lock.json`;
`manifest.json` copies those pins and records final normal-image and PNG hashes.
Each profile retains actual serial output, result and emulator stderr. The native
program produces all text/control bytes; the host only supplies keyboard events,
waits, captures and compares. `tools/qualify_m15a.py` captures the real version
artwork and checks its pixels against `Milestone 15a`.

PNG files are lossless conversions of full guest PPM captures, without cropping,
rescaling or annotation. Results retain original PPM hashes for comparison with
local `build/` artifacts. Regular/Bold sheets, palette, controls, scroll attributes,
split input, hidden/shown cursor and final prompt are retained for both profiles.
All 95 ASCII characters in both weights and all 16 foreground/background colors
are compared at complete-cell pixel precision. The font and palette were also
visually inspected at native pixel dimensions; QEMU assessment does not establish
physical display readability or clipping. Inconsolata was not needed for that
QEMU assessment; subsequent physical validation is covered by the founder report.

Preparation produced `build/m15a-hardware/{shell,echo,failure}.img` with the exact
hashes in `hardware-manifest.json`; ELF and flat FAT volumes remain alongside.
These are synthetic artifacts, not writes to a USB device. `shell.img` includes
the ordinary ANSI command plus existing optional M14 clock/scroll probes.
`build/ponderosa.img` is restored to the normal configuration without those probes.
The retained images/manifests are ready for the physical procedure in
`docs/M15a-IMPLEMENTATION.md`. Use `just flash-image /dev/<identified-usb-disk>
build/m15a-hardware/shell.img` only after identifying the expendable target; the
existing flash tool retains its explicit erase confirmation/readback workflow.

Initial confined fetch/QEMU attempts failed on read-only FETCH_HEAD/local QMP
socket restrictions; permitted retries succeeded. Initial integration test runs
had two harness expectation failures (startup prompt row and unknown-command
wording), corrected to the established guest behavior. All final runs pass; no
failed guest runtime assertion was waived. One self-review correction changed
cursor drawing to invert stored RGB bits so bright backgrounds retain contrast;
unit tests cover bright-background visibility and exact restoration. Two tooling
builds were initially started together despite shared payload artifacts; final
hardware preparation was rerun serially from clean source, and only those final
artifacts were qualified/retained. No automatic approval rejection occurred.
