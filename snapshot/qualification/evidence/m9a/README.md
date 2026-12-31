# M9a implementation evidence

Local implementation branch: `milestone_09a_dev`. Accepted base:
`8d520a5bf8f3003d1e549f52dc1b0dd20be8dc85` (M8c). Executable implementation
commits: `90f14f3`, `b8a75ed`. No independent acceptance, physical qualification,
merge, milestone tag or publication is claimed.

- `cpu1-ram128.log`, `cpu4-ram128.log` and matching JSON: actual guest serial,
  exact QEMU commands, return codes and parsed results. Commands were
  `python3 tools/ponderosa.py qualify --single --cpus N --ram 128`, N=1,4.
  Both passed and exited 33; elapsed time 40.23/22.49 seconds. Four-CPU host
  overlap ratios were 1.999 (parallel workers) and 2.633 (VM workers).
  The allocator's four workers rendezvous before work; SMP requires observation
  of at least two distinct CPUs. Both configurations pass six M9A evidence rows
  plus inherited memory, ownership, reaper, synchronization and IPC qualification.
- Actual typed-object exhaustion reached 468210/467070 objects. Each run restored
  exact pretest frame counts and zero outstanding slab reservations/backing.
  Tests include six partial segment-construction failure sites, slab and full-page
  allocation failure, initializer rollback, both reservation/final-free orderings,
  immediate frame reuse under a paused nonfinal free, concurrent private refill,
  zero-memory cancellation/destruction and retained payload integrity.
- `qualification-cpuN.log` captures build/result output. `qualification-manifest.json`
  is the final one-CPU harness manifest, preserved without changing its dirty flag
  (untracked evidence already existed). Four-CPU qualification ran immediately
  before `b8a75ed`; the sole subsequent executable-source difference was removal
  of a blank line in qualification.rs. The final one-CPU run used committed
  `b8a75ed`. `source-fingerprints.json` records committed executable inputs.
- `checks.log`: rustfmt, all four configured Clippy commands (core plus three
  kernel variants), 16 core unit tests and 21 Python host tests passed.
  Qualification builds compiled all C/Rust payloads through the existing builder.
- `build.log`, `normal-artifacts.json`: final normal full-system build succeeded;
  SHA-256 identities of the kernel and disk image are recorded.
- `normal1/`, `normal4/`, `normal4-large/`: actual normal guest serial, QEMU logs,
  commands/manifests and losslessly converted framebuffer PNGs. Observer logs
  are `normal-demo*.log`. All serial observers passed the existing IPC, private
  reply/attachment, shared mutex/semaphore, commitment, demand, thread and semaphore
  demonstrations, with A/B/C continuing. Host tools only observe the guest.
- `normal4-large/` additionally captured the splash and used 1600x1200 so the boot
  rows remain visible. Splash and console were visually inspected; CPU/RAM,
  ATTACH, IPC, SHARED_SYNC, COMMIT, VM, demand through 256 pages, mutex counter 800
  and semaphore sum 500500 are visible. `pixels-large.json` passed all 307200 boot
  summary pixels. This check does not qualify the later runtime report pixels.
  Original PPMs were converted to PNG and removed to avoid storing multi-MiB raw
  duplicates; manifests and checker output retain their original PPM paths.

Initial test-authoring runs exposed an oversized inlined test stack frame and
an invalid alignment fixture introduced while reducing test batch sizes. These
were corrected before the final qualification runs. The small/default four-CPU
normal capture passed its serial observer but failed the boot-row pixel checker
(`pixels.json`) after continuous output wrapped the console. The larger capture
preserves those rows and passes; no framebuffer fix was needed. The serial NUL
bytes in inherited demand-copy tests also appear in accepted M8c evidence.
No failed result is substituted for a passing final run.

The designated ThinkPad was unavailable. Hardware preservation remains unverified;
no previous milestone's QEMU-only exception is assumed to apply to M9a.
