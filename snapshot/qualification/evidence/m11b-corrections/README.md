# M11b corrective implementation handoff

Milestone: **M11b — Virtio keyboard device sources**. Ready for independent
re-review; **not accepted, integrated, tagged or published**.

## Repository state

- Branch: `milestone_11b_dev`.
- Accepted base: `f37d3f5eff54b3625fb9984a3d933f8667ca7899` (master/M11a).
- Previously reviewed implementation: `14635924ba5193b9ece74077cd61730d08b2013e`.
- Independent review/evidence commit: `8c65b0b`; initial working tree was clean,
  with no intervening corrections or unrelated changes.
- `16433f6`: deterministic nested VM/GRAPH wait regressions, C attachment receive
  coverage and required host evidence checks.
- `6efc248`: separate internal sleeping-lock links from protocol admission;
  initialize both lanes, assert empty membership at retirement and document callers.
- Final corrective commit: the evidence/handoff commit containing this report;
  obtain its exact hash with `git rev-parse milestone_11b_dev`. Its changes are
  documentation/evidence only; all final executable/build inputs match `6efc248`.
  The final response supplies the exact hash and working-tree status.

Reviewed history, original qualification and independent review records remain
intact. No merge, reset, rebase, tag, push or next-milestone work was performed.

## R11B-01 — correction submitted

Root cause: endpoint receivers retain FIFO admission after wakeup while acquiring
VM and, for attached heads, GRAPH sleeping locks. M11b made all wait queues use
one doubly linked task membership. A nested lock enqueue asserted; removing that
assertion would instead overwrite live endpoint links.

`kernel/src/task.rs` now provides separate `WaitLinks` for protocol admission and
internal-lock contention. `kernel/src/threads.rs::WaitQueue<true>` uses the latter
only for SleepLock; default queues retain protocol links. Push/remove/traversal
select the same lane. Exclusive membership assertions, constant-time removal,
allocation-free operation, FIFO head identity and existing parking/grant/wakeup
interlocks remain. Both constructors initialize both lanes, and retirement checks
that both are empty. No syscall or architectural behavior changes.

`kernel/src/ipc.rs` documents retained admission and adds a qualification timing
checkpoint before retry-time lock acquisition. `kernel/src/ipc_tests.rs` forces
VM/GRAPH contention after waking a registered receiver, observes actual nested
lock registration, checks unchanged head/two-member FIFO and absence of a head
reservation, and tests both progress and head cancellation while the lock remains
held. A second real receiver verifies FIFO/survivor progress. After preparation,
free frames are exhausted before releasing contention or requesting cancellation;
retirement may naturally replenish them. Each case verifies empty endpoint state
and exact frame/slab recovery. GRAPH cases send actual attachments through call
25, and `payloads/ipc_probe.c` receives/closes them through existing C wrappers.
`tools/ponderosa.py` requires all four outcomes; `tools/test_ponderosa.py` rejects each
omitted outcome.

The red run, with new guest tests and defective production queues, exits 35 at the
original membership assertion in the VM case. `red/` preserves the transcript,
actual command/result, source fingerprints and guest regression patch. The GRAPH
failure against unchanged original code is independently established in the
preserved review evidence. Final clean one/four-CPU runs pass all four new cases.
The earlier passing `probe/` run predates the final retirement assertions and is
retained as preliminary evidence, not substituted for final qualification.

Caller audit and ownership details are in
[the implementation contract](../../../docs/M11b-IMPLEMENTATION.md#r11b-01-corrective-implementation).
Directory open, device/input waits and mutex/semaphore waits remove protocol
membership before later blocking work; SleepLock removes its internal membership
before retry/return. Holding an acquired guard retains no queue membership.
No other current caller needs simultaneous protocol memberships. Scheduler and
WakeBatch links remain separate. No new allocation, population limit, global
execution serialization or lock-order edge is introduced.

The nonblocking stale-root-handoff observation is addressed by redirecting
`MILESTONE_HANDOFF.md` to this report and the preserved original M11b evidence.
There are no disputed findings or matters awaiting founder decisions.

## Final validation on clean `6efc248`

| Executed check | Result |
| --- | --- |
| `just fmt` | PASS |
| `just test` | PASS: 20 Rust / 28 Python tests |
| `just lint` | PASS: core, all five kernel configurations, C/Rust payload builds |
| Full inherited qualification, 1 / 4 CPUs, 128 MiB | PASS: exit 33, 46.49 / 25.37 seconds |
| Focused M11a, 1 / 4 CPUs | PASS: exit 33, 10.71 / 10.04 seconds |
| Focused M11b, two real keyboards, 1 / 4 CPUs | PASS: exit 33, 19.41 / 15.27 seconds |
| `just build` | PASS: normal image |
| Normal keyboard/workload demo, 1 / 4 CPUs | PASS: all requested serial checks; framebuffer captures viewed |
| Normal one-CPU no-HPET fallback | PASS: keyboard correctly omitted, all requested workloads complete; framebuffer viewed |

The normal demonstrations require filesystem, IPC/attachments/shared synchronization,
mutex, semaphore, committed memory and sparse-demand success. The one-CPU capture
shows ongoing B/C and semaphore output after earlier rows wrapped; the four-CPU
capture visibly includes input registration and the existing workload summaries.
The fallback selects an uncertified shared TSC candidate and correctly omits the
keyboard; ordinary workloads continue. No boot-row pixel comparison is claimed
for these late captures. `normal-*` contains serial logs, manifests and PNGs.

The full pair reruns the affected IPC/attachment, mutex/semaphore, VM/TLB/fault,
commitment/OOM, reaper, allocator, VFS/filesystem/ELF and M11a regressions. Four-CPU
host overlap is 2.014 for parallel workers and 2.742 for VM workers. Focused M11b
uses two actual PCI virtio keyboards and C/Rust callers; it rechecks input/loss/
observed-state recovery, transport exhaustion, source failure, growing shared
reader populations, cancellation and exact cleanup. QMP supplies key transitions,
never guest records. Per-case logs/manifests and complete host output are stored
in `full-cpu*`, `device-cpu*` and `keyboard-cpu*`.

Reproduction commands (repository root):

```sh
just fmt
just test
just lint
python3 tools/ponderosa.py qualify --single --cpus 1 --ram 128
python3 tools/ponderosa.py qualify --single --cpus 4 --ram 128
just qualify-m11a
just qualify-m11b
just build
python3 tools/demo_m1.py --keyboard --expect-filesystem --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 1 --ram 128 --seconds 0 --output build/m11b-corrections/normal-cpu1
python3 tools/demo_m1.py --keyboard --expect-filesystem --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 4 --ram 128 --seconds 0 --output build/m11b-corrections/normal-cpu4
```

For the supplementary fallback run, copy `no-hpet-demo.py` into
`build/m11b-corrections/` and substitute that script for `tools/demo_m1.py`, with
one CPU and output `build/m11b-corrections/normal-no-hpet`. It changes only the
host QEMU machine argument to `q35,hpet=off`, using the same normal image.

## Evidence, limitations and engineering assessment

The shared queue change invalidates prior qualification as evidence of corrected
membership safety. Historical submission/review results remain untouched under
`m11b/` and `m11b-review/`; this separate evidence directory contains the required
reruns. Final runtime manifests identify clean `6efc248`, actual commands, tool/
firmware pins and artifact hashes. Both full aggregate manifests were saved
before subsequent builds. `source-sha256.json` binds all 109 executable/build
inputs to the final implementation; `evidence-sha256.json` records original and
stored evidence hashes and CRLF normalization. PNG captures are lossless format
conversions of actual QMP PPM images; original PPM/build artifacts remain under
build. Red source fingerprints use the new guest regression plus original tools:
the validator was edited on disk after that red Python process had loaded it.
No stale aggregate manifest is supplied for the failed red run.

The syscall reference and both C/Rust libraries were checked: calls 22/26 retain
their FIFO, errors, descriptor and ownership contracts, so bindings/reference need
no edits. The correction adds no error path or fallible allocation, preserves
VM -> GRAPH -> endpoint order, and avoids changes to scheduler ownership. Existing
SleepLock cancellation/direct handoff still governs lock admission. The extra
intrinsic links fit the existing task frame, with no new per-wait allocation.

DEVICE-001's original bounded-notification remedy and this membership correction
are submitted together for independent verification; the debt remains **open**.
No new deferred deficiency or earlier trigger of other recorded debt was found.
Silent virtio transport loss and observed-state-only synchronization remain the
founder-approved limitation. No physical ThinkPad run was available/performed;
M11–M14 qualification is QEMU-only and physical integration remains at M15. No
mandatory check for this correction remains unverified. The reviewer determines
whether this evidence resolves R11B-01 and permits DEVICE-001 closure and milestone
acceptance.
