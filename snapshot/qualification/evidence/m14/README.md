# M14 implementation evidence

Status: implementation/QEMU checks pass; **physical acceptance is pending**.
Accepted base: `ccb4f32186f6736eecbc6809cec45bd18b5bf5c1` (M13c).
Local branch: `milestone_14_dev`. No publication/tag/acceptance is claimed.

## Artifacts and provenance

`hardware-r1-manifest.json`, `hardware-r2-manifest.json` and
`hardware-r3-manifest.json`, `hardware-r4-manifest.json` and
`hardware-r5-manifest.json` identify prepared USB artifacts, kernel hashes and
source commits. The files remain in ignored build directories; the manifest
alone is not an image. Current R6 physical shell artifact:

- File: `build/m14-hardware-r6/shell.img`
- SHA-256: `a3ad974166d805cb80e35ff22bdd624c14908bc88d8037bb43064ecee12fe61d`
- Runtime source: `06e9acc658abe48b93e8b6c6460e36060d9e2e64`.
- R5 manifest's dirty flag reflects report edits and saved earlier test evidence; runtime
  source was committed. Later report/evidence commits do not change that runtime.

R1/R2 precede the hardware-specific FADT fix. Their QEMU results are retained
as earlier regression evidence, not evidence that R3 passed physical testing.
`normal-artifacts.json` hashes the final default no-probe image, libraries and
reference after the firmware correction. The optional clock/scroll probes are excluded
from that default image and included explicitly in physical diagnostic images.

PNG files are lossless conversions of original QMP P6 captures. Native glyph
pixel checks operated on the original P6 files. The physical photo is the original
user-supplied PNG, not a QEMU artifact. See `physical/README.md` for its limited
observations and initial failed discovery followed by working keyboard input and slow scrolling. Build artifacts are not Git-published.

## Executed checks

| Check | Observed result and retained evidence |
| --- | --- |
| `cargo test -p ponderosa-core` | 35 passed after the firmware and console fixes, including shadow pixel/read/write and native panel-boundary tests: real captured FADT and altered-identity rejection, PM resources, both counter widths, capture FIFO wrap/exhaustion/AUX/parity/timeout and decoder tests plus inherited tests |
| `python3 -m unittest discover -s tools -p 'test_*.py'` | 42 passed; includes explicit-image flash preflight and existing disk/image/readback tests; no physical disk written by the agent |
| `just --tempdir /tmp fmt lint` | Final formatting, standalone Rust runtime, full configured kernel Clippy feature matrix passed after the final console fix |
| `just --tempdir /tmp test-shell test-shell-variables test-shell-history test-environment` | ASan/UBSan actual C module tests passed, including allocation rollback; explicit allocation accounting retained, LeakSanitizer disabled as existing recipes specify |
| `python3 tools/qualify_m14.py --image .../m14-hardware-r2/shell.img --cpus 1 --early-keys` | Pass, no HPET, held-key boot and native shell/files/environment/clock/deadline/respawn checks; `ps2-1-early/` |
| R2 mixed four CPUs | Pass for PS/2 and separate-console virtio, cross-source Shift, no HPET, common shell/clock behavior; `mixed-4/` |
| R2 exact USB artifacts | Echo/failure/shell pass; `usb-echo/`, `usb-failure/`, `ps2-4/` |
| `python3 tools/qualify_m14.py --image .../m14-hardware-r3/shell.img --cpus 4 --early-keys` | Pass after firmware fix; `r3-early-4/` |
| `python3 tools/qualify_m14_hardware.py --root .../m14-hardware-r3` | Exact R3 echo, intentional failure and four-CPU shell pass; `r3-usb-echo/`, `r3-usb-failure/`, `r3-ps2-4/` |
| `python3 tools/qualify_m14_hardware.py --root .../m14-hardware-r4` | Exact R4 shell/echo/failure USB checks pass; `r4-ps2-4/`, `r4-usb-echo/`, `r4-usb-failure/` |
| `python3 tools/qualify_m14_scroll.py .../m14-hardware-r4/shell-volume.img` | 3840x2160 native output/scroll/glyph/order/subsequent-command check passes, 3.337s including 140 rows and injected text; `r4-scroll-3840x2160/`. Kernel/payloads match R4; copied FAT volume changes only Limine's requested test resolution |
| Shadow cursor and failure regression via four-CPU M12a | Actual page crossings, reverse access, all partial four-page allocation failures and exact frame recovery pass; `shadow-process-cpu4.*` |
| `python3 tools/qualify_m13c.py` | One/four CPU environment/PATH regression passes; `shell-regression-1/`, `shell-regression-4/`. Executed before narrow firmware fix; ordinary QEMU discovery remains unchanged |
| `python3 tools/qualify_m12a.py --cpus 4` | Native process/wait/deadline, allocation rollback, cancellation and controlled race coverage passes; `process-cpu4.*` |
| `python3 tools/qualify_m11b.py --cpus 4` | Real virtio IRQ/input/loss/exhaustion/lifetime/cancellation/registration/rollback coverage passes with relocated vectors; `virtio-cpu4.*` |
| `python3 tools/qualify_m13a.py --normal-smoke --cpus 4` | Final default image, startup/version glyphs, native utilities/file operations and now pass after the final console fix; `normal-4/` |
| `python3 tools/qualify_m13a_clock.py --case winter --case summer --case invalid-source` | Fixed guest RTC -> UTC -> actual now winter/summer conversion and invalid-source error pass after firmware fix; `rtc-*/` |

Guest platforms: QEMU 11.1.3, q35, multithreaded TCG, pinned OVMF, 128 MiB.
The retained virtio result includes full tool/platform versions. M14 profiles
explicitly omit HPET, use real QEMU i8042 hardware input and production input/seat
APIs. The guest owns execution/results. Probe timing crosses 24-bit wraps during
six seconds of reads and then a two-second finite wait; host observation is
roughly 8.4 seconds including key injection, guest elapsed roughly 8.0 seconds.
The no-HPET clock has one hardware counter/epoch, not per-CPU TSC synchronization.

Initial confined QEMU launches failed because QMP Unix sockets were unavailable;
permitted reruns used the same image. No approval review rejection occurred.
A first exploratory splash check captured after completion and failed; the actual
checks capture early boot. The first failure-fixture checker rejected splash
artwork, then encountered legitimate concurrent console-glyph interleaving; the
final fixture uses the existing splash-aware pixel checker and omits unrelated
demo services. These failed explorations are not claimed as passing acceptance.
An initial high-resolution exploratory profile requested an unsupported 3840x2400
GOP mode and failed its mode assertion; standard 3840x2160 is used explicitly. An
unoptimized shadow prototype with per-pixel comparisons took 84s for 170 lines
and failed its diagnostic timing bound. The retained focused test uses scanline
span comparisons and clears before 140 rows to exercise a curated set of actual
bottom-row scrolls; no before/after timing claim compares these unequal workloads.
One early-key exploratory run overlapped a build of the default image; the
retained authoritative candidate runs use explicitly selected immutable USB files
and image-specific hashes instead. QEMU does not qualify physical behavior.

## Physical gate

The founder confirmed US layout/default Fn/Ctrl and supplied one failed-keyboard
boot photo. That established a real FADT declaration mismatch, addressed by the
narrow exact-firmware quirk and regression fixture. R3 restored keyboard input according to the founder, but scrolling flashed slowly
before output appeared. R4 removes repeated device readback through a fallible
RAM shadow. R4 was prepared, checked and supplied for physical retry; its physical
results are pending. The required shell,
clock/reference-rate/idle/migration stability, environment/PATH, echo, startup
failure and repeat-boot checks remain unverified. Follow
[the test sheet](../../../docs/M14-HARDWARE-TEST.md). No debt is declared closed.


## Indexed shadow and WC follow-up

The founder found R4 faster but still slow and reported missing Caps/Num lamps.
R5 replaces cursor-distance walking with a bounded radix index over the existing
segmented backing and keeps Limine's PAT5 WC framebuffer mapping. All CPUs
validate PAT0 WB/PAT3 UC/PAT5 WC before root adoption; no PAT/MTRR programming or
WB framebuffer alias occurs. Every output-lock release fences WC stores before
unlock so CPU ordering agrees with the RAM mirror.

- Exact R5 shell/echo/failure USB checks pass (`r5-ps2-4/`, `r5-usb-echo/`,
  `r5-usb-failure/`).
- Final R5 high-resolution native check passes at3840x2160, 140 rows plus injected
  command text in2.733s (`r5-scroll-3840x2160/`). This timing does not qualify the
  physical panel or support a cross-build speedup claim.
- The actual radix path/framebuffer PTE/PAT and partial-index construction checks
  execute in qualification. `indexed-process-pass1/2.*` retain two passing
  process/environment runs with the final fenced logic.
- An intermediate pre-fence build produced one environment IPC assertion. Its
  errno/cause was not captured, and two subsequent runs did not reproduce it.
  See `intermediate-ipc-assertion.md`; it is disclosed, not conclusively explained.
- Final no-probe default build/smoke and complete startup glyph/prompt/respawn
  checks pass (`r5-normal-4/`, `r5-normal-artifacts.json`, `r5-startup-4/`).
- Final `just fmt lint` passes the full configured matrix. Core tests remain35,
  Python tests42. The new index is tested through real allocator rollback,
  including crossing the 512-leaf boundary; input/seat/syscall ABI is unchanged.

R5 physical scrolling is pending. LED authority/ABI design is proposed in
`docs/M14-LED-PROPOSAL.md` and awaits a founder decision; no LED control is
implemented. Basic R3/R4 keyboard and Caps/Num behavior was reported working,
but full clock/reference-rate, environment/PATH, echo/failure and repeated-boot
physical qualification is still outstanding. No milestone/debt acceptance is claimed.


## R6 preferred resolution

The founder requested1920x1200x32. Packaging commit `1264a1d` adds that request
to normal/diagnostic Limine generation and preserves the explicit3840x2160 test
override. `hardware-r6-manifest.json` records clean-build image/kernel hashes;
kernel hashes equal R5. Inspection of the packaged shell-volume Limine config
confirmed exactly one1920x1200x32 request. `r6-ps2-4/` retains the passing actual
four-CPU shell integration: framebuffer1920x1200, stride7680, four bytes/pixel.
All42 Python tests pass. No physical R6 execution or scaling result is claimed.
