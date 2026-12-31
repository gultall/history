# M11a implementation evidence

Local branch `milestone_11a_dev`, accepted M10 base
`e1c8ecac894c093abf0852831b0e5fcd302acb4d`. Production implementation is through
`384ed310237a1ba44671a25d75a4021d4d8445e3`; final qualification coverage is
`49b3c6afa88c4ca6822f9a6e7ab0636e21eaa04e`. Later submission work only records
handoff/evidence. No independent approval, integration or publication is asserted.

`source-sha256.json` fingerprints 99 executable/build inputs, checked byte-for-byte
against `49b3c6a`. Focused results name `384ed31` with a dirty tree because final
qualification coverage was pending commit; those tested sources became `49b3c6a`.
The full four-CPU manifest records clean `384ed31`. Full one-CPU runtime includes
the same compact stream/iterative-retirement correction before that commit, while
it was pending. Later runtime changes are qualification pause hooks and assertions;
the final focused pair executes all of them. The normal image is built from
`49b3c6a`. No result is silently relabeled as a clean-tree run.

Environment: pinned Rust 1.99.0, LLVM 23.1.5, Python 3.15.0, QEMU 11.1.3,
q35 multithreaded TCG, pinned OVMF/Limine, 128 MiB. Exact commands, image/kernel/
firmware hashes, source state, platform pins and full-suite host overlap samples
are preserved in the JSON records. Qualification inventory has 78 ELFs (7 normal,
71 test). Normal inventory contains only the 7 `/bin` programs; `/devices` is
mounted empty in normal images. The mock constructor/callers are qualification-only.

| Executed check | Inspected result |
| --- | --- |
| `just fmt`; rustfmt on both changed standalone Rust sources | PASS |
| `just test` | PASS: 20 Rust tests, 28 Python tests |
| `just lint` | PASS: core and all four configured kernel variants, warnings denied; payloads compiled |
| `just qualify-m11a`, 1 CPU / 128 MiB | PASS: exit 33, 11.05 seconds |
| Same recipe, 4 CPUs / 128 MiB | PASS: exit 33, 9.52 seconds |
| Full `ponderosa.py qualify --single --cpus 1 --ram 128` | Guest PASS: exit 33, 45.22 seconds; all host checks PASS after checker correction/revalidation below |
| Full `ponderosa.py qualify --single --cpus 4 --ram 128` | PASS: exit 33, 24.36 seconds |
| Four-CPU execution overlap | 1.987 parallel workers, 2.717 VM workers |
| `just build` | PASS: normal full OS image |
| Normal demonstrations, 1 and 4 CPUs / 128 MiB | PASS: all requested serial assertions; framebuffer captures inspected |
| Early four-CPU boot pixels | PASS: 245760 checked, zero mismatches |
| Physical ThinkPad | NOT EXECUTED; M11a–M14 are QEMU-only by milestone definition |

New guest assertions exercise production VFS discovery/open/read/ioctl/close,
per-open FIFO/isolation, shared-open reduced rights, invalid pointers/descriptors,
unsupported operations, stream offsets/lengths, queue exhaustion and all open
preparation failures. All six device registration preparation failures restore
frames/slabs exactly without publication. Invalid ELF snapshots of devices fail
without a stream read. Existing internal handle installation supplies explicit
shared/reduced contexts; no public spawn/grant API is introduced early.

Blocked reads really park and are woken by another userspace thread's POST.
Controlled races cover active-reader ordering, producer progress, resident output
faults and complete-record prefixes, VM-unmap exclusion, pinned close, fully funded
open versus removal, and disconnected reads before deferred notification even
when another open has unread data. Removal/cancellation run after reservation,
with VM ownership, after copy/before commit, after a committed record and immediately
before finalization. Shared-open cancellation tests verify zero/one/ten committed
records and survivor FIFO, before/after removal, at actual zero free frames.
All records originate in userspace POST; hooks only control timing, failures,
resource exhaustion, completion observation and the production removal API.

The broader pair preserves allocator refill/reuse/races and exact baselines,
ramfs/VFS concurrency and syscall errors, ELF loading/snapshots/permissions,
thread/mutex/semaphore, IPC/delegation/attachment cycles, VM/TLB, demand/commitment,
process cancellation and zero-frame retirement. Full-suite intentional USER_FAULT
probes remain enabled and validated by their original checkers.

Normal demonstrations ran:

```sh
just build
python3 tools/demo_m1.py --expect-filesystem --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 1 --ram 128 --seconds 0 --output build/m11a-normal-1
python3 tools/demo_m1.py --expect-filesystem --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 4 --ram 128 --seconds 0 --output build/m11a-normal-4
python3 qualification/evidence/m11a/capture_boot.py
python3 tools/check_framebuffer.py build/m11a-boot/framebuffer.ppm build/m11a-boot/serial.log
```

`normal-1`, `normal-4` and `boot` preserve losslessly converted PNGs and the raw
capture manifests/logs. One-CPU late pixels show A/B/C and semaphore completion
following console wrap. Four-CPU late pixels show filesystem, IPC, synchronization,
VM/commitment/demand progress and A/B/C with permitted glyph interleaving. Neither
late capture proves preservation of already-overwritten boot rows; the separate
early capture does, with an exact pixel comparison. No framebuffer failure was
inferred from console wrap. PPM originals remain under `build/`.

Development failures and resolution:

- An early full run caught shared Object growth from inline stream storage:
  `development-allocator-failure.log` preserves the unchanged allocator fixture's
  failure. Separately funded retained stream storage reduces its Shared layout
  from 272 to 192 bytes, keeping unrelated objects in their prior slab class.
  Iterative retirement drains all stream/device owning edges. The unchanged
  allocator tests then pass in the full one/four-CPU runs.
- The corrected one-CPU guest exited 33 with M0_GUEST_PASS, but the first host
  device validator incorrectly rejected inherited intentional USER_FAULT probes.
  `development-cpu1-checker-rejection.json` preserves that failed host verdict.
  The validator now distinguishes focused runs from the full suite, with targeted
  regression coverage; expected fault checks were not removed or weakened.
  Every full one-CPU host check was rerun against the saved actual transcript,
  producing `cpu1-ram128.json` and `cpu1-revalidation.log`. The guest was not
  rerun just to repair host evidence. `revalidate_cpu1.py` repeats these checks
  read-only against the archived log. The subsequent full four-CPU run passed
  directly with the corrected checker.
- During initial focused development, tests exposed stale timing-hook state and
  a test thread-creation dependency on a deliberately held VM guard. Explicit
  hook rearming and precreated gated workers fix the harness. The read transaction
  and VM exclusion contracts were retained. All final focused runs pass.

No deferred debt is declared closed. No nine-case comprehensive RAM/CPU matrix or
physical test was performed; the targeted pair is the intended integration scope.
