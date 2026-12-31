# M11b implementation handoff and evidence

Milestone: **M11b — Virtio keyboard device sources**.
Local branch: `milestone_11b_dev`.
Accepted base: `f37d3f5eff54b3625fb9984a3d933f8667ca7899` (`milestone_11a`).
Remote master and the annotated predecessor's peeled target were fetched/verified
before branch creation. No push, merge, milestone tag or acceptance is claimed.

Local sequence:

- `b6b35d4`: preimplementation review input and transport-loss issue.
- `709d880`: bounded notifications, constant-time waiter removal and the founder's
  approved transport-loss amendment/clock direction.
- `43ddb9f`: driver, input ABI, property-based clocks, wrappers, documentation and
  focused qualification.
- `a69d61c`: stronger device-status validation and production failure teardown
  racing a copying synchronization transaction.
- `4bd78be`: make raw counter sampling private to clock-source selection; no
  functional behavior change. Final normal build includes this exact source.
- The later handoff commit records evidence/documentation only.

## Executed checks

| Check | Observed result |
| --- | --- |
| `cargo fmt --all -- --check`; standalone Rust payload/library rustfmt check | PASS |
| `cargo test -p ponderosa-core` | PASS: 20 tests, no failures |
| Python tool test discovery | PASS: 28 tests, no failures |
| `just lint` | PASS: core/all targets and normal, qualification, device-only, keyboard-only and boot-panic kernel variants, warnings denied; C/Rust payloads built |
| `qualify_m11b.py --cpus 1` | PASS: exit 33, 18.68 seconds, clean `a69d61c` |
| Same focused image, `--cpus 4 --no-build` | PASS: exit 33, 14.31 seconds, clean `a69d61c` |
| Full inherited qualification, 1 CPU / 128 MiB | PASS: exit 33, 46.55 seconds, clean `43ddb9f` |
| Full inherited qualification, 4 CPUs / 128 MiB | PASS: exit 33, 25.04 seconds, clean `43ddb9f`; overlap 1.989 parallel / 2.738 VM |
| `just build` | PASS: normal full-system image, includes the later private-counter visibility change |
| Normal four-CPU / 128 MiB demo with `--keyboard` and filesystem/IPC/semaphore/mutex/commit/demand expectations | PASS: all serial assertions; framebuffer visually inspected |
| Optional boot-row pixel checker on that late normal capture | FAIL: boot rows have wrapped in the circular console; 43,568 mismatches. This capture is unsuitable for that check; no boot-pixel pass is claimed |
| Physical ThinkPad | NOT RUN; M11–M14 qualification is QEMU-only, physical integration belongs to M15 |

Normal demonstration command:

```sh
just build
python3 tools/demo_m1.py --keyboard --expect-filesystem --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 4 --ram 128 --seconds 0 --output build/m11b-normal
```

The normal framebuffer was actually viewed. It shows `/devices/keyboard0`
registration, both C/Rust filesystem passes, attachment/IPC/shared-sync passes,
mutex/semaphore/VM/commit results and sparse-demand progress through 256 pages.
Its top row contains later DEMAND output rather than the original boot summary,
which explains the optional checker's failure. The PPM remains under build;
the stored PNG is a format conversion with unchanged pixels, not a rendered mock.

Focused tests use two real PCI keyboards bound to distinct QEMU displays; host
QMP injects keys only. Guest assertions verify namespace discovery, IDs, source
attribution, complete press/release records and SYN_REPORT, timestamps, modifier
state held before an independent open, capabilities, rights, bad pointers/lengths/
offsets/headers/versions, independent loss latches and state synchronization.
32 blocked threads consume a shared queue without duplicate report sequences.
Overflow during snapshot copying returns EAGAIN without a successful reset;
controlled transport failure during a VM-pinned output copy unregisters the node
and returns ENODEV without a cursor reset. Another real keyboard remains usable.

The real eventq is exhausted while its worker is deliberately paused: the guest
checks a full used ring before resuming, drains/replenishes it and receives new
real events afterward. This proves resumed delivery, not reconstruction of silent
transport loss. Kernel cancellation tests use 1/16/64 spawned reader threads plus
the blocked parent on one shared open (the log's `waiters=` labels name the spawned
population). At zero free frames, cancellation unwinds all waits/reservations,
a prepared survivor synchronizes the same retained open, and exact frame/slab
counts return. Seven source/device registration and five input-open preparation
failure sites also restore exact counts. Hooks control timing/failure only; no
host or hook supplies input event records or snapshot outputs.

The full suites exercise inherited VM/fault/commit/reaper, mutex/semaphore,
IPC/attachment/allocator, VFS/ramfs, filesystem/ELF and M11a transaction behavior.
They use the established no-keyboard configuration. Later status checks operate
only on attached hardware; subsequent focused runs cover them on both CPU counts.

## Evidence provenance and limits

Focused JSON records retain actual clean source commit, command, image/kernel/
firmware hashes, pins and elapsed time. Full per-case JSON records preserve both
runs; the aggregate manifest is the harness's final one-CPU manifest and does not
pretend to contain the earlier four-CPU aggregate. Both were executed on clean
`43ddb9f`. Host execution transcripts and per-case overlap samples are retained.

The normal manifest accurately records `a69d61c` with the single pending clock.rs
visibility edit. That edit became `4bd78be` without alteration. It is not relabeled
as a clean-tree run. Final lint includes the edit; no broad runtime retest was
needed for changing a method from public to private. `source-sha256.json` records
all 109 tracked executable/build inputs after that edit, excluding this evidence
itself. Later handoff edits affect prose/evidence only.

Stored serial logs normalize CRLF to LF for Git review; redundant blank lines
at the end of the core-test transcript are trimmed. `evidence-sha256.json`
records both original and stored hashes and whether normalization occurred.
Embedded bytes from intentional inherited fault probes are preserved. Raw build
artifacts/logs remain under build; firmware/tool pins are unchanged.

Exploratory runs were not silently counted as passes: an early probe misused the
filesystem enumeration result layout; freestanding C needed explicit memcpy and
memset routines; the local Unix QMP socket required execution outside the socket-
restricted sandbox. Those issues were corrected before the clean focused pair.
The unsupported direct PPM viewer was handled by lossless PNG conversion.

## Architecture, debt and readiness

The driver uses modern PCI/MSI-X, owned coherent DMA and source-local workers;
source state/membership use a sleeping lock, and funded per-open queues use short
conditions. Close/cancellation/finalization allocate nothing. Source and queue
references have no ownership cycle. Runtime failure retains DMA/route/worker
backing until reboot, including on failed reset; CPU-only subscription resources
retire normally. No global input execution lock or arbitrary source/reader cap is
introduced. Limits are buffering policies and architectural vector/topology bounds.

The clock subsystem selects by monotonicity, stable rate and shared-epoch
properties. HPET currently satisfies shared input time on the pinned platform;
TSC is a calibrated CPU-local candidate, without a claimed shared SMP epoch.
Qualifying another shared source requires no input ABI change. Alarm services,
RTC seeding and civil-time presentation remain later milestone work.

Founder-approved limitation: silent virtio transport loss can leave observed key/
modifier state stale. EOVERFLOW/SYNC repairs per-reader loss against received
source state, not physical state omitted by the transport. Runtime hotplug/reset
recovery, shared-TSC qualification and failed-reset hardware behavior are not
claimed. The reset-success failure path is exercised; refusal to quiesce is
reviewed through permanent backing retention, not experimentally qualified.

DEVICE-001's correction and scaling/cleanup evidence are submitted for independent
closure; the implementer has not closed the debt. Other recorded debts retain
existing deadlines, with no newly reached blocking trigger. The living syscall
reference and both language libraries cover the input additions; raw register/
clobber and existing descriptor contracts remain unchanged. No new debt is
silently deferred. No M11b acceptance-criterion waiver is inferred beyond the
founder's explicit transport-loss amendment and existing QEMU-only schedule.

The implementation is ready for independent review, not accepted. All intended
source/evidence must be committed with a clean working tree at handoff. The final
commit hash is supplied in the implementation handoff, since a commit cannot
contain its own hash. Master and all accepted milestone tags remain untouched.
