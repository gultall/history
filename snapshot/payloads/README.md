# Adding and running Gultall payloads

Freestanding payload programs use C or `no_std` Rust. Native syscall bindings
are `lib/gultall.h` and `lib/gultall.rs`; [the living reference](../docs/SYSCALLS.md)
defines arguments, results, descriptors, errors and unsafe calling obligations.
Hosted payloads can use mlibc and Gultall Rust std, including the
[PDF rasterizer](../docs/M47b-IMPLEMENTATION.md). The explicit environment runtime
uses native eager VM allocations; it does not install a general allocator.

Normal and qualification builds also compile `filesystem.c` and `filesystem.rs`.
They use native calls 27–36 to verify content, metadata, enumeration, cwd and
multiple mounts; normal boot launches both alongside the inherited workloads.
`fs_errors.c`, `fs_failures.c`, `fs_races.c` and `fs_cancel.c` are qualification
callers using production wrappers. Their private 0x14a controls inject failure,
choose timing and observe completion; no hook supplies filesystem functionality.

## Existing programs

| Source | Programs built | Role |
| --- | --- | --- |
| `qualification/user_progress.c` | `/tests/user_progress` | Isolated userspace progress and fault-survival qualification |
| `tests.c` | driver, busy, peer, survivor, pointers, bad_rsp, privileged, kernel_read/write, text_write, private_read/write, stack_exec, migrate, zero_state, victim, parallel0/1, exit | Isolation, pointers, CPU state, concurrency and harness driver |
| `vm.c` | vm_worker, vm_retire, vm_churn, vm_reuse, vm_exhaust_exit, vm_unmapped/local, vm_reserved, vm_ro/nx/rx | Eager VM, reclamation, migration, reuse, faults and exhaustion |
| `demand.c` | demand_worker/retire/copy/copy_oom/ro_write/ro_present/nx/nx_present/rx/released/boundary/oom/survivor | Demand faults, sparse regions, commitment and OOM containment |
| `threads.c` | m6_counter/cancel/shared/close/grant | Shared address spaces, mutexes, cancellation, handoff, owner death and handles |
| `binding.rs` | binding_rust | Publication-aware handles, independent unlink authority and zero-frame unlink/delivery |
| `ipc.c`, `ipc_tests.c`, `ipc_probe.c` | ipc_coordinator/worker, ipc_tests/probe | Independent-process byte jobs, namespace rights, alias/restart and cancellation races |
| `example.c`, `example.rs` | example_c, example_rust | Small wrapper examples checking successful operations and ordinary errors |

`support.h` supplies checked results, volatile memory access, thread startup and
private qualification hooks. `mutex.h` shares the eight-thread counter demo
between normal A and qualification. No standalone assembly payloads remain.
Inline assembly is confined to syscall wrappers, startup/trampolines and probes
requiring exact CPU instructions/state. In particular, migrate deliberately tests
all XMM registers, x87, segments, stack and callee-saved registers across a syscall;
C alone cannot express that test. The demand-load probe controls DF/CF and SIMD
across the faulting instruction. Do not replace these with ordinary C expressions
that permit the compiler to discard or change the state being tested.

## Build and run

Use the pinned toolchain and prerequisites in the root README. From repository root:

```
python3 tools/gultall.py payloads --qualification
python3 tools/gultall.py qualify --single --cpus 1 --ram 128
python3 tools/gultall.py qualify --single --cpus 4 --ram 128
```

The first command compiles and links all payloads; the other commands also build
the qualification kernel, boot QEMU and validate the transcript. They save logs
and JSON records under `build/qualification/`. Both wrapper examples must print
`PAYLOAD C PASS` / `PAYLOAD Rust PASS`. Guest tests check frame reclamation and
production kernel behavior; host validation never supplies missing guest behavior.

Normal demonstrations run separately:

```
python3 tools/gultall.py build
python3 tools/demo_m1.py --expect-mutex --expect-commit --expect-demand --cpus 4 --ram 128 --seconds 0 --output build/payload-demo
```

The demo stops QEMU after observing progress. Physical hardware qualification is a
separate activity; QEMU results do not certify the ThinkPad.

## 1. Write the program

For C, add `payloads/my_probe.c` using this structure:

```c
#include "support.h"
void payload_main(void) {
    int64_t base = gultall_allocate(0, 4096, 3);
    check(base > 0);
    WORD(base) = 42;
    check(WORD(base) == 42);
    check(gultall_release(base, 4096) == 0);
    /* Report observable success via console_write or a guest assertion hook. */
}
```

Use `lib/gultall.h` directly for a normal workload: `support.h::check` calls the
private qualification assertion hook on failure and is intended for qualification
programs. Production failures must report through ordinary production calls.

For Rust, copy `example.rs`: declare `#![no_std]`, `#![no_main]`, the external
`gultall_syscall` crate, a panic handler and an exported `payload_main` with C ABI.
Use checked signed results before converting addresses/handles. All wrapper calls
are unsafe; document descriptor lifetime, mapping, aliasing and synchronization.
Rust programs are compiled as static libraries including their Rust runtime
dependencies, then linked with the common C entry shim. Section garbage collection
retains only reachable code. This supports non-inlined native runtime functions.

Programs are independently linked static ELF64 executables. Page-separated
RX, R/NX and RW/NX PT_LOAD segments support constants, writable globals and BSS;
there is no one-page image limit. `entry.c` supplies `_start`, calls `payload_main`
with SysV stack alignment and exits on return. The loader uses the ELF entry.
Process entry receives RDI pointing to the M12a version-2 startup record with
argc/argv and ordered typed grants; its mapping has no fixed address. The old
DATA scratch page at 0x600000 remains for qualification workloads, independently
of startup metadata, alongside stack/guards near 0x800000. See [M10 contracts](../docs/M10-IMPLEMENTATION.md).

Use production wrappers for application behavior. Private `hook(number, argument)`
is only for harness observations, barriers and failure reporting, with source
contracts in `kernel/src/qualification.rs`, `vm_tests.rs`, `demand_tests.rs` and
`thread_tests.rs`. Do not expose those controls as public syscalls.

## 2. Register compilation and linking

In `tools/gultall.py::payloads`, add the program under `if qualification:`:

```python
c_payload("my_probe", "my_probe")
```

`c_payload` compiles with freestanding clang, warnings as errors, no red zone or
stack protector, then `link_payload` combines the object with `entry.o` using
`payloads/link.ld`. Outputs are `build/my_probe.o` and `build/my_probe.elf`.
For variants, pass preprocessor names in the third argument, as the VM/thread
families do. Name each artifact uniquely. `link_payload` records each artifact's guest path
in the build inventory, used to generate `build/payload_inventory.rs` and
`build/payload_inventory.json`. Normal workloads seed `/bin`; qualification-only
programs seed `/tests` and are omitted from normal images. The inventory is the
only userspace image embedding site; embedded bytes only seed ordinary ramfs files.

For Rust, follow `language_payloads`: compile `lib/gultall.rs` as an rlib, compile
the program with `--crate-type=staticlib` to `build/my_probe.a` using
`--extern gultall_syscall=...`, then call `link_payload("my_probe", rust=True)`. Use direct rustc as shown there; workspace Cargo
kernel linker flags target the kernel address range and are unsuitable here.
Register every required binary before the kernel compilation that includes it.

## 3. Register guest execution and validation

Building a binary does not execute it. In the appropriate guest qualification
module, construct it using the normal loader:

```rust
let p = task::construct(b"/tests/my_probe", b'P').unwrap();
// SAFETY: transfer sole unpublished process ownership to the scheduler.
unsafe { task::publish(p, 0); }
```

Follow `kernel/src/thread_tests.rs::integration` for waiting until the process
and reaper are quiescent, comparing the free-frame baseline and checking results.
Use the existing module's lifetime helpers rather than introducing a second
scheduler protocol. Assert intended success explicitly; a process exiting or
being killed by a fault is insufficient evidence. Fault probes must verify the
expected fault reason/address/error and that peer processes survive, as the VM
qualification does. New thread routines use `THREAD_ENTRY(name)` and `spawn`
from `support.h`: the machine entry calls a u64-returning C routine, then
thread_exit. A descriptor entry cannot simply return to a nonexistent caller.

Add a distinctive success marker or guest result assertion. Require console
markers in the relevant `tools/gultall.py` validator so a missing/unrun program
cannot silently pass. Update `tools/test_gultall.py` to verify missing or contradictory
markers are rejected. The existing examples demonstrate this end to end.

## 4. Verify and maintain

Run the affected guest cases on 1 CPU and SMP, including expected errors and
cleanup. Run the normal demo if touching shared helpers or A/B/C. Inspect the
actual serial output and the JSON pass/fail record. For shared build changes,
build both normal and qualification configurations and run host-tool tests:

```
python3 -m unittest discover -s tools -p 'test_*.py'
just lint
cargo fmt --all -- --check
rustfmt --edition 2024 --check payloads/lib/gultall.rs payloads/example.rs
```

Standalone Rust files are not discovered by workspace cargo fmt. Keep the syscall
reference and both language bindings consistent with every production ABI change.
Record observed results and limitations for independent review; do not claim
physical-hardware coverage or debt closure from implementation checks alone.

M7 adds semaphore create/acquire/release to both language bindings. Both language
examples exercise success, overflow and stale-handle returns. `semaphore.c`
qualifies FIFO waiters, close during wait and the producer-consumer workload;
`sem_cancel.c` controls cancellation timing through private qualification hooks.
The normal A image calls the same producer-consumer implementation in
`semaphore.h`. All application transfers use production semaphore syscalls.

M8c adds calls 24–26 and fixed-width attachment/send/receive/result descriptors to
both libraries. `attach_probe.c` controls real send/receive races through private
qualification hooks; `attach_binding.rs` executes reduced-right semaphore transfer
and zero-byte receive at zero free frames. The normal `ipc.c` service receives a
private reply endpoint and synchronization grants from an independent client.
`just qualify-m8c` requires the complete attachment evidence, including both
language callers. Received handles have no publication/unlink provenance.

M11a adds `gultall_ioctl` / unsafe Rust `ioctl` (call 37), device kind 3,
`FS_CONTROL=32`, and mock info/record layouts to both libraries. The single arg is
interpreted by its operation; raw-address Rust callers own its memory/lifetime
obligations. Device reads reuse the existing I/O descriptor with offset zero and
whole-record lengths; only the returned prefix is valid. `device_probe.c` and
`device.rs` are qualification-only VFS programs. `just qualify-m11a` runs them
through ordinary namespace/read/ioctl/close paths; shared-open reduced-right
contexts are installed by the guest test controller. See the
[implemented contract](../docs/M11a-IMPLEMENTATION.md) and
[syscall reference](../docs/SYSCALLS.md#device-files-and-ioctl-call-37-m11a).


M11b native input probes (`keyboard_probe.c`, `keyboard.rs`) use the same VFS and
single-argument ioctl library as ordinary callers. Run `just qualify-m11b`; its
host driver routes two actual virtio keyboards through separate QEMU displays.
See docs/SYSCALLS.md for 40-byte events, INFO/CAPS/SYNC and observed-state limits.
No input event payload is generated by the host test script.

M11c's `keyboard_line.c` builds `/bin/keyboard` for normal and qualification
inventories. Qualification encodes a full source ID as a decimal argv string;
zero selects the first discovered supported source; an empty discovery produces
an explicit no-keyboard error. Normal invocation accepts no source option or
`--source <nonzero-ID>`. The
program enumerates devices, reports count/selection and uses production input
wrappers for synchronization and raw reports. `keyboard_layout.h` owns the US
ASCII/lock/repeat policy. The same source builds `/tests/keyboard_line_test` with
`LINE_TEST` timing and task-specific allocation checkpoints; it never obtains key
records from a hook. `just qualify-m11c` executes that consumer with real virtio
input on one/four CPUs, including framebuffer checks. The focused configuration
omits A/B/C entirely; inherited qualification keeps their regression coverage.
`tools/test_keyboard_consumer.py` also compiles focused host layout/report tests
with address/undefined-behavior sanitizers (leak detection disabled because the
restricted host environment cannot support its ptrace check).


The common C entry shim validates the native startup header and passes its
address in RDI to `payload_main`. The shim calls process_exit with a
returning program's low 32 bits. Init's Rust entry exits explicitly.
Use the C or Rust process_spawn and process_wait descriptors and monotonic_time
for absolute deadlines. Spawn copies argument strings and installs child-local
grants in caller-specified order with kernel-derived object types and rights.
Validate the program's expected grant count, types, and rights before use.
`init.rs` and `init/` implement the Rust supervisor and its per-service
JSONC parser. [Init implementation](../docs/M28d-IMPLEMENTATION.md)
[Native syscall layouts and lifetimes](../docs/SYSCALLS.md)

M13a installs `/bin/shell` and separate sources/binaries under `commands/`.
`commands/common.h` and `runtime.c` share native console/VFS adapters, without a
multicall dispatcher. `shell/` separates lexer, parser, expansion, execution, seat
input and each builtin. See [M13a contracts](../docs/M13a-IMPLEMENTATION.md).
`GULTALL_SHELL_TESTS=1` additionally seeds `/tests/shell_probe` in a normal image,
using production spawn/wait/VFS calls for multiline/large-file utility checks.
`just qualify-m13a` selects this fixture automatically. A normal `just build`
omits the probe; it remains a test fixture rather than an installed utility.
Calls 43/44 have matching C/Rust wrappers and example coverage.

Shell history is an editor-owned session resource implemented in `shell/history.c`,
using growable packed text and offset records. `just test-shell-history` tests
navigation/draft/allocation behavior; `just qualify-shell-history` verifies the
actual keyboard-to-command path on one/four CPUs. No syscall or startup ABI changes
are needed for history; wrapper/reference contracts are unchanged.


## Process environments

All ordinary in-tree launchers use spawn version 2 and startup version 3. Earlier
wire types and low-level calls remain supported solely for compatibility callers;
`environment_probe.c` explicitly exercises C/Rust legacy startup, including a
72-byte descriptor ending at a mapping boundary. See [the ABI/runtime contract](../docs/SYSCALLS.md#process-environments-m13b).

Both runtimes store ordered, NUL-terminated bytes separately from a sorted
index of offsets and lengths. Lookup does not allocate and compares only
names, using O(log N) comparisons. Each comparison examines at most the
common prefix and the next differing byte. Import validates and copies the
ordered bytes into private, geometrically grown storage, then sorts the index
in O(N log N) comparisons and rejects adjacent duplicates before publishing.
Set and remove build a new snapshot, preserving order and self-borrowed C
inputs. Allocation failure preserves the previous storage and index.

C includes `lib/environment.h`, initializes `gultall_environment env={0}`, imports
with `gultall_env_from_startup`, and destroys with `gultall_env_clear`. Rust uses
`gultall_syscall::Environment`, `from_startup`, and ordinary drop. Both own copies,
provide presence-aware lookup/ordered enumeration/mutation, and spawn from the
selected instance. Use a separate instance for explicit replacement or empty
snapshots. Names and values are counted bytes; values need not be UTF-8. C access
and borrowed strings require caller synchronization. Rust uses shared/exclusive
borrows. Never remap storage behind live references.

`just test-environment` runs actual C runtime operations under ASan/UBSan with
allocation fault injection and exact allocation counts. `just qualify-m13b`
executes native C/Rust transfer, mutation, compatibility, isolation, concurrent
large environments, real allocation sweeps and exact post-reaper recovery on
one/four QEMU CPUs. Host tooling only drives and observes the guest.


The M13c shell's `printenv` is a separate ordinary `/bin/printenv` ELF and reads
its real startup environment. `export` and `unset` are separate builtin modules;
local/exported policy and command-prefix scopes remain userspace decisions over
the M13b API. See [shell semantics and validation](../docs/M13c-IMPLEMENTATION.md).

M15a installs `/bin/ansidemo`, an ordinary native command using call 0 for all
terminal output. `palette` (default), `font`, `controls`, `scroll`, `cursor` and
`split` exercise the documented ANSI subset and generated glyphs. `incomplete`
intentionally leaves a partial sequence across process exit; `recover` cancels it
and restores defaults/visibility. The demo is useful for physical qualification;
it has no private kernel output path. Native wrappers describe terminal-owned
state, byte interleaving and recovery without changing machine layouts.

## Command definitions and embedded manuals (M15b)

Native utilities author their interface in `commands/definitions/<name>.jsonc`
and reference Markdown relative to that file. `tools/gultall.py` validates the
source and prose, generates parser tables and a self-contained JSON bundle,
and links `.gultall.command` outside PT_LOAD. Add a native utility to `COMMANDS`
and use its generated normalized argv plus `native_command_result` option
values. The generated entry calls `command_main` after validation and owns all
parser buffers until it returns; environment and grants retain their startup
contract. Native consumers define `command_failure_status` for entry allocation
and diagnostic-output failures; `commands/common.h` supplies 1 by default. Define
`GULTALL_COMMAND_FAILURE_STATUS` before including it for a different utility error
status (cmp uses 2). Invalid invocation remains 2. For a grammar that cannot be represented faithfully, select
`parser: "documentation-only"`, preserve the program's parser and describe
its constraints in prose. Do not add ad-hoc grammar modes.

`man --plain COMMAND` inspects the executable without spawning it. Binary-only
or otherwise noncompliant files can use a standalone bundle at
`/usr/man/<requested-name>/manual.json`. Source ports should embed accurate
Gultall manuals and retain upstream attribution/licensing. Stripping must keep
`.gultall.command`. Full contracts, generator APIs, lifetime/failure rules and
reproduction commands are in [M15b documentation](../docs/M15b-IMPLEMENTATION.md).


## Rich manuals (M15c)

`man COMMAND` renders nonpaged semantic Markdown with terminal-width layout.
`man --plain COMMAND` uses the same semantics without controls, retaining UTF-8.
`lib/markdown.c` is also the build-time prose validator through a small host
adapter. Structured fields remain literal safe text. `lib/manual_output.c`
performs checked, allocation-free recovery/rendering/restoration; status 3 means
restoration failed. Call 44 geometry contracts are maintained in both libraries
and the syscall reference. See [M15c implementation](../docs/M15c-IMPLEMENTATION.md)
for grammar, ownership, failure handling, tests and the forced-termination limit.

## Interactive manuals and foreground input (M15d)

`lib/manual_pager.c` pages the prepared M15c rows through ordinary console output
and its explicit startup slot-0 type-10 CONSUME=4 grant. `seat_keyboard.h` shares
snapshot and report validation with the shell. No raw device discovery or manager
rights are used. Missing input/geometry selects plain output; `--plain` performs
no terminal control or input reads. Shell now requires its subscription followed
by type-9 rights-10 control, creates a fresh child subscription per external
spawn, and commits SYNC before its next prompt. Children ignoring the optional
grant retain normal behavior; filesystem C/Rust and A/B/C accept this convention
as well as their no-grant init launches. See [M15d contracts](../docs/M15d-IMPLEMENTATION.md).
