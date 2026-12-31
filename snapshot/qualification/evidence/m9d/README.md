# M9d implementation evidence

Local branch `milestone_09d_dev`, accepted M9c base
`e20eb39cd3f4c4c95704138a3c0f29c7be90baba`. Final executable/test source:
`b256e05` (following implementation `27e814a`). This is implementation evidence,
not acceptance, debt closure, physical qualification or publication.

## Commands

```sh
just fmt
rustfmt --edition 2024 --check payloads/lib/ponderosa.rs
just lint
just test
just qualify-m9d
just build
python3 tools/demo_m1.py --expect-filesystem --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 1 --ram 128 --seconds 0 --output build/m9d-demo-1
python3 tools/demo_m1.py --expect-filesystem --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --capture-splash --width 1600 --height 1200 --cpus 4 --ram 128 --seconds 0 --output build/m9d-demo-4
python3 tools/check_framebuffer.py build/m9d-demo-4/framebuffer.ppm build/m9d-demo-4/serial.log
```

All listed commands passed. `fmt.log`, `lint.log` and `host-tests.log` retain
formatting, every configured Clippy variant (warnings denied), 16 Rust tests and
26 Python tests. The standalone wrapper rustfmt check also passed.

Final `just qualify-m9d` ran sequentially against source `b256e05`: one CPU exited
33 in 42.36 seconds, four CPUs exited 33 in 23.85 seconds. Four-CPU host overlap
was 2.003 for parallel workers and 2.629 for VM workers. Both guest logs pass the
M9d and inherited evidence validators. The final qualification manifest records
ELF SHA-256 `a294b99fba499576be2d56e44282dbf1913f2f9a1cea8a8dc4c5a2068c148da3`.

`just build` passed and leaves the normal OS at `build/ponderosa.img`. Both normal
one/four-CPU demonstrations passed serial assertions for C/Rust filesystems,
handle delegation, IPC/shared synchronization, commitment, 256 demand pages,
mutex counter 800, semaphore sum 500500, and continuing A/B/C output. The four-CPU
splash and runtime captures were visually inspected: splash, CPU/RAM, filesystem
and inherited progress are visible. Exact boot-summary comparison passed all
307,200 pixels with zero mismatches (`framebuffer.json`). The one-CPU final
capture was inspected; it has wrapped to later semaphore/B/C output and is not
claimed to retain boot-summary rows. PNGs are lossless conversions of guest PPMs.
Source fingerprints cover tracked kernel, core, payload, tooling and build inputs;
`sha256sum -c qualification/evidence/m9d/source-inputs.sha256` verifies them.
Build artifacts remain under ignored `build/`; manifests preserve their hashes,
commands, tool/platform identities and source commit. Evidence-only untracked
files explain dirty-source flags; they are not extra executable inputs.

## Controlled M9c comparison

Before migration, a qualification probe was added to the M9c implementation
preserved at planning commit `9453472`. It uses production constructors,
handle installation, attachment export and cleanup. No production backing or
behavior was changed. Both one/four-CPU runs passed the full existing harness.
The four-CPU run used `ponderosa.qualify_case(4, 128)` directly against the same built
image after the one-CPU CLI build/run; it did not rebuild. Logs, per-case JSON and
the original build manifest are retained as `m9c-backing-*`. The supplied
`m9c-backing-probe.patch` reconstructs that observation-only source change on
`9453472`; apply it in a separate checkout and run the one/four-CPU qualification
commands to reproduce the baseline. It adds no host-emulated IPC functionality.

The migrated workload retains exactly the same populations and then adds layout,
shared-page and live-slot assertions. Each delta is measured while the previous
population remains live. Existing permanent boot/driver owners are excluded by
the initial free-frame checkpoint; slab occupancy can affect incremental deltas.
These are measured workload results, not universal per-object frame costs.

| Population (32 of each) | M9c frames | M9d frames |
| --- | ---: | ---: |
| Endpoints with two one-byte-capacity slots, object wrappers and installed handles | 224 | 71 |
| Batches with two prepared endpoint grants each | 96 | 5 |
| Directories and entries with one-byte name buffers and object pins | 96 | 34 |
| Total retained population | 416 | 110 |

Both CPU configurations agree: 306 fewer frames, or 73.56% improvement, including
unchanged payload/name buffers. The baseline contains 64 queue payload frames and
32 name frames; those buffers intentionally remain pages. All frame and live-slot
counts return exactly after the migrated population is destroyed and retirement
drained. Guest checks additionally require shared backing pages for handle,
object, endpoint, slot, batch, directory and entry categories, plus type alignment.

## Coverage and development findings

Four independent guest continuations rendezvous (multiple observed CPUs required
on SMP), then run 40 cycles of 24 ordinary handles and 48 prepared grants each.
They construct/use actual mutexes/semaphores and endpoints, export mixed grants,
close, destroy batches and drain retirement with exact heap/frame recovery.
Inherited allocator races, refill/exhaustion, attachment delivery, process death,
queued RECEIVE authority, concurrent close, cancellation, cycle rejection,
zero-free receive/cleanup, filesystem and VM regressions remain enabled.
Failure sweeps include logical slab reservations and physical refill/buffer sites,
with exact live-slot as well as frame recovery after failed operations.

Intermediate qualification correctly failed two obsolete backing assumptions:
`Object::new` need not request a frame when a slab has capacity, and three retained
directory owners need not occupy three frames. The tests now inject logical
reservations and measure retained backing. `development-*-failure.log` retains
the failed command summaries. No production shortcut was introduced to satisfy
those assertions. A normal-only unused import was also caught by lint and fixed.
Later self-review added live-slot assertions because frame counts alone could
miss a leak in a still-live slab. Final qualification includes these assertions.

The living syscall reference and both C/Rust libraries were checked against the
unchanged public dispatch/descriptors/rights/error and allocation-free cleanup
contracts. Both languages are rebuilt and run by qualification and normal boot;
no wrapper or reference edit is needed for this implementation-only migration.
ALLOC-001 remains open for independent verification. No other debt deadline is
reached, no new correctness debt is deferred, and no indexing milestone is begun.

Designated ThinkPad preservation is **unverified**. The M9c QEMU-only exception
does not extend to M9d. Physical boot and continuing workloads must be validated
on the designated machine before mandatory hardware preservation can be claimed.
Use the documented `just flash <identified USB disk>` procedure; no physical disk
was selected or written by this implementation session.
