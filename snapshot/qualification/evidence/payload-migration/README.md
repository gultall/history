# Complete payload migration: implementation handoff

Branch: `payload_001_dev`. Base: `52ae493` (initial PAYLOAD-001 implementation),
on accepted M6 `d7d8cda349c97c1f9c6e5873c164163dde69c324`.
This is the founder-requested complete migration, separate from M7.

## Delivered

All standalone assembly sources under `payloads/` have been removed. The normal
A/B/C programs and every prior qualification variant are compiled from C using
the native wrapper library. The Rust qualification example remains supported.
`print.c`, `tests.c`, `vm.c`, `demand.c` and `threads.c` replace the corresponding
assembly families; `mutex.h` replaces the shared assembly include. The single
build path uses `entry.c`, `link.ld`, checked flat-image sizes and freestanding
compiler flags. No production syscall or kernel ABI was changed.

Machine-specific inline assembly remains in the C syscall wrappers, process and
thread entry shims, deliberate privileged/bad-stack/NX/RX operations, and the
migration/DF/SIMD/fault-retry probes. Their exact machine state is the subject of
the test and cannot be expressed in ordinary C. Higher-level checks, loops,
thread construction, mutex operations and memory workloads are C. The prior
register migration probe still checks all sixteen XMM registers, x87, segments,
stack and callee-saved registers. Demand faults still test DF/CF/SIMD retry state.
Cross-thread publication in C uses acquire/release or sequentially consistent
atomics rather than compiler-dependent volatile barriers.

[The payload authoring guide](../../../payloads/README.md) explains all families,
source conventions, memory constraints, C/Rust compilation, guest registration,
result validation, thread entry and reproducible checks. The living syscall
reference now points to C entry support. Prior accepted milestone reports and
historical evidence remain unchanged.

## Observed validation

- `python3 tools/ponderosa.py qualify --single --cpus 1 --ram 128`: passed.
- `python3 tools/ponderosa.py qualify --single --cpus 4 --ram 128`: passed.
- `python3 tools/ponderosa.py qualify --single --cpus 2 --ram 512`: passed after
  correcting the pressure setup described below.
- `python3 tools/ponderosa.py build`: passed for normal C A/B/C programs.
- `python3 tools/demo_m1.py --expect-mutex --expect-commit --expect-demand
  --cpus 4 --ram 128 --seconds 0 --output build/migrate-demo`: passed. Observed
  commitment preservation, sparse fault counts, release, 800 synchronized updates
  and continued A/B/C. Serial output and manifest are saved here.
- Boot-summary framebuffer check: 245760 pixels, zero mismatches. Saved JSON;
  original screenshot remains under `build/migrate-demo/framebuffer.ppm`.
- `python3 -m unittest discover -s tools -p 'test_*.py'`: 17 passed.
- `cargo test -p ponderosa-core`: 16 passed.
- `just lint`: passed (host and all configured kernel Clippy variants).
- Final qualification-kernel Clippy and workspace formatting: passed.
- Standalone Rust formatting: passed.
- Linker negative checks: temporary C objects with writable `.data.test` and
  `.bss.test` sections were both rejected. Link script now explicitly collects
  section suffixes, including those used by Rust.

The full guest cases retain all existing pointer, isolation, CPU-state, VM,
demand/commitment/OOM, cancellation, handoff, lifetime and reclamation assertions.
All built images fit the existing 4096-byte bootstrap code page. Builds now fail
explicitly if that limit is exceeded. Writable storage remains stack/VM or the
existing bootstrap data page; no allocator or loader redesign was introduced.

## Timing-dependent pressure setup corrected

The first migrated 1/4-CPU 128-MiB runs passed. An additional 2-CPU 512-MiB run
failed at `vm_tests.rs` with `pressure produced no expected allocation failure`.
The harness retained 1024 free frames while each worker allocated 512 data pages
plus tables. If worker allocations do not overlap, both can succeed and the
required ENOMEM observation depends on scheduling. C compilation changed timing
enough to expose this. The failed serial/JSON record is retained with a
`before-pressure-fix` suffix.

The qualification-only setup now leaves at most one worker's data-page budget
(2 MiB / PAGE). Task and page-table overhead ensure even serially scheduled
workers encounter real backing exhaustion before pressure is released. Existing
recovery checks and the separate distinct-CPU/Space concurrency handshake remain
mandatory. No production mechanism, result assertion or host evidence threshold
was weakened. The 2-CPU larger-memory case and final 1/4-CPU low-memory cases
were rerun against this change.

## Review disposition

Implementation checks are not independent review. No ThinkPad run was performed,
no milestone was accepted or tagged, and nothing was pushed. PAYLOAD-001 remains
pending independent validation under its existing closure condition. This
migration adds no new syscall; both language bindings and reference semantics
remain consistent without wrapper API changes. Saved records may contain build
paths and identify the prior commit plus the then-uncommitted source state.
