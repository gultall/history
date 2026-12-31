# M9c: userspace filesystem integration

Implementation on local `milestone_09c_dev` from accepted M9b
`1d172d6bee64e62d633f69db55e7f0cd40efcb93`. Independent acceptance is pending.
The implementation follows [the prepared design](M9c-DESIGN.md); this document
records concrete contracts and does not assert milestone approval.

`filesystem.rs` connects calls 27–36 to the existing VFS and ramfs. The boot-owned
namespace has an in-memory root and a second instance at `/mount`. It lives until
reboot; it is the same namespace for all process lookups, ordinary opens and the
future M10 loader. There is no userspace mount interface, shell, executable loader
or new IPC delegation facility in this milestone.

Process construction explicitly supplies a filesystem context (kernel reaper has
none). It is fallible before task publication. Each context owns a cwd location;
threads share it. A short process-local lock only clones/replaces location owners;
old location graphs are released outside the lock. Relative operations retain a
snapshot. Detached cwd, removed ancestors and mount parent traversal retain the
M9b location graph's identity and iterative allocation-free reclamation behavior.

The existing process handle table owns filesystem opened objects, identified by
type 6, and grants file read/write/metadata/truncate or directory enumeration/
metadata rights. Opening checks the actual inode kind; incompatible rights are
rejected. Rights are immutable. Table lookup clones the object reference before
releasing synchronization. Close races use that pin; unrelated backend operations
hold no process lock. File/directory kind and identity remain visible in metadata.
Filesystem objects have no IPC representation and cannot be published/delegated.

`Shared::new_small` and `HandleStorage::filesystem` use M9a allocation for these
new objects and handles. Legacy IPC objects, attachment batches and entries retain
their frame backing and retirement hooks. Shared storage records which backing it
owns; final release takes the allocation token before destroying its containing
node. Handle close does likewise. Retirement, truncate and close allocate nothing.
Process final destruction occurs only after all member continuations quiesce,
releasing handles and cwd with the existing process and reaper ownership model.

Create-exclusive open reserves handle backing and a monotonic handle ID, then
prepares an opened object before VFS creation. M9b prepares all membership, name,
inode and location backing before its locked namespace commit. Filesystem handle
installation cannot allocate or acquire fallible IPC RECEIVE authority after
publication. No returning failure leaves an unexpected created entry. A commit
that wins before process cancellation persists; syscall-local owners unwind
before cancellation can discard the continuation. Partial writes remain visible.

All descriptors are copied before use, and all path bytes are private snapshots.
`fs_bytes.rs` adapts counted kernel slices and segmented owned bytes to the same
VFS resolver/name operations. Long paths/names do not require contiguous heap
storage or gain an arbitrary ceiling. Backend file I/O remains unchanged and
shares authoritative sparse ramfs pages across opens. No per-open content cache
exists. Read/write stage at most 512 bytes per iteration, returning the completed
prefix after later user-copy, allocation or cancellation failure. Offset/count
and whole user interval arithmetic are checked before any I/O.

Outputs use resident writable VM guards before filesystem locks, retaining those
guards through copy completion. Metadata is fixed-size; enumeration/getcwd use
fallible segmented output staging and copy complete names/paths only on success.
Descriptor/output aliasing is safe after input snapshots. Enumeration name/result
outputs must be disjoint. The VM guard stabilizes mappings, not concurrent user
writes; callers must synchronize their own memory accesses. There is no filesystem
work under an IPC condition lock. The existing permissive access context remains
at traversal, mutation and target-object authorization boundaries.

[The syscall reference](SYSCALLS.md#filesystem-calls-2736-m9c) and both native
libraries define exact versioned layouts, numbers, outputs, clobbers, rights,
errors, partial progress and unsafe caller obligations together. Calls 0–26 keep
their existing contracts; call 13 additionally closes filesystem handles, and
existing export type restrictions explicitly exclude them. PAYLOAD-001's standing
maintenance obligation is fulfilled by the same change. No command-line program
interface/ELF command-description metadata exists yet (M14).

Normal boot launches real C and Rust filesystem callers alongside the inherited
workloads. They create, read/write, inspect, list, unlink and navigate, checking
identities and content across mounts. C also tests successive detached ancestors,
recreated names, sparse zero-fill and truncate/regrowth. These remain linked-in
bootstrap programs under the inherited one-page code-image limit until M10.

Qualification adds production-wrapper C callers for malformed descriptors,
rights/type/stale handles, IPC rejection, user-pointer faults, cross-page inputs,
9,000-byte names, output aliasing, range errors and partial-copy progress. Guest
hooks control per-continuation allocation failure at heap/frame sites and exact
frame baselines; failed create/open leaves no namespace entry. File radix growth
failure checks the precise count/size and successful retry. Actual zero-free-frame
close/truncate and process cancellation/retirement exercise allocation-free paths.
Controlled thread races verify in-flight close pins, relative-lookup cwd snapshots
and shared chdir. Cancellation pauses before create commit, after namespace commit,
after a committed 512-byte prefix, and at zero free frames. Surviving userspace
callers verify preserved contents and remove remaining entries. Guest assertions
require exact resource recovery and, on SMP, callers observed on multiple CPUs.

The inherited allocator suite now accounts for permanent VFS owners rather than
assuming an empty global heap. Its controlled empty-slab races use a separate
512-byte class; typed test owners use 1024-byte alignment, preserving exact refill,
reclamation, rollback, frame-reuse and zero-memory assertions. Existing M9b and
IPC/VM/synchronization regressions remain enabled. Host tools only boot, observe
markers, enforce deadlines and reject missing or contradictory evidence.

BOOT-001, VM-001, FB-001, DOC-001 and PAYLOAD-001 retain their independently resolved
statuses. No new blocking debt is deferred or declared closed. Initial access
policy remains permissive; ramfs data is volatile; filesystem delegation, rename,
ACLs and spawn/inheritance retain their later milestone scope. No physical
ThinkPad validation is claimed or waived by this implementation. Executed evidence
and any unverified criteria are recorded in the handoff and evidence directory.
