# M9b: VFS namespace and ramfs implementation

Local implementation on `milestone_09b_dev`, based on independently accepted M9a
`e83fc9b9eab646a6d2f30226bf6c039231a2d0f7`. This records implementation choices
within the [M9b proposal](M9b-DESIGN.md), not independent acceptance or founder
approval of new product requirements. See [Git ownership](../git_for_gultall.md).

## Interfaces and boundaries

`vfs::Namespace` constructs a ramfs root from a fresh `ramfs::Instance`, resolves
absolute/relative byte paths from explicit retained locations, creates exclusive
children, removes files/empty directories, attaches additional instances, returns
metadata, enumerates directories, reconstructs paths and performs positional file
I/O/truncation. All entry points take an explicit `AccessContext`; the current
policy grants traversal, parent mutation, metadata and data access permissively.
No temporary ACL/mode convention is introduced. Inputs are stable, valid kernel
buffers, never userspace pointers, implicit process cwd state or process handles.

`Location = Strong<Place>` pins the exact object incarnation and mount context.
`Place::{metadata,read,write,truncate}` are retained-resource operations independent
of namespace lifetime; namespace wrappers first validate namespace membership and
then use those same operations. Future opened resources and executable readers
must retain these locations and use this backend, rather than implement another
file store. M9c supplies process context, granted rights and user-copy semantics.

`ramfs::Inode` is the statically dispatched backend boundary: `NodeOps` defines
positional kernel-buffer I/O and truncation; inode metadata and a prepared
`DirectoryGuard` define stable directory transactions. The resolver never inspects
file-page storage. The common directory index holds VFS membership records, so a
backend cannot secretly manufacture another detachment flag or delete an entry
outside the namespace commit protocol. An additional backend can dispatch behind
these inode/instance operations and directory transactions; backend registration,
persistent cache fill/writeback and a public mount administration ABI are deferred.

Metadata reports filesystem instance ID, inode ID, type and regular-file byte size
(directory size is zero). There are no timestamps or ownership identities yet.
Files and directories, names, memberships, locations, index links and radix nodes
are dynamically allocated through M9a. Directory lookup/enumeration use a linked
index with linear scans, trading throughput for a small, fallible implementation
without a population ceiling. Future index changes need not change cookies or
membership identity.

## Path and error contract

Names are exact case-sensitive byte strings excluding NUL, `/`, empty names,
`.` and `..`. No UTF-8 requirement or arbitrary filename/path/depth limit exists.
Names through one page use byte allocations; larger names use segmented ownership.
Paths are caller slices, not NUL-terminated strings. Empty paths return NotFound;
embedded NUL returns Invalid. Repeated separators are accepted. Components are
resolved in order, including checking directory type before `.`/`..`, so
`file/..` returns NotDirectory. Trailing `/` requires a directory. `/..` remains
at the namespace root. Relative traversal uses the supplied retained starting
location. Locations from another namespace return Invalid.

Mutation takes a retained parent plus one ordinary filename. Resolve the parent
through the ordinary resolver first when implementing a path-based caller. Invalid
final names (including `.`/`..`) return Invalid. Duplicate exclusive creation returns
Exists; missing entries return NotFound; file/directory mismatches return
NotDirectory or IsDirectory; a nonempty directory returns NotEmpty. Live mount
protection returns Busy before testing directory emptiness. Root attachment is
unsupported and returns Busy; a root cannot be removed by an ordinary filename.

NoMemory represents allocation exhaustion, Overflow checked arithmetic, identity
or directory-cookie exhaustion, Range insufficient output capacity, and Cancelled
sleep-lock acquisition cancelled before ownership. Error priority follows the
checks in each operation; it does not promise to diagnose a namespace error before
all private preparation failures. Namespace creation/removal/attachment are
all-or-nothing. Failed preparation releases its private state and publishes nothing.
IDs are globally nonreused u64 values; failed preparation can consume IDs. Counters
permanently stop at their exhaustion sentinel instead of wrapping.

Enumeration returns one complete name, inode identity, type, length and next cookie
or None at end. Cookie zero starts with `.`, then `..`; ordinary entries have
monotonic cookies starting at three. Callers pass the returned cookie unchanged
on the next call. Range leaves the output untouched. Cookies are never recycled;
insertion after a call may appear subsequently and removal may omit an entry.
Enumeration identifies a mounted child's visible root inode, consistent with
lookup. It is not a snapshot. Path reconstruction returns the byte count without
a terminator, requires full capacity, and reports NotFound if any retained ancestor
is detached. Recreated names never substitute for those ancestors. Concurrent
changes may invalidate a successfully reconstructed path immediately afterward.

## Ownership and retirement

Each successful child creation publishes one `Membership` containing immutable
identity/name/inode, a cookie assigned before publication, and one atomic attached
flag. Independent lookups share that record. Removal release-stores false;
consumers acquire-load it. Cookies use an atomic only to allow private preparation
to assign a value without mutating through shared Rust references; published
cookies never change. The parent directory owns a linked index entry while attached.

Locations own their membership, mount and parent location. Mounts own a synthetic
root membership/inode and, except for the namespace root, a covered location in
the parent mount. A root location has an explicit root tag. Mounted-root parent
traversal reaches the covered location's parent. Instance state has no reverse
owning edge to an inode or mount; inodes retain instance state. Namespace mount
records are the only mount registry. Instance mounting is a one-time transition;
there is no unmount/reuse operation in M9b.

A retained child deliberately retains ancestors and may thereby retain their
still-linked subtrees. Detached directories support metadata, enumeration and
parent traversal, but creation through them fails NotFound. Unlinked regular-file
I/O remains valid. All these are live ownership costs, not cache leaks. There is
no global location cache and no cycle or self-owning root. Final reference release
reclaims otherwise unreachable ancestors and their contents.

`fs_ref::Strong<T>` adds slab-backed reference storage without changing existing
IPC `shared::Shared<T>` allocation or retirement hooks. It retains the original
opaque allocation token in the reference node. Clone increments a pinned count;
last release uses acquire/release ordering. `Retire` transfers each owning graph
edge into a caller-local intrusive zero-reference worklist before value destruction.
Worklists allocate nothing and are drained iteratively, with no global execution
or retirement lock. Implementations must clear all graph edges in `retire` to
preserve stack bounds; VFS inode, membership, location, mount and instance types do
so. The graph is acyclic by construction; this is reference counting, not a cycle
collector. Production APIs expose no safe raw ownership reconstruction.

## Synchronization and ordering

Every inode has an object-local, preemptible, cancellation-aware `SleepLock`.
The namespace has a separate sleeping topology lock. Ordinary data I/O never
acquires topology protection. Operations on different files/directories can run
concurrently. Nested directory locks follow parent before child, then topology;
topology holders never acquire directory locks or invoke backend operations.
Topology sections perform no allocation, user copy or final object destruction.
Path reconstruction copies only retained immutable kernel name bytes there.

Lookup pins an entry and prepares its location under the parent directory lock,
then selects an uncovered child or covering mount under topology protection while
still retaining the parent lock. Locks are released before descending/constructing
a mounted-root location. If lookup wins before attachment/removal, its location
survives and is never retargeted. Later lookups see the new mount or missing name.

Create prepares inode/name/membership/location/index backing before locking the
parent. Under that lock it checks attachment, exclusivity and cookie capacity,
then publishes with no fallible work remaining. Empty-directory removal holds
parent and target locks through its emptiness check and topology decision. Mount
protection is checked before emptiness; success detaches the shared membership
under topology protection, removes its index link infallibly after releasing
topology, and drops detached references after releasing directory locks.

Attachment prepares root/mount/index storage first, locks covered parent then
covered directory, then validates attachment along every retained ancestor,
absence of a hiding cover, and single-instance ownership under topology protection.
Publication is infallible. Keys use mount ID and membership ID, never recyclable
pointers or names. Mountpoints and every namespace ancestor of a mount, including
across nested mounts, are protected from removal. Detached/replaced memberships
cannot be resurrected by an attachment prepared against the old identity.

## File pages and partial progress

Each file owns a sparse 16-way radix tree over all 52 page-index bits of a u64 byte
offset. Thirteen nibble edges plus the root give at most fourteen metadata nodes
on a new path. Fanout keeps each node within the 1024-byte slab class, asserted
at compile time. This is an address/layout bound, not a resource population limit.
A leaf exclusively owns one initialized 4096-byte content frame. Existing-page
writes reuse it. Missing pages read as zero and sparse growth allocates no pages.
Ramfs pages are authoritative and cannot be evicted while live; no duplicate cache,
disk copy, swap, writeback or durability guarantee exists.

Reads return actual count, zero at EOF. Writes validate the entire offset/length
interval before mutation and return a committed contiguous prefix. Zero-length
writes have no content effect. No-progress allocation failure returns NoMemory;
a nonempty request never returns zero for exhaustion. A positive short count
preserves the committed bytes/size and leaves the unwritten suffix unchanged or
sparse; retry advances offset and input by that count. Cancellation after progress
also returns the positive prefix. Both libraries/syscalls for this behavior belong
to M9c, including EFAULT prefix accounting.

Writes use a fixed 512-byte stack staging buffer, filled from stable kernel input
before acquiring the inode lock. Each step ends at or before a page boundary.
A missing page and its entire missing radix suffix are constructed privately;
failed preparation drops them without changing the live tree. Content and logical
size are committed together under the inode lock. Multi-step writes can interleave
with reads, other writes and truncation; there is no whole-write atomicity promise.

Truncation is atomic under the inode lock. Shrink zeroes the retained final-page
tail, detaches later pages/empty index paths and changes size without allocation.
Regrowth cannot reveal discarded data. Detached index trees are destroyed after
unlocking through an iterative intrusive worklist. Pruning uses recursion bounded
by the thirteen architectural radix levels, never by file population or directory
depth. Tree/ancestor destruction itself is iterative, including at zero free frames.
No backend operation takes a VM lock or performs user copies.

## Validation and standing obligations

`just qualify-m9b` boots one/four-CPU 128 MiB guests. Kernel test continuations
call production APIs; the small C `vfs_probe` uses existing wrapper call-through
for the private qualification-only 0x149 hook. Host tools boot, observe, enforce
timeouts and reject missing/contradictory evidence. There is no filesystem syscall
in the normal image and no simulated process filesystem handle.

Coverage includes exact byte/metadata checks across three mounted instances,
retained locations after unlink/namespace teardown, independent shared detachment,
9000-byte names, ordered path parsing, monotonic enumeration cookies, sparse reads,
page reuse, truncation/regrowth, short writes/retry, every private radix allocation,
constructor/location/create/mount rollback, identity/cookie exhaustion, actual
zero-frame cleanup, cancellation after a committed prefix, 1200-deep/300-wide
retirement and simultaneous same/different-file operations. Controlled two-thread
races require actual sleeping-lock contention before releasing the winning
lookup/create/remove/mount continuation. Four workers rendezvous and require
multiple observed CPUs in an SMP guest. Test phase stack usage is bounded; large
name buffers use static test-owned sleeping storage instead of task stack arrays.

The reference and C/Rust wrapper libraries are unchanged: no production syscall,
register/descriptor layout, rights, clobber, error or user-copy contract changed.
The new private hook is absent from normal dispatch. PAYLOAD-001's standing
maintenance obligation is verified, not waived. BOOT-001, VM-001, FB-001 and DOC-001
retain their independently resolved status; no new blocking condition was reached.
No debt is declared closed here. No new unresolved deficiency is deferred.

See the [implementation evidence](../qualification/evidence/m9b/README.md) and
[handoff](../MILESTONE_HANDOFF.md) for executed results. Physical ThinkPad validation
remains unverified; previous QEMU-only exceptions do not apply to M9b.
