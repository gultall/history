# M10 implementation evidence

Tested implementation: `5dd4fff`, following `e23ea07`, on local
`milestone_10_dev`, accepted M9d base `96d6eb6`. Subsequent submission changes
are documentation/evidence only. `source-sha256.json` fingerprints source/build
inputs and was checked after the final demonstrations. The qualification manifest
records a dirty tree because documentation was in progress; executable source was
committed at the recorded implementation tip. No independent approval is implied.

Environment: pinned Rust 1.99.0, LLVM 23.1.5 (including objcopy), Python 3.15.0,
QEMU 11.1.3, q35 multithreaded TCG, pinned OVMF/Limine, 128 MiB, one/four CPUs.
Commands, artifact fingerprints and host execution samples are in the manifests.
Qualification inventories contain 76 ELF files (7 normal, 69 test); normal images
contain only the 7 `/bin` programs. Normal inclusion outside `/tests` and the
complete source migration are explained in `docs/M10-IMPLEMENTATION.md` and the
design's source inventory. There is no raw-image launch path.

Executed checks:

| Check | Result |
| --- | --- |
| `just fmt` | PASS |
| `just test` | PASS: 20 Rust, 27 Python tests |
| `just lint` | PASS: core and all configured kernel variants, warnings denied |
| `just qualify-m10`, 1 CPU / 128 MiB | PASS, exit 33, 43.53 seconds |
| Same recipe, 4 CPUs / 128 MiB | PASS, exit 33, 24.74 seconds |
| Actual host execution overlap, 4 CPUs | 1.989 workers, 2.626 VM workers |
| `just build` | PASS, full normal OS image |
| Normal demonstrations, 1 and 4 CPUs / 128 MiB | PASS, serial assertions and visual captures |
| Early normal 4-CPU framebuffer comparison | PASS: 245760 pixels, zero mismatches |
| ThinkPad preservation | UNVERIFIED; no physical execution, no M10 exception |

New guest assertions verify multipage RX/RW and zero BSS, entry 0x410020,
independent data, data NX and text-write fault error bits, relative/mounted
lookup, ordinary invalid ELF files, cancellation, exact frame recovery and no
publication over all 42 multi-page frame-failure sites. Controlled write pauses
verify a snapshot contains a 512-byte new prefix and 512-byte old suffix; later
write/truncate cannot alter it. A separate load pauses after acquisition,
then executes successfully after source truncate/unlink. Normal filesystem callers
read `/bin/A` ELF magic and enumerate A/B/C using production syscalls.

The full migrated regression selection passes heap refill/reuse, actual OOM,
zero-frame cleanup, VFS races/failures, C/Rust filesystem and wrappers, startup,
VM/TLB, demand/commitment, process reaping, thread/mutex/semaphore, IPC grants,
attachment cycles and cancellation. All ring-3 executables use ordinary VFS paths.

Normal demonstrations were executed as:

```sh
just build
python3 tools/demo_m1.py --expect-filesystem --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 1 --ram 128 --seconds 0 --output build/m10-normal-1
python3 tools/demo_m1.py --expect-filesystem --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 4 --ram 128 --seconds 0 --output build/m10-normal-4
python3 qualification/evidence/m10/capture_boot.py
python3 tools/check_framebuffer.py build/m10-boot/framebuffer.ppm build/m10-boot/serial.log
```

The normal captures were visually inspected after lossless PPM-to-PNG conversion.
One CPU shows semaphore completion and A/B/C; four CPUs shows filesystem, IPC,
synchronization, commitment, VM, demand progress and A/B/C. Both late captures
have overwritten boot rows through normal console wrap. Applying the boot-row
checker to the late four-CPU capture failed (55572 differing pixels), recorded in
`late-capture-pixels.json`; that capture cannot establish boot-row preservation.
The separate early capture (`capture_boot.py`) stops only for observation, before
wrap, and passes exact boot comparison. `boot/` contains its visual evidence.
PNG files preserve the source screenshot pixels; boot/normal manifests retain
commands and hashes of the original artifacts in build/.

Development failures resolved before final qualification:

- Limine exhausted loader memory before kernel entry when the full enlarged
  DWARF ELF was packaged at 128 MiB. A symbol-rich host ELF is retained; pinned
  objcopy strips debug sections from the boot copy. Same RAM qualification passes.
- Allocator tests assumed 1024-byte and small-name slab classes were empty.
  Boot ramfs now retains real radix/name owners. Refill fixtures use an unused
  class, test successful remaining-slot allocation at zero frames followed by
  refill failure, and compare measured backing recovery. No production allocator
  behavior or resource limit changed.
- Normal Clippy detected a cleanup function still gated to qualification; it is
  now available to normal boot for unpublished startup-grant failure cleanup.

No hardware qualification, debt closure, milestone acceptance, tag or publication
is claimed. See `MILESTONE_HANDOFF.md` for outstanding acceptance conditions.
