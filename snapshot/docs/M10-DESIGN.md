# M10 design proposal: executables from the VFS

Status: proposed; founder approval of the consequential contracts below is
required by milestones/'s `Architecture: Required` rule before implementation.
This document is design work, not implementation or milestone acceptance.
The founder additionally requires every current payload to live in the guest VFS
under `/tests` or have an explicit justification for its placement outside it.
The placement and no-bypass requirements below incorporate that direction.

Implementation is now supplied under the founder's M10 implementation assignment;
see [the concrete contracts](M10-IMPLEMENTATION.md) and handoff. The proposal text
below is retained as design history, not independent milestone acceptance.

Local branch: `milestone_10_dev`. Accepted base: M9d,
`96d6eb6fccaf57a0224e8fd6fcda51a99db0b20d`, matching fetched origin/master and
the peeled milestone_09d tag. Follow [the Git workflow](../git_for_gultall.md);
do not push or create acceptance tags.

## Capability and packaging

Build independently linked ELF files for the existing C/Rust programs. Populate
ordinary writable ramfs files `/bin/A`, `/bin/B`, `/bin/C`, and the other normal
boot demonstration executables before launching them. Bootstrap may embed the
complete ELF bytes in the kernel as initial filesystem seed data; these bytes
are copied into ramfs through production VFS create/write operations. They are
never passed directly to the normal executable loader. This is an initial image
packaging mechanism until disk-backed boot, not a second executable namespace.

Launch A/B/C by ordinary VFS paths using the same resolver, byte-oriented naming,
mount traversal and location ownership as filesystem callers. Userspace can list,
read, replace and unlink these files through existing calls. Exercise execution
from another directory and mounted instance in qualification. No name-to-built-in
image dispatch or fallback to a linked-in raw program is permitted.

Introduce an internal process-construction API taking an explicit filesystem
context, path and startup argument. It returns an unpublished, fully initialized
process/thread or a typed error. Existing boot code grants IPC authority and then
publishes it through the scheduler. M12a will consume this loader behind its own
approved spawn API; no public process-spawn syscall is added in M10.

## Complete payload migration

Account for every source and generated program currently under `payloads/`.
The default guest destination is `/tests/<program>` in qualification images.
Programs used by normal boot live under `/bin/<program>` in both image variants;
their justification for being outside `/tests` is their normal demonstration role,
not an exemption from VFS loading. `/tests` denotes a guest directory, not a
required relocation of host source files. Qualification-only artifacts are omitted
from normal images.

| Current sources or artifacts | Destination or justification |
| --- | --- |
| `print.c`: A/B/C | `/bin/A`, `/bin/B`, `/bin/C`; normal boot workloads |
| `ipc.c`: coordinator/worker | `/bin/ipc_coordinator`, `/bin/ipc_worker`; normal IPC demonstration |
| `filesystem.c`, `filesystem.rs` | `/bin/filesystem`, `/bin/filesystem_rust`; normal filesystem demonstrations |
| `tests.c`, `vm.c`, `demand.c`, `threads.c` and every compiled variant | `/tests/<program>`; isolation, VM, scheduling and synchronization qualification |
| `example.c`, `example.rs`, `binding.rs`, `sync_binding.rs`, `attach_binding.rs` | `/tests/<program>`; C/Rust wrapper qualification |
| `semaphore.c`, `sem_cancel.c`, `ipc_tests.c`, `ipc_probe.c`, `sync_probe.c`, `attach_probe.c`, `heap_probe.c`, `vfs_probe.c` | `/tests/<program>`; subsystem qualification callers |
| `fs_errors.c`, `fs_failures.c`, `fs_races.c`, `fs_cancel.c` | `/tests/<program>`; filesystem error, rollback and concurrency callers |
| New malformed ELF and other loader fixtures | `/tests/<fixture>`; ordinary files intentionally rejected by the production loader |
| `entry.c` | Linked into each applicable ELF; no independently executable image |
| `lib/gultall.h`, `lib/gultall.rs`, `support.h`, `fs_support.h`, `mutex.h`, `semaphore.h` | Compile-time libraries/helpers linked into consuming programs; no independent runtime image requiring a VFS file |
| `link.ld`, `README.md`, intermediate objects and rlibs | Host build/documentation inputs or intermediates; not guest executables |

All userspace qualification launches, including fault, bad-stack, privileged
instruction and exact-register-state probes, must use the production VFS ELF
loader. Valid ELF containers can contain deliberately faulting instructions.
Remove the raw-image userspace constructor rather than retaining a test bypass.
Malformed ELF tests also load ordinary VFS fixtures and assert production rejection.
Kernel-only mechanism tests and private observation/injection hooks remain kernel
code; they do not substitute for loading or running a userspace executable.

Keep one build inventory recording artifact names, normal/qualification inclusion
and guest paths, and use it for seeding files and checking migration completeness.
Every generated userspace executable must have a guest path; new exceptions must
be individually justified in the implementation documentation and handoff.
Embedded ELF bytes may only seed VFS files, never bypass lookup or loading.

## Supported ELF and mapping contract

Support static, little-endian ELF64 ET_EXEC for x86-64, with ordinary PT_LOAD
segments and an explicit ELF entry point. Reject dynamic linking, interpreters,
TLS requirements and unsupported executable features rather than ignoring them.
Non-loading descriptive headers may be ignored when they impose no runtime
requirements. Extended program-header numbering is unsupported initially.

These static-only restrictions are M10 loader policy, not permanent process or VM
invariants. Keep image validation and segment mapping separable from process
construction, permitting future load bias, multiple images per address space and
versioned startup metadata. Shared libraries and runtime dynamic loading are
scheduled for M46a, followed by the native toolchain in M46b.
M10 does not implement dynamic linking, relocation, TLS or runtime module lifecycle.

Validate magic, class, endian/version, machine/type, structure sizes, complete
program-header bounds, checked offset/address arithmetic, filesz <= memsz,
file extents, alignment and offset/address congruence. Reject empty images and
entries outside an executable segment's memory extent. Require readable load
segments; reject unknown load permission bits and writable/executable mappings.
Reject overlapping page-rounded load extents rather than merging conflicting
permissions. This deliberately requires the native linker to separate segments
at page boundaries; it is not a promise to accept all static third-party ELFs.

Every segment must lie in the existing user address envelope, exclude the null
page, and avoid startup/stack/guard reservations and other mappings. No fixed
segment-count, image-byte or one-page code ceiling is introduced. Resource limits
come from address validity, representable ELF structure sizes and fallible memory
allocation. Program-header traversal need not use a fixed-size array.

Allocate private zeroed frames eagerly, copy the file-backed bytes, zero BSS and
page padding, and map with ELF-derived RX, R/NX or RW/NX permissions. Ramfs pages
are never executable process backing and have no writable alias to process text.
Each process owns its mappings and can outlive file modification or unlink.
Construction and partial rollback reuse Space ownership and preemptible retirement.

## Executable consistency and concurrency

Take a complete private, fallibly allocated segmented snapshot of the selected
regular file under its inode's existing sleeping content lock, then release that
lock before parsing and mapping. Size observation and copying occur under the
same lock. This is a point-in-time snapshot of the file's committed contents.
Writes commit in separately locked chunks, so a snapshot may capture a partially
completed write, including a mixture of old and new bytes. Concurrent executable
replacement is not transactional; the loader does not promise a complete pre-write
or post-write image. Write chunks and truncation cannot change the file while the
snapshot is copied. The private copied bytes remain immutable during parsing and
mapping, regardless of subsequent file changes. Unlink after resolution does not
invalidate the pinned inode. Changes to the pathname after resolution do not
retarget a load.

The founder approved these snapshot semantics following the M10 design review.
This approval resolves the concurrency-contract finding; the remaining proposed
contracts retain their approval status stated above.

The copy temporarily costs one image's file bytes plus process backing. ENOMEM
is an ordinary load failure with full cleanup, including snapshot metadata and
partially built address spaces. Do not introduce permanent write denial for
executing files, a global loader lock, or a global execution lock. Only the selected
inode is serialized during copying. A future backend must implement the same
snapshot guarantee or explicitly revise this contract before use by the loader.

## Startup, errors and ownership

Preserve the existing version-1 startup record, initial register convention,
bootstrap startup page and stack/guard layout for current callers. Reserve those
pages independently of ELF segments. Stop treating the startup page as an ELF
data-segment substitute: native data/BSS may occupy independent RW/NX segments.
Use the ELF entry instead of assuming CODE for ordinary ELF processes.

Kernel reaper construction remains separate from userspace ELF loading; it is a
kernel thread, not a userspace payload. No raw-image userspace constructor remains.

Distinguish filesystem lookup/type failures, malformed ELF, unsupported features,
allocation failure and cancellation internally. No partially runnable child,
startup grant, frame or filesystem reference survives a failed construction.
Caller owns an unpublished result until successful scheduler publication and
must discard it if subsequent startup-grant preparation fails. No syscall number,
descriptor, rights, clobber or wrapper signature changes are planned. Verify and
document consistency of docs/SYSCALLS.md and both libraries; update their startup
or image-layout descriptions if affected.

## Validation and debt

Use host parser tests for malformed headers, overflow, truncated extents,
alignment, entry validation, reserved collisions and permissions. Guest tests
must exercise the production resolver, snapshot, mapping and process publication:
multi-page text/data, zero BSS, entry selection, private writable data, text-write
and NX rejection, mounted/relative paths, unlink lifetime, snapshot/write/truncate
races and injected allocation failures with exact reclamation. Pause a multi-chunk
write after its first committed chunk and verify that a snapshot captures those
intermediate contents. Then resume mutation after snapshot acquisition and verify
that the captured bytes and resulting process mappings remain unaffected. Verify no failed
load publishes a task. Verify every generated userspace executable is represented
in the build inventory and seeded at its declared VFS path. Existing qualification
callers must execute through these paths, with no direct embedded-image launch.
Run on one/four QEMU CPUs.

Build the full normal image and observe A/B/C loaded from `/bin`, their continued
preemption/SMP progress and the existing filesystem, IPC, synchronization, demand
and committed-memory demonstrations. Add guest verification that `/bin` contents
are readable ELF files via normal filesystem calls. Run rustfmt, configured Clippy
checks and a curated affected ownership/VM/VFS regression selection; broader
qualification is justified where constructor changes affect shared infrastructure.

ThinkPad preservation remains required and unverified until physically exercised.
Earlier QEMU-only exceptions do not apply to M10. No hardware waiver is assumed.

ALLOC-001 is independently resolved by accepted M9d. Open FS-001 (before M13),
FS-002 (before M23), HANDLE-001 and ALLOC-002 (before M17) retain their recorded
early workload triggers; the small boot-file set alone does not establish those
triggers. PAYLOAD-001's ongoing reference/library maintenance remains mandatory.
No existing debt is declared closed by this proposal.
