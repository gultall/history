# M9b implementation evidence

Branch `milestone_09b_dev`; accepted M9a base
`e83fc9b9eab646a6d2f30226bf6c039231a2d0f7`. Executable implementation commits
`1e60492` and `83553ab`. This is implementation evidence for independent review,
not milestone acceptance, integration, tagging, publication or physical qualification.

## Final executed checks

- `checks.log`: `just fmt`, `just lint`, `just test` all passed. Lint rebuilt the
  C/Rust qualification payloads and checked core/all-targets plus normal,
  qualification and boot-panic kernel variants with warnings denied. Tests passed:
  16 Rust core tests, 22 Python tests, including rejection of incomplete or
  contradictory filesystem evidence.
- `cpu1-ram128.log` / `cpu4-ram128.log`, matching JSON, `qualification-cpuN.log`
  and `qualification-cpuN-manifest.json`: actual guest serial, QEMU commands,
  results, timings, pinned tool/platform identities and artifact hashes. Ran
  `python3 tools/ponderosa.py qualify --single --cpus N --ram 128`, N=1,4 (the two
  commands in `just qualify-m9b`). Both exited 33 and passed. Timings:
  41.00 / 20.76 seconds. Four-CPU host overlap: 1.993 for parallel workers,
  2.673 for VM workers. All eight required M9B rows and inherited qualification
  passed; host tools only drive and observe the guest.
- Both final qualification runs used the identical kernel ELF SHA-256
  `114e8f02fad0cdfc60998db11e2515287b5170a1c6eddfeb4ac33472094b3f3e`.
  One-CPU execution preceded commit `83553ab` with those source edits present;
  four-CPU execution used committed `83553ab`. The one-CPU manifest honestly
  records its earlier HEAD/dirty state. FAT image hashes differ because image
  construction includes timestamps. `source-fingerprints.json` records all 80
  final tracked executable/build inputs. No executable source changed after the
  final one-CPU run; subsequent changes were documentation/evidence only.
- `build.log`, `normal-artifacts.json`: `just build` passed and records normal
  kernel/image identities. Normal one/four-CPU guests ran:

  ```sh
  python3 tools/demo_m1.py --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus N --ram 128 --seconds 0 --output build/m9b-normalN
  ```

  Four CPUs additionally used `--width 1600 --height 1200 --capture-splash`.
  `normalN.log` records successful observers; `normalN/` retains serial, QEMU
  diagnostics, manifests and PNG captures. Original PPMs remain under ignored
  `build/`; PNGs are lossless format conversions. Normal tests preserved private
  reply-handle delegation, named IPC/shared synchronization (100 transactions,
  sum 338350), commitment, VM, 256 sparse demand pages, mutex counter 800,
  semaphore sum 500500 and continuing A/B/C.
- `framebuffer.json`: executed
  `python3 tools/check_framebuffer.py build/m9b-normal4/framebuffer.ppm build/m9b-normal4/serial.log`.
  All 307200 boot-summary pixels matched. Four-CPU splash and framebuffer PNGs
  were visually inspected: splash, CPU/RAM diagnostics and runtime demonstrations
  are present. Pixel comparison does not claim to qualify all runtime text.

## Filesystem coverage and accounting

The guest calls the real namespace and backend from preemptible continuations.
Retained locations model future cwd/open owners; no fake process handles or host
filesystem implementation is involved. It checks exact contents/metadata and
identity rather than accepting success markers alone.

Coverage includes ordered absolute/relative parsing, separators, malformed paths,
trailing slash/type errors, 9000-byte names, independent lookup identity,
shared detachment flags, removed successive ancestors and recreated names,
parent traversal, complete path output, explicit enumeration and nonreused cookies.
Three mounted instances exercise nested roots, mount-aware enumeration identities,
parent traversal, duplicate-instance/hidden attachment rejection, mountpoint and
ancestor protection before emptiness checks. Retained file I/O survives unlink
and namespace teardown.

File tests cover existing-page reuse, sparse zero-fill through high radix levels
and offsets above 2^63, shrink/regrowth zeroing, overflow before mutation, partial
writes/retries and exact prefixes/lengths/EOF. Injection covers all five constructor,
two resolver-location, five create, four mount and fourteen radix-node allocation
sites; zero-sized names need no allocation. Frame-level injection additionally
covers segmented name construction and content-page/index preparation. Identity
exhaustion uses a separate counter to prove no wrap; a disposable directory reaches
cookie exhaustion without resetting or reusing any production identity.

Actual frame exhaustion verifies allocation-free truncation, prepared removal,
namespace/file/ancestor retirement and exact recovery. Cancellation after 512
committed bytes preserves that exact prefix and unwinds owned state. Deep/wide
retirement uses 1200 directory levels and 300 children. Every phase recovers the
exact pretest frame baseline, including retained ancestor/subtree costs.

Controlled races cover both mount/removal orderings, lookup winning attachment or
removal, child publication winning removal, prepared create losing removal and
attachment losing to detached/recreated membership. Contended races observe a
real sleeping-lock wait before releasing the paused winner. Four workers rendezvous,
require multiple observed CPUs on SMP, race exclusive creation and perform shared
and independent-file I/O. Baselines recover after workers fully quiesce/reap.

Inherited allocator, frame ownership, loader reclamation, VM/TLB, commitment,
demand faults/OOM containment, synchronization, process/thread retirement,
IPC/shared synchronization and attachment/cycle/cleanup qualification all passed.
No production syscall/reference/C/Rust wrapper contract changed; those artifacts
and production dispatch implementations remain byte-for-byte unchanged from M9a.

## Development failure and unverified criteria

`development-stack-failure/` preserves a failed development four-CPU run (exit 35,
FATAL IST exception) after expanding guest tests with large stack arrays. Those
arrays plus inlined phases exceeded the guarded task-stack budget. Large filename
buffers now use static test-owned sleeping storage, and test phases are not inlined.
The final one/four-CPU runs above passed with that correction. No failed run is
represented as a passing final result. Serial NUL bytes in inherited copy tests
also occur in previously accepted evidence.

The designated ThinkPad was unavailable: physical boot/preservation is unverified.
No previous milestone's QEMU-only exception is applied to M9b. The wider RAM matrix
was not repeated because boot discovery/mappings and physical allocation policies
are unchanged. Acceptance, any hardware exception, integration and publication
remain the independent reviewer/founder's responsibility.
