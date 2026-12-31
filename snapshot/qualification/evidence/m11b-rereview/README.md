# Independent M11b corrective re-review evidence

Reviewed implementation: `1df4db473c8b5f05565fe65b806ee0cd446f47b7`.
Accepted base: `f37d3f5eff54b3625fb9984a3d933f8667ca7899`.
Executable/build inputs equal corrective code commit `6efc248`; all 109 hashes
in `source-sha256.json` were independently checked. No implementation was edited.
Runtime manifests report a dirty worktree because this new evidence directory
was being written. `source-state.txt` records that sole untracked directory.

Commands executed from repository root:

```sh
just test
just fmt
just lint
rustfmt --edition 2024 --check payloads/lib/ponderosa.rs payloads/keyboard.rs
just qualify-m11b
python3 tools/ponderosa.py qualify --single --cpus 1 --ram 128
python3 tools/ponderosa.py qualify --single --cpus 4 --ram 128
just qualify-m11a
```

The runtime environment is pinned QEMU 11.1.3, q35, multi-thread TCG,
qemu64 with NX/FXSR/SSE/SSE2, 128 MiB and pinned OVMF. Manifests contain exact
commands, platform pins, firmware/image/kernel hashes and results. Builds and qualification runs
were sequential to prevent shared-image replacement. The final four-CPU and
no-HPET demonstrations overlapped using the same immutable normal image and
separate output directories.
Remote fetch required sandbox escalation because `.git` is read-only in the
sandbox; the escalated fetch succeeded. QEMU runs used authorized escalation
for local QMP access. There was no guest failure in these runs.

Host validation passed: 20 Rust / 28 Python tests, formatting and all lint
configurations, including both payload languages. Focused keyboard qualification
passed at 1/4 CPUs, exit 33, 19.712/14.832 seconds. Guest records came from two real
PCI virtio keyboards, with QMP supplying only input transitions. Full qualification
passed at 1/4 CPUs, exit 33, 46.365/29.082 seconds. Four-CPU host execution overlap
was 1.995, with VM-worker overlap 2.451. Both full logs contain all four nested
VM/GRAPH progress/cancellation outcomes, with FIFO and exact frame/slab recovery.
Full aggregate manifests were copied before subsequent builds overwrote them.

The submitted red regression and original independent GDB failure were inspected,
not rerun against obsolete code. They remain historical failure evidence, not
new independently executed tests. Final corrected cases were independently run.

Physical hardware and unrelated larger platform matrices are not claimed.
The approved M11–M14 schedule requires QEMU here; ThinkPad integration is M15.
Version-configuration consistency becomes mandatory at M12c, not M11b.

Focused M11a qualification passed at 1/4 CPUs, exit 33, 11.123/9.298 seconds.
Normal `just build` also passed.

Normal demonstrations use:

```sh
python3 tools/demo_m1.py --keyboard --expect-filesystem --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 1 --ram 128 --seconds 0 --output build/m11b-rereview/normal-cpu1
python3 tools/demo_m1.py --keyboard --expect-filesystem --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 4 --ram 128 --seconds 0 --output build/m11b-rereview/normal-cpu4
python3 qualification/evidence/m11b-rereview/no-hpet-demo.py --keyboard --expect-filesystem --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 1 --ram 128 --seconds 0 --output build/m11b-rereview/normal-no-hpet
```

The one/four-CPU normal keyboard demonstrations passed all requested serial
assertions. Actual QMP framebuffer captures were losslessly converted from PPM
to PNG with Pillow and independently viewed. The one-CPU late capture shows
ongoing B/C output and semaphore sum 500500 PASS, after older rows wrapped.
The four-CPU capture shows keyboard registration, CPU count, C/Rust filesystem,
IPC/attachments/shared synchronization, mutex 800, semaphore 500500 and VM/demand
progress. No late-image boot-pixel comparison is claimed; rendering code is unchanged.

The supplementary no-HPET demonstration also passed all serial workload checks.
It diagnosed the TSC candidate as unsuitable for shared time, omitted the keyboard
with Unsupported, and kept ordinary workloads running. Its framebuffer was viewed
and shows B/C progress and semaphore PASS after wrapping. The same normal kernel
and image hashes appear in all three normal manifests.

Verdict: accepted; R11B-01 resolved and DEVICE-001 independently closed.
Publication is recorded separately in the final reviewer handoff after remote
verification. This evidence does not pre-record push success.
