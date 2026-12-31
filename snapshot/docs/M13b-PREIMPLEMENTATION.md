# M13b focused review: process environments

Status: implementation authorized by the subsequent M13b implementation assignment.
The focused design was approved by the founder; its earlier hold is superseded.
Historical approval record: implementation was explicitly
on hold: the founder instructed, "Mark M13b as approved but do not begin
implementation." Approval applies to the design below, including the resource
funding clarification and in-tree migration/API-001 amendments. This is not
milestone implementation acceptance. Do not begin implementation until the
founder subsequently authorizes it.

Founder feedback authorizes migrating all in-tree userspace to the updated
spawn/startup interfaces while retaining earlier versions, and recording general
legacy API cleanup at M47b. That feedback alone did not approve the whole
proposal. The subsequent express design approval above supersedes the pending
approval status while explicitly withholding permission to begin implementation.

Local branch: `milestone_13b_dev`. Accepted base:
`68168950154993bc2915f53196d7bd4f17113d62` (`milestone_13a`). After fetching,
local master, origin/master and the peeled accepted tag agree. The initial
working tree was clean. Development commits remain local; no push or tag.

## Scope and existing contracts

M13b adds environment transfer and native runtime operations without shell
assignments, environment builtins, variable expansion or PATH search. Preserve
the seat-fed shell, fixed `/bin` search, parser, status, history and init respawn.
Environment bytes grant no capabilities. Explicit ordered startup grants, their
rights and object lifetimes remain exactly the M12a/M12d contracts.

Current call 38 accepts only the 72-byte version-1 spawn descriptor. Its child
receives a 64-byte version-2 startup record. C entry currently rejects other
startup versions; Rust exposes the same layout. `process::spawn` privately
snapshots arguments, constructs an unpublished task, funds startup/grants and
the parent completion handle, then uses the existing atomic publication path.
Environment transfer will extend that transaction rather than introduce another
loader, environment syscall or kernel-resident environment dictionary.

## Proposed wire formats and compatibility

Keep the existing spawn descriptor and startup structs available under their
existing names/layouts. Add separately named extended types in both languages.
All fields below are little-endian u64 on the native x86-64 ABI.

The new **spawn descriptor version 2** is 88 bytes:

| Offset | Field |
| --- | --- |
| 0 | size = 88 |
| 8 | version = 2 |
| 16 | flags = 0 |
| 24–64 | Existing path, path_bytes, arguments, argument_count, grants, grant_count fields, unchanged |
| 72 | environment: address of counted-string descriptors |
| 80 | environment_count |

Each environment descriptor is the existing 16-byte `{address, bytes}` string
layout and includes the complete `NAME=value` bytes without a terminating NUL.
Count zero denotes an explicitly empty environment and ignores the array
address. The kernel never implicitly inherits an environment: userspace supplies
every entry. This keeps snapshot selection and authority selection explicit.

The new **startup record version 3** is 80 bytes:

| Offset | Field |
| --- | --- |
| 0 | size = 80 |
| 8 | version = 3 |
| 16–56 | Existing flags, argc, argv, grant_count, grants, reserved fields, unchanged |
| 64 | environment_count |
| 72 | envp: address of environment string pointers |

`envp` has `environment_count + 1` pointers, ends with a null pointer even for
an empty environment, and points to NUL-terminated strings. The startup record,
arrays, grants and strings reside in child-owned writable, nonexecutable memory,
valid until that process releases/changes those mappings or exits. They are
initial data, not a live kernel-maintained view after runtime mutations.

Compatibility is explicit: raw version-1 spawns continue producing version-2
startup records and an empty environment. Thus existing binaries and direct
callers continue working. Version-2 callers opt into version-3 children and must
target programs whose runtime understands it. Updated C entry and C/Rust startup
accessors accept both exact layouts; version 2 supplies zero environment entries
without reading beyond 64 bytes. Unknown versions, wrong sizes and nonzero flags
or reserved fields are rejected. Bootstrap init uses version 3 with an empty
environment. Migrate every in-tree program, C/Rust caller, entry shim and normal
internal launch helper to the new spawn/startup layouts. Keep old-version calls
only in explicit compatibility tests; production and ordinary qualification
workloads use the updated interfaces. Programs that do not need environment
entries explicitly pass an empty environment.

Retain earlier descriptor/data types, API entry points and kernel decoding paths
for compatibility; migration does not authorize their removal. General cleanup
of superseded versions is scheduled at M47b under
[API-001](../qualification/debt/API-001.md), rather than retaining old versions
indefinitely. Version numbers continue forward; cleanup does not require
renumbering the current interfaces to version 1.

## Validation, snapshots and failures

Names follow `[A-Za-z_][A-Za-z0-9_]*`; values may contain arbitrary non-NUL bytes,
including `=` and non-UTF-8 data. Empty values (`NAME=`) are present and distinct
from absent names. Missing `=`, empty/invalid names and embedded NUL are EINVAL.
Duplicate names in an explicit spawn/import environment are EINVAL rather than
depending on enumeration order. Runtime replacement retains the original entry
position; new entries append; removal preserves the relative order of survivors.

There is no fixed environment count, entry length or total byte ceiling. Checked
descriptor/count/startup-size arithmetic rejects overflow with EINVAL. Invalid
or nonresident user input returns EFAULT under the current resident-copy policy;
funding failures return ENOMEM. Cancellation and all existing loader/grant/spawn
errors retain their meanings. Error precedence across independently invalid
inputs is not promised. No input mapping is held across blocking or publication.

Privately copy descriptor arrays and entry bytes before validation/publication.
Callers must synchronize concurrent writes to those inputs until spawn returns;
as with arguments, a multi-buffer copy does not promise an atomic snapshot of
racing caller mutations. Once copied, parent memory and runtime mutations cannot
change the child snapshot. Parent, child and sibling storage never aliases.

Use the existing fallible kernel allocation and segmented storage. Build a
temporary fallible name index to validate uniqueness without quadratic population
scans. All storage, including that index and partially copied entries, has
iterative, allocation-free destruction. No kernel lock protects an environment
across processes. Startup construction stays private and preemptible; all
fallible environment work precedes the unchanged process publication commit.
Every failure frees temporary storage and discards any unpublished task through
the existing reaper, publishing neither child nor completion handle.

## Resource ownership and funding

The existing admission limit is **available managed physical memory**, shared
with other kernel allocations and userspace mappings. There is currently no
per-process kernel-memory charge, spawn quota, temporary-allocation budget,
memory-pressure reserve or spawn rate limit. This proposal does not imply that
such mechanisms already exist, or that ENOMEM alone provides fairness between
callers. The resource model below reuses physical admission; it does not add a
new promise to allocate memory later.

`memory::Frame::alloc` removes an actual frame from the locked `FRAMES` free
list and decrements its free count before returning ownership. An empty list
returns exhaustion (ENOMEM at the syscall boundary). `Frame::drop` returns that
frame and increments the count. `heap::Segmented` funds every segment through
this path, including its in-frame links; `heap::Owned` funds a slab slot or page
through the same allocator. Slab backing pages are already removed from the
same free list, with live-slot ownership maintained under the class lock. A
successful slot allocation need not consume a new frame, but never represents
unbacked storage. Empty slabs are returned to the frame allocator.

`Space::private_region` likewise obtains real data frames, page-table frames
and region metadata before a startup region can be published. Its `COMMITTED`
counter is a statistic for completed dynamic data commitments, **not** an
admission budget or a count of all allocated kernel memory. Temporary buffers,
slab backing, page tables and partially constructed child mappings are funded
by frame ownership even where they are absent from that statistic. It would be
incorrect to claim that this counter charges temporary environments to parents.

| Storage | Owner and funding | Release or transfer |
| --- | --- | --- |
| Input descriptor snapshot and copied entry bytes | Calling spawn transaction; actual frame-backed segmented storage and owned metadata | Drop on any error; after copying into startup storage, drop before child publication |
| Temporary uniqueness index | Calling spawn transaction; fallibly funded owned storage, containing references/offsets into its immutable snapshot rather than another string copy | Drop after validation, before allocating child startup storage |
| Child startup bytes, pointer arrays, terminators and alignment padding | Unpublished child Space; eager data frames, page tables and region metadata from the same physical allocator | Success transfers ownership with the child; failure transfers the unpublished child to the reaper |

There are two copies of environment strings at peak (kernel input snapshot and
child startup), not three: uniqueness indexing does not copy strings and there
is no separate private child-environment buffer before startup serialization.
Use the immutable input snapshot directly to fill child startup memory. Drop
environment descriptor storage when no longer needed, and release validation
scratch before child startup allocation. These lifetime constraints reduce
overlap without changing the snapshot or transactional publication contracts.

For N entries with B total entry bytes, storage is bounded by checked arithmetic
in N and B plus actual allocator rounding: descriptors consume 16N bytes, entry
storage consumes B bytes plus per-entry/segment overhead, and the index consumes
O(N) metadata. Version-3 startup includes 80 record bytes, 8(N+1) envp bytes and
B+N string bytes, alongside the existing argv/grant storage and page rounding.
The implementation must account for its concrete metadata layout and index
capacity policy when documenting/measuring peak use. Input bytes with aliased
addresses are still copied and funded per descriptor; no accounting assumes
that different descriptors refer to distinct parent mappings.

Do not precheck `free_count` and treat it as a reservation: concurrent callers
could consume those frames. Every allocation must acquire its actual backing
or fail and unwind. Nor may temporary buffers be funded by speculative demand
pages or an unchecked numerical commitment. At any instant, all concurrent
spawn construction, reaper-pending children, live processes and other allocator
consumers together remain bounded by the physically managed frame pool; each
live temporary allocation has a specific owner and consumes existing backing.

Repeated or concurrent huge attempts **can still cause substantial global
memory pressure**, ENOMEM in unrelated work, and allocation/copy/reclamation
cost. Failed unpublished child mappings can remain funded until the preemptible
reaper destroys them; they must not be described as synchronously reclaimed on
syscall return. They remain owned and unavailable for reallocation in that
interval, rather than escaping accounting. Snapshots and index storage owned by
the syscall unwind before it returns. No retry queue, retained failed-request
cache or deferred unfunded allocation is introduced.

Thus this proposal guarantees finite, physically backed admission and exact
ownership/reclamation, **not** per-process memory isolation, throttling or a
minimum amount of free memory for other callers. If preventing a caller from
using most available RAM is required now, that needs an explicitly approved
resource-budget policy covering spawn arguments, executable snapshots and
other existing kernel-copy paths as well as environments. No arbitrary
environment-specific ceiling is proposed as a substitute.

Add qualification for repeated failed and concurrent large-environment spawns:
measure free-frame/live-slot and completed-commitment baselines, identify peak
snapshot/index/child overlap, inject failures at each ownership transition, and
verify exact recovery **after reaper quiescence**. Exercise allocation failure
while earlier failed children still await reaping. These tests must distinguish
temporary pressure from retained allocations and must not claim fairness or
pressure isolation from eventual cleanup alone.

## Native runtime interfaces and ownership

Provide an owned `Environment` abstraction in C and Rust, initialized fallibly
from either accepted startup version or from explicit counted strings. A program
owns its current instance; no process-global kernel dictionary or libc port is
needed. Native code passes that instance explicitly to runtime functions. An
empty instance needs no allocation. Import copies strings; it never takes
ownership of, or frees, the kernel-created startup mapping.

The API provides lookup with a separate present/absent result, ordered entry
enumeration, set/replace, remove, clear/destruction, and spawn helpers accepting
either the current instance or a separately constructed replacement instance.
An empty replacement is explicit; a null pointer does not mean inheritance.
Missing removal succeeds without changing state. Invalid names return EINVAL.
All fallible operations return errors, and failed import/set/replace preserves
the existing instance. Self-referential set inputs, such as a value borrowed from
the same environment, are copied before any old backing is released.

Instances own dynamically sized storage without fixed population/byte limits.
Returned borrowed strings remain valid until mutation or destruction of their
own instance. C callers must serialize access to a shared instance, including
borrow use and spawn descriptor creation, with an existing userspace mutex or
equivalent synchronization. Rust APIs express exclusive mutation with `&mut`
and shared lookup/enumeration with borrows; sharing across threads requires a
lock. This is an explicit caller-synchronized runtime object, not an implicitly
thread-safe libc `environ`. Different processes/instances need no shared lock.
The kernel independently validates every spawn regardless of runtime checks.

Implement matching usable runtime APIs for both C and Rust and maintain the
living syscall reference and both low-level bindings in the same change. Reuse
the current VM allocation interfaces; do not create a second kernel allocator.
Runtime helpers build version-2 descriptors and preserve grant ordering/rights.
Keep legacy low-level wrappers usable unchanged.

## Init and shell integration

Init starts with an explicitly empty environment. It initializes its runtime
instance, and all service launches, including respawns, pass a snapshot of that
instance through the new helper. Existing JSONC schemas/configuration files
remain valid and unchanged; this milestone adds no per-service environment
configuration. Services initially receive an empty environment. No PATH is
seeded; the initial PATH policy belongs to M13c.

The shell imports its startup environment into its own runtime instance and uses
the inheritance helper for external commands. This prepares propagation without
adding syntax, builtins, expansions or lookup changes. Import failure reports an
error and exits unsuccessfully; init applies the existing delayed respawn policy.
Other commands may ignore their environment. An updated common entry accepts
both startup layouts without forcing every utility to allocate an environment.

## Implementation and validation plan

1. Implement versioned decoding, validation and private environment construction
   in `kernel/src/process.rs`, bootstrap startup handling in `task.rs`, and
   matching C/Rust layouts/accessors plus `docs/SYSCALLS.md`. Exercise legacy and
   new descriptors, invalid mappings, overflow, names/values and duplicate names.
2. Add C/Rust owned runtime operations and native C/Rust test programs. Test
   lookup/enumeration, empty versus absent, replacement/removal, ordering,
   self-aliasing, fallible growth and exact cleanup. Use sanitizer host tests for
   actual C runtime code and focused Rust tests where supported.
3. Integrate init/service and shell inheritance, keeping existing configurations
   and observable shell behavior. In guest programs launch inherited, explicit
   replacement and empty children. Mutate parent/child/siblings after snapshot
   boundaries and verify isolation through explicit synchronization, not sleeps.
4. On one/four QEMU CPUs exercise real spawn failures and allocation-failure
   injection through the affected construction stages, asserting no partially
   runnable child and exact eventual frame/slab recovery. Include large strings
   and populations across allocation boundaries, legacy callers/startup records,
   concurrent independent environments and unchanged capability reductions.
   Audit all in-tree spawn/startup producers and consumers for migration; isolate
   intentional old-version use in named compatibility tests.
5. Run configured formatting/Clippy, full image build, affected process/init
   regressions and a curated interactive shell/utility regression. Advance
   `config/version.jsonc` to 13b with implementation; check packaged data and
   actual splash pixels. Record commands/results and limitations in the handoff.

Host tools drive/observe guest tests; all environment mutation, transfer and
isolation assertions run in native code. M13b is QEMU-only; physical integration
remains M15. No build, runtime test or M13b capability is claimed by this proposal.

## Debt and review disposition

The accepted M13a review closes FS-001 and SHELL-001/002/003 and includes the cmp
and RTC corrections. PAYLOAD-001 is closed but its reference/both-library
maintenance obligation applies here. FS-002 (M23), HANDLE-001 and ALLOC-002
(M17, earlier upon demonstrated pressure) retain their recorded deadlines;
environment work does not itself activate those population/IPC consumers. Watch
actual test measurements for evidence requiring earlier correction. No debt is
closed, weakened or deferred by this proposal.

The founder requested API-001 during proposal feedback: retain older interfaces
now, migrate all in-tree userspace to the updated versions, and perform broad
legacy API/version cleanup at M47b. This is an additional prospective debt item,
not by itself approval of the remaining proposal or permission to implement it.

The founder's subsequent express approval covers the version-2 spawn/version-3
startup compatibility policy, identifier/duplicate semantics, resource funding
and ownership model, explicit owned runtime model, empty init/service environment
policy and in-tree migration/API-001 amendments. Algorithms and private storage
organization remain implementation decisions within these contracts once
implementation is authorized. The subsequent implementation assignment authorizes work within these contracts.
