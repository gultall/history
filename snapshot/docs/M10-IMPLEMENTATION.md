# M10: Executables from the VFS

Implementation branch: `milestone_10_dev`. Accepted base: M9d,
`96d6eb6fccaf57a0224e8fd6fcda51a99db0b20d`. Implementation is submitted for
independent review, not accepted. See [handoff](../MILESTONE_HANDOFF.md) and
[evidence](../qualification/evidence/m10/README.md). The founder assigned M10
implementation using the [design contracts](M10-DESIGN.md), including the
previously approved committed-chunk snapshot semantics.

## Packaging and integration

`tools/gultall.py::link_payload` independently links each C/Rust executable as
ELF64. The inventory records artifact names and guest paths: the seven normal
workloads A/B/C, IPC coordinator/worker and C/Rust filesystem programs live in
`/bin`; every qualification-only executable lives in `/tests`. Normal images
omit qualification programs. `build/payload_inventory.json` records the selected
image's inventory; its generated Rust counterpart supplies the sole userspace
byte-embedding site, `executable::seed`.

Seed data becomes ordinary writable ramfs files through VFS create/write, after
filesystem bootstrap and before process construction. Every launch, including
malicious instruction and exact-register-state probes, passes a path to the
production constructor. There is no raw-image userspace constructor, fallback or
built-in program-name dispatch. `/bin` and `/tests` use ordinary namespace and
byte-oriented filename rules, mount traversal and access checks. The normal C
filesystem program reads `/bin/A`'s ELF magic and enumerates A/B/C through native
filesystem calls. Kernel-only mechanism tests remain kernel code.

The design's migration table accounts for all preexisting payload sources,
variants, helper libraries and build inputs. New `elf_probe.c` produces three
`/tests/elf_probe*` permission/execution fixtures; `loader_control.c` produces
`/tests/loader_control`, a guest timing entry. All new generated programs use the
same inventory and loader. Invalid ELF and snapshot-race files are created under
`/tests` by guest VFS tests. A temporary executable copied to `/mount/elf-copy`
is explicitly outside `/tests` to qualify executable lookup across a mounted
filesystem; it is removed by the test. No source or generated executable is
exempt from VFS loading.

The packaged kernel is `build/gultall.boot.elf`, produced by pinned LLVM objcopy's
`--strip-debug`. Full host symbols remain in
`target/x86_64-unknown-none/release/gultall`. Limine reads the whole ELF, including
non-loadable debug information; embedding every test ELF enlarged host DWARF
past its available loader memory in a 128 MiB guest. Stripping only the boot
copy fixes that failure without raising test RAM or discarding debugging data.

## Loader and ELF contract

`task::construct_path(context, path, argument)` consumes an explicit filesystem
context and full u64 startup argument and returns an unpublished Task or typed
`LoadError`. The context becomes the child's filesystem context. The existing
private `construct(path, label)` convenience creates a root context for boot/test
callers and translates typed errors to the older internal `gultall_core::Error`.
The initial startup argument for these callers remains their label. Callers may
prepare selected grants and replace the startup record before publication.

`executable::snapshot` pins the resolved location, checks read access and obtains
complete private segmented bytes. `core::elf::Image` validates immutable bytes
without allocating, independently of process construction. `executable::map`
creates private eager mappings and returns the ELF entry. The separate kernel
reaper constructor has no userspace image or filesystem context.

Supported images are little-endian, System V ABI ELF64 ET_EXEC for x86-64, with
readable PT_LOAD segments. The parser checks structure/version/machine fields,
program-header bounds, checked file/address arithmetic, filesz <= memsz,
alignment/congruence, user bounds, reserved pages, page-rounded overlap and an
entry within an executable segment. W+X and unknown load permission bits are
rejected. Interpreters, dynamic linking, TLS, extended program-header numbering,
executable stacks and unknown runtime headers are unsupported. Null, note,
PHDR, GNU unwind and RELRO descriptive headers are ignored; RELRO does not
promise runtime relocation or post-relocation permission transitions.

There is no artificial segment, code-page or image-byte limit. ELF's ordinary
16-bit program-header count, user address envelope and available fallible
storage bound construction. Extended numbering is deliberately unsupported.
The linker separates PT_LOAD segments at page boundaries. Page-rounded
segment overlap is rejected rather than merged. This initial static policy is
not a promise to accept all third-party static executables; dynamic loading
is scheduled for M46a.

Each mapped frame starts zeroed; file-backed bytes are copied, leaving BSS and
page padding zero. Permissions are RX, R/NX or RW/NX. No ramfs frame backs process
text or data. Startup DATA at 0x600000, the stack at 0x800000 and its two guards
are reserved independently of segments. RDI still points to the version-1
startup record at DATA+16; the ELF entry supplies RIP. Existing startup grants,
registers, stack alignment and syscall conventions are preserved.

## Ownership, concurrency and failure

The inode's existing sleeping content lock covers both size observation and the
entire snapshot allocation/copy. Chunked writes and truncation cannot interleave
with that copy. A snapshot can observe a partially completed multi-chunk write;
replacement is not transactional. The resolved inode stays pinned across unlink,
and pathname changes cannot retarget an acquisition. The lock is released
before validation or mapping. Later write/truncate/unlink cannot alter private
snapshot bytes or process mappings. Only the selected inode is serialized;
there is no global loader/execution lock.

Snapshots allocate a fallible segmented buffer, temporarily costing the complete
file plus eventual process backing. Unrepresentable sizes fail with filesystem
Overflow; OOM is an ordinary failure. Snapshot filling visits mutable storage
segments once. Mapping seeks once per ELF segment then consumes bytes sequentially,
avoiding repeated prefix scans per mapped page. Program-header/overlap validation
uses repeated scans bounded by the ELF header count; no segment array is needed.

Errors distinguish filesystem failures (including cancellation), malformed ELF,
unsupported ELF features and allocation failure. Validation precedes shell
construction. Partial address spaces and failed shells use existing Space
ownership and the allocation-free, preemptible reaper. A successful result belongs
exclusively to its caller until `publish` or `discard`. Boot startup-grant failure
discards the unpublished task. No failed load publishes a runnable process.
Cancellation during VFS acquisition unwinds ordinary owned resources.

## ABI, debt and validation

No production syscall, descriptor, rights, clobber, register convention or error
contract changed. `docs/SYSCALLS.md` and both `payloads/lib/gultall.h` and `gultall.rs`
were checked against startup construction and dispatch; their existing version-1
startup layout and pointer/VM obligations remain correct. No wrapper edit is
needed. Both libraries rebuild and execute through VFS-loaded C/Rust callers.
The obsolete image-size and data/BSS restrictions in payload authoring instructions
are replaced. ELF command metadata is not introduced before M14.

Allocator regressions previously assumed the 1024-byte class and small-name
classes were empty. Seeded ramfs radix nodes/names now legitimately retain those
slabs. Refill tests use the otherwise-unused 512-byte class; zero-frame tests
exhaust its existing slots before asserting refill failure and compare measured
released backing. This preserves actual exhaustion and exact recovery checks.
Mutable segmented traversal has disjoint-slice regression coverage.

ALLOC-001 is already independently resolved by M9d. FS-001 (before M13), FS-002
(before M23), HANDLE-001 and ALLOC-002 (before M17) retain their approved deadlines;
these small boot directories and unchanged IPC workloads establish no early
blocking trigger. Snapshot sequential copying does not close path-processing
FS-001. No debt is declared closed and no new nonblocking debt is recorded.

`just qualify-m10` runs actual guest loading and inherited ownership, VM, heap,
filesystem, IPC, attachment and synchronization regressions on one/four CPUs.
New checks cover multi-page execution, nondefault entry, private data/zero BSS,
text-write/NX faults, relative/mounted paths, invalid files, frame-failure sweeps,
exact reclamation, cancellation, and controlled snapshot/write/truncate/unlink
lifetimes. Host tools observe rather than implement these guest operations.
Executed commands and results are recorded in the evidence/handoff.

ThinkPad preservation remains mandatory and unverified: this environment supplied
no physical execution. Earlier milestone QEMU-only exceptions do not apply.
The implementation can be independently reviewed, but unconditional milestone
acceptance requires the missing hardware evidence or an explicit founder decision.
