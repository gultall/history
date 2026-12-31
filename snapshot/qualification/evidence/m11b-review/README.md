# Independent M11b review evidence

Reviewed implementation: `14635924ba5193b9ece74077cd61730d08b2013e`.
Accepted base: `f37d3f5eff54b3625fb9984a3d933f8667ca7899`.
Verdict: **changes required**, R11B-01; not integrated, tagged or published.
All runtime executions used the clean implementation checkout before review
files were written. No production or qualification source was edited.

## Executed commands and results

Run from repository root, with the versions in tools/platform.lock.json.

```sh
just test
just fmt
just lint
rustfmt --edition 2024 --check payloads/lib/ponderosa.rs payloads/keyboard.rs
just qualify-m11b
python3 tools/ponderosa.py qualify --single --cpus 1 --ram 128
python3 tools/ponderosa.py qualify --single --cpus 4 --ram 128
just build
python3 tools/demo_m1.py --keyboard --expect-filesystem --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 4 --ram 128 --seconds 0 --output build/m11b-review/normal
python3 tools/demo_m1.py --keyboard --expect-filesystem --expect-ipc --expect-semaphore --expect-mutex --expect-commit --expect-demand --cpus 1 --ram 128 --seconds 0 --output build/m11b-review/normal-cpu1
```

Host tests (20 Rust/28 Python), formatting and lint passed. Focused keyboard tests
passed on 1/4 CPUs, exit 33, 19.13/14.95 seconds. The first focused attempt was
blocked by the sandbox's local socket restriction before guest startup; the
outside-sandbox rerun passed. `focused-sandbox-failure.log` records that attempt.

Full inherited runs passed on 1/4 CPUs, exit 33, 47.09/29.33 seconds. Both per-case
JSON and aggregate manifests were copied before the next build/run. Four-CPU
parallel/VM overlap ratios are 1.998/2.390. Serial logs retain intentional fault
probes. Full qualification does not attach keyboards; focused qualification does.

Normal build and four-CPU demonstration passed. `normal/framebuffer.png` is a
lossless conversion of the actual QMP PPM capture, independently viewed: keyboard
registration and existing filesystem/IPC/shared-sync/mutex/semaphore/VM/demand
success are visible. Its wrapped console is not a boot-row pixel-check result.
The inherited M2 display precedes M12c's advancing-version requirement.

**Normal one-CPU demonstration failed** with the WaitQueue membership assertion
at threads.rs:673, before all required workload markers. Inspect
`normal-cpu1/serial.log` and `normal-cpu1-demo.log`.

## Additional reproduction and diagnosis

The initial discovery came from `no-hpet-demo.py`, a reviewer-only host wrapper
around the normal demo that changes the machine argument to `q35,hpet=off`.
The keyboard was correctly omitted without a suitable shared clock; the system
subsequently panicked at the same assertion. This run is a failure, not a passing
fallback demonstration. The standard HPET-enabled one-CPU run above reproduces
it, so the defect is not specific to an unsupported clock setup.

`trace-panic.py` launches the unchanged normal image in the no-HPET configuration,
using a local QEMU GDB port, and stops at the actual panic handler. The captured
trace establishes:

```text
WaitQueue::push(self=ipc::attachments::GRAPH+8, p=...)
SleepLock::acquire(...GRAPH..., cleanup=false)
SleepLock::lock
ipc::receive_inner(... output=...) at ipc.rs:510
ipc::attachments::syscall
```

The endpoint receiver retains its FIFO registration while trying to register in
GRAPH's wait queue. Both use the task's same intrusive links. The trace confirms
the conflicting second queue; source inspection identifies the endpoint retry
membership. A process VM-lock wait has the same structural exposure, but that
variant was not independently forced in this review. The implementer must add
deterministic coverage for both, not merely rerun until a normal demo passes.

To reproduce the supplementary scripts, copy them into build/m11b-review and run
from repository root after `just build`:

```sh
python3 build/m11b-review/no-hpet-demo.py
python3 build/m11b-review/trace-panic.py
```

GDB needs local socket permission. The script's breakpoint address is specific
to the archived final normal kernel; resolve the panic symbol again after code
changes. GDB exits successfully because it captured the panic, not because the
guest passed. `trace/command.json`, `trace/gdb.log`, and serial/qemu logs preserve
actual execution. No test hook or kernel patch was used for diagnosis.

## Provenance and limits

`source-sha256.json` matches all 109 submitted executable/build inputs.
`review-state.json` records the exact implementation/base, unchanged normal
kernel/image hashes and failing commands. Passing harness manifests record
commands, source cleanliness, pinned firmware and artifact hashes. Failed normal
harnesses exit before writing a manifest, so their serial logs and reviewer state
are retained rather than inventing a successful manifest.

`evidence-sha256.json` records original and stored hashes for archived outputs.
Text CRLF is normalized to LF; PNG bytes are unchanged. Original PPM/build outputs
remain under build/m11b-review. The scripts are reviewer diagnostics only and do
not alter the OS implementation. Physical ThinkPad execution, later milestone
capabilities and unrelated larger platform matrices were not attempted.

The passing evidence remains useful for unchanged code on resubmission. Queue
ownership corrections require affected one/four-CPU regression, focused input
and deterministic overlap tests, plus normal demonstrations. No implementation
correction, acceptance or DEVICE-001 closure is claimed by this evidence.
