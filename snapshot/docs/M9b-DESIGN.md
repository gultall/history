# M9b design proposal: VFS namespace and ramfs

Status: proposed architecture under the `Architecture: Required` rule in
milestones/. The founder approved the three-way M9 subdivision and its testing
boundaries; this does not itself approve all architectural details or accept an
implementation.

Implement on local branch `milestone_09b_dev` from accepted
M9a. [M9c](M9c-DESIGN.md) follows independent acceptance of M9b. Follow
[the Git workflow](../git_for_gultall.md); do not push or create acceptance tags.
The original preparation branch `milestone_09_dev` starts at accepted M8c commit
`8d520a5bf8f3003d1e549f52dc1b0dd20be8dc85` and contains design work only;
it is not an accepted implementation base.

## Scope and boundaries

Using the accepted [M9a allocator](M9a-DESIGN.md), implement production VFS and
ramfs interfaces for one coherent namespace: directories, regular files, paths,
metadata, enumeration, short reads/writes, truncation, removal and multiple mounted
filesystem instances. Keep filesystem paths distinct from M8 object-directory
names. Use per-directory/per-file sleeping locks and separate mount-topology
synchronization. The resolver and backend reads must support M10 executable lookup.

Use byte-sized allocation for inodes, memberships, namespace locations, names and
page-index metadata. Extend fallible reference-counted storage as needed while
preserving existing IPC ownership and retirement hooks. File contents retain their
own page-backed storage. No syscall, process filesystem context or process handle
integration is implemented here; those are [M9c](M9c-DESIGN.md). References below
to open handles/cwd identify future owners of the production location interface,
not M9b deliverables. Kernel tests retain locations directly, without fake handles.

No symlinks, hard links, rename, persistent storage, device files, public mount
administration, executable loading or shell utilities are introduced. Mount setup
is an internal kernel startup operation before publishing userspace; live unmount
is deferred. Linked-in executable images remain M10 bootstrap scaffolding.

## Paths and working directories

All ordinary files inhabit one namespace rooted at `/`. The resolver takes an
explicit namespace root and starting location: absolute paths start at root;
relative paths start at the supplied location. It never fetches a process cwd
internally. M9c supplies a pinned snapshot of its process working directory.

Names are nonempty byte strings excluding NUL and `/`, compared exactly and
case-sensitively. `.` and `..` are resolver operations, never stored entries.
Repeated separators are accepted. `/..` stays at `/`; a trailing slash requires
a directory. Empty paths fail with ENOENT. Resolve components in order: `file/..`
fails with ENOTDIR rather than being lexically erased. Paths are pointer/length
pairs, with no NUL terminator. Embedded NUL fails with EINVAL.
Filename, path, depth and directory populations have no arbitrary fixed ceiling;
checked addressability, representable lengths and available memory bound them.
Use fallible segmented storage where one frame cannot hold a value.

Namespace locations retain mount context as well as backend inode identity.
Cross a mount automatically during lookup. At a mounted root, `..` reaches the
mountpoint's namespace parent. Paths cannot escape the namespace root. An open
handle or working directory pins its exact location, never a string to re-resolve.
Absolute-path reconstruction checks every membership in the retained ancestor
chain, returns ENOENT if any is detached, and never substitutes a recreated name.
Insufficient result capacity returns ERANGE without partial output. Detached
locations remain usable for inode operations and parent traversal; creation through
a removed directory fails with ENOENT. Concurrent namespace changes may invalidate
a reconstructed path immediately. M9c exposes these operations as getcwd/chdir.

## Backend boundary and mounts

Separate namespace resolution/mounts, opened resources, and ramfs storage.
A filesystem instance owns its backend state. Backend node operations expose
lookup, exclusive child creation, unlink/empty-directory removal, metadata,
directory enumeration, positional read/write and truncate, returning typed
filesystem errors. VFS performs traversal, mount crossing, handle rights and
authorization checks. Backend implementations never interpret absolute paths,
process handles or user pointers. Static dispatch is sufficient initially; the
interface must admit another backend without rewriting the resolver or syscall
layer. Do not build a filesystem registration/plugin framework.

A mount record owns its filesystem instance and root inode. A non-root mount
also owns its covered location in its parent mount. It does not own a location
for its own root: root locations are constructed by the resolver and retain the
mount. The namespace owns the mount records; filesystem instance state contains
no owning references to its inodes, mounts or namespace locations. Inodes retain
their instance state, so open detached objects remain serviceable. Backend tree
ownership begins at the mount's root inode, not in a second instance-owned root.

Mount identity is part of a location. The mount lookup key is `(parent mount ID,
covered membership ID)`, never a name or a recyclable pointer. At a mounted root,
`..` returns the covered location's parent, crossing nested mounts as necessary;
at the namespace root it returns the namespace root. A root location has an
explicit root tag rather than a self-owning parent reference.

A mountpoint and every namespace ancestor of a live mount are protected from
removal with EBUSY. In `/volumes/scratch` with a mount on `scratch`, removing
`volumes` returns EBUSY even before the ordinary nonempty-directory check.
Mount protection compares membership identities in the covered location's ancestor
chain, including across mounts. Mounting over an already covered location fails
with EBUSY. Mounting over the namespace root or an existing mounted root is
unsupported in M9b. Each filesystem instance is mounted at most once; bind mounts
and multiple mounts of the same instance require a later aliasing contract.
This prevents mutation through one mount bypassing protection in an alias.
Mount IDs and membership IDs are never reused on exhaustion.

### Mount lookup, attachment and removal ordering

Use the following lock order: sleeping directory locks, parent before child when
both are needed, then the namespace's sleeping topology lock. Topology holders
never acquire directory locks, call backend operations, allocate, copy user data
or destroy detached objects. Scanning retained mount/ancestor metadata is
preemptible. No topology guard spans traversal into the mounted backend.

* Lookup locks the parent directory, obtains the exact shared membership record,
  and pins it. While still holding the parent lock, it takes topology protection,
  checks that membership is attached, and pins either the matching mount/root
  or the uncovered child. Release topology and parent before further traversal.
  Thus a backend lookup result and mount substitution have one ordering point.
* Mount attachment preallocates the record, IDs and backing, then locks the
  covered location's parent and target directory. Validate directory type before
  taking topology protection. Under topology protection, revalidate attached
  membership along the retained ancestor chain, absence of a covering mount
  hiding that location or its ancestors, and single-mount instance ownership,
  then publish the mount record.
  No fallible work follows publication. Root setup is a separate unpublished
  constructor. Mount attachment never resurrects a detached location.
* Directory removal locks the parent and target directory and obtains an
  emptiness result from the backend while retaining both locks. Then take topology
  protection, check mount/ancestor protection first, and only if unprotected use
  the already-stable emptiness result. On success atomically mark membership
  detached under topology protection. All checks precede that transition; no
  backend call occurs under topology protection. Release topology,
  detach the entry from the parent index infallibly, then release directory locks
  before dropping references. Backend APIs must expose this prepared unlink
  commit rather than perform a fallible unlink after the detachment transition.
  Regular-file unlink needs only the parent directory lock, since files cannot
  be mountpoints; it marks the shared membership detached and removes the entry
  in that same critical section. Reject final `.`/`..` removal before acquiring
  parent/child locks, and removal of a mount/namespace root with EBUSY.

If lookup wins, its pinned result survives subsequent removal, including an
uncovered location obtained just before attachment; existing handles are not
retargeted by a mount. Subsequent name lookups cross the new mount. If removal
wins, attachment fails and lookup cannot rediscover that membership. A lookup
entering a mounted root pins both root and mount before dropping protection, so
the covered/root relationship cannot disappear during the next backend operation.
A concurrently removed ancestor cannot escape these checks: attached descendants
keep it nonempty, and detach/attach decisions are ordered under topology protection.
These invariants apply to the internal mount API even though M9b invokes it only
at startup. Public mount administration and live unmount need a later contract.

## File pages and the page-cache boundary

Give each regular-file inode a dynamically indexed store of owned content pages,
keyed by file-page offset. All handles and the future ELF loader access this same
store through backend read/write operations. A lookup of an existing page reuses
its backing; each write must not allocate another permanent copy of that page.
Missing pages within the logical file read as zero, allowing sparse extension
without allocating every intervening page. File data remains page-granular;
small-object allocation packs metadata and temporary buffers, not unrelated files'
content into a shared file page.

For example, writing five bytes to an empty file normally allocates one content
page plus the required metadata. Another five-byte write within that page reuses
it. A small input-staging buffer uses stack storage with a documented fixed stack
budget or the byte-sized allocator; it does not require a dedicated staging frame.
Larger writes reuse bounded chunk-staging storage rather than staging the whole
request. Staging is released after the operation, while committed content pages
remain owned by the file.

For ramfs these pages are authoritative file contents: there is no disk copy to
reload, so memory pressure must not evict live data. Truncation, last-reference
destruction of an unlinked file and filesystem teardown reclaim pages. A failed
allocation returns an ordinary error rather than discarding another file's data.
In M9b there is no separate duplicate cache above ramfs, background writeback,
dirty-page eviction, swap or durability guarantee.

This is the initial page-cache boundary, not a completed disk-backed cache.
When persistent backends arrive, design cache fill, dirty tracking, writeback,
flush ordering, I/O errors and clean-page reclaim at that milestone. Keep page
ownership/indexing separate from ramfs namespace metadata so those mechanisms
can use resident file pages without changing VFS path or opened-resource APIs.
Do not promise that ramfs data becomes reclaimable merely by adding a disk backend.

## Ownership, concurrency and reclamation

### Membership records and namespace locations

Each successful creation produces exactly one reference-counted `Membership`
record for that incarnation of the name. It contains a nonreused identity, immutable
name bytes and child inode reference, and an atomic `attached` flag. The parent
directory's backend index owns this record while linked. All lookup results for
that entry clone the same record; backends must not manufacture independent
attachment flags. Removal permanently release-stores `attached = false`; consumers
acquire-load it. Recreating the same name creates a new identity and record.
For directories the child's detached state is this same membership flag, read
under the child directory lock when deciding whether creation is permitted.

A `Location` contains strong references to its mount, membership record and parent
location; the namespace-root variant has no parent. The inode is reached through
membership.
For a mounted root use a synthetic permanently attached root membership pointing
to that mount's root inode, and the covered location's parent as the namespace
parent. The mount owns no such root membership/location. Independent resolutions
may construct different location objects, but each ordinary location references
the same membership record for the same entry incarnation. Consequently removal
invalidates their namespace membership consistently without finding every handle
or modifying each location. Locations' parent and mount references never change.

Location equality for namespace decisions uses mount ID and membership ID, not
location allocation addresses. Root identity is the mount's explicit root identity,
even when independent resolutions allocate different synthetic root records.
Backend mutation is permitted only through VFS calls honoring this shared
membership protocol; no parallel backend-only deletion path is allowed.

```mermaid
flowchart TD
    NS[Namespace] --> M[Mount]
    M --> FS[Filesystem instance state]
    M --> RI[Root inode]
    M --> CL[Covered location in parent mount; non-root mounts only]
    CL --> PM[Parent mount]
    CL --> CM[Covered membership]
    CL --> CP[Covered parent location]
    P[Process cwd] --> L[Location]
    H[Process handle] --> O[Opened object]
    O --> L
    OP[In-flight operation] --> O
    L --> M
    L --> E[Membership: ID, name, attached flag]
    L --> PL[Parent location]
    PL --> PE[Parent membership]
    PE --> D[Parent directory inode]
    D -->|only while linked| E
    E --> I[Child inode]
    I --> FS
    I -->|directory contents| CE[Child membership records]
    DH[Open handle or cwd retained after unlink] --> DL[Detached location]
    DL --> E
    DL --> PL
    DL --> M
```

Every arrow is a strong owning edge. The detached-location branch illustrates
ownership after unlink: the directory-index edge to that membership is then absent
and its attached flag is false. Backend membership/inode edges point down
the tree; location edges point up a separate tree. Inodes and memberships never
own locations, and instance state never owns inodes. A covered location references
only the parent mount, so mount ownership points toward ancestors. Detachment
removes `parent inode -> membership`, never `location -> membership`. Root tags,
no directory hard links, and no owning reverse edges make this graph acyclic.
Final drops use iterative allocation-free retirement for both trees and mount
chains rather than recursive destruction on the kernel stack.

An open `/a/b/file` retains that exact membership/inode after unlink. Its location
also deliberately retains the `b`, `a` and root ancestor locations. If empty `b`
is removed while it is cwd, its membership becomes detached, but cwd preserves
its inode and parent `a`; `chdir("..")` reaches that original `a`. If `a` is then
removed, the next parent traversal still reaches the original root. Recreating
`a` or `b` never redirects those retained references. A detached cwd supports
metadata, enumeration and parent traversal, but no new children. `getcwd` fails
with ENOENT until cwd reaches a wholly attached chain.

Ancestor retention is intentional: a descendant location can retain ancestor
inodes and, through their still-linked entries, additional subtrees. Those objects
are charged as live retained filesystem/handle memory, not reported as leaks or
reclaimed early. Closing the final handle/cwd/operation releases its chain;
otherwise unreachable detached ancestors and their contents retire. No global
location cache retains chains after their actual users disappear. Qualification
must demonstrate frame/slab recovery for these lifetimes and document this cost.

Retained location/inode references keep unlinked regular files usable. In-flight
kernel operations own stable references for their duration. The future process
handle-table pin, close and process-retirement protocol is specified in M9c.
Unlinked regular-file I/O does not require `attached = true`; namespace mutation does.

Locks protecting directory contents and regular-file data are object-local,
sleeping, preemptible and cancellation-aware, reusing the existing SleepLock
parking mechanism. Lookup releases each directory before descending, after the
mount substitution described above. Create checks attached state under the parent
directory lock. Empty-directory removal holds parent then child, excluding child
creation until detachment is visible. Operations on unrelated files and directories
progress independently; topology protection covers only mount metadata and the
membership transition, not file I/O or backend traversal.

M9b backend operations consume kernel-owned buffers, never user pointers or
process handles. No filesystem work runs under an IPC condition lock. Final
references and detached storage are destroyed outside topology locks. Deep trees,
locations and segmented contents require iterative allocation-free retirement
rather than recursive kernel-stack destruction. Sleeping-lock cancellation unwinds
guards and owned scratch before retirement. M9c adds user-copy and VM lock ordering
without introducing a reverse dependency into these interfaces.

## File contents and failure semantics

Regular files are byte sequences with u64 lengths. Positional read/write avoids
an implicit shared cursor in this initial API. Reads return actual bytes, zero
at EOF. A successful write returns its accepted count; zero-length I/O has no
content effect. Validate offset/length overflow and signed syscall-result bounds.
Writes beyond EOF and growth by truncate expose zero-filled gaps. Shrink discards
contents beyond the new EOF; regrowth must never reveal previously discarded data.
File pages and indexing storage grow fallibly, without a fixed file/page array.

Writes may return a positive short count on resource exhaustion. The returned
count is the contiguous prefix actually written starting at the requested offset;
those bytes and any resulting file-size extension remain visible. Unwritten bytes
retain their former contents or remain holes. If no byte can be written, return
ENOMEM (or the applicable validation error) without changing file data or size.
Zero is reserved for a zero-length write, not exhaustion on a nonempty request.
Callers retry the remaining suffix with offset and buffer advanced by that count.

Validate arithmetic before mutation. Consume kernel-owned input in bounded
chunks, with stable bytes before acquiring the inode's sleeping lock; do not stage
the entire request or copy the entire existing file. Commit at
most the portion up to the next file-page boundary in one step. For a missing page,
prepare its page and complete index insertion path before publishing any bytes in
that step; failed preparation releases its private allocations. Existing-page
writes reuse backing. A sparse ordered radix tree keyed by the u64 page index,
with fixed fanout derived from node layout and depth from offset width, provides
bounded insertion-path preparation without a file-size ceiling. Preallocate only
missing nodes on that path; publish it under the inode lock with no fallible
index mutation remaining. The implementation records exact fanout/depth and
ownership, including pruning after truncation.

Each committed step updates bytes and size under the inode lock. An error before
the next step leaves the committed prefix visible and returns its count.
Cancellation unwinds resources without undoing a committed prefix. Concurrent
reads/writes/truncates serialize per step and may observe/interleave prefixes of
a multi-step write; there is no whole-operation write atomicity promise. Never
hold the inode lock while acquiring a VM guard. Kernel callers supply valid,
stable buffers; M9c owns user-copy validation and prefix accounting across backend
calls, including EFAULT after partial syscall progress.

Namespace creation/deletion and metadata operations retain all-or-nothing failure
behavior. Truncate is atomic under the inode lock: sparse growth needs no content
pages; shrink clears the retained last-page tail and detaches pages/index nodes
beyond EOF without allocation. No fallible work follows its size/content transition.
Free detached backing outside the lock using allocation-free iterative cleanup.
Create-exclusive publishes exactly one file; duplicate creation returns EEXIST.
Preprovision membership, location, cookie and identity storage before namespace
mutation; preparation failure leaves no unexpected file. M9c additionally prepares
process-handle storage before committing a userspace create/open operation.
Allocation/identity exhaustion returns ENOMEM or EOVERFLOW and unwinds private
construction. Truncate on a retained resource, prepared removal commit and
retirement require no new allocation. Path resolution/preparation can still fail
with ENOMEM before commit; cleanup does not promise allocation-free construction
of new locations.

Directory enumeration uses explicit monotonic entry cookies, no hidden shared
cursor. Return one complete name plus inode identity, type and next cookie; zero
means end. Undersized buffers fail without advancing. Removal does not recycle
cookies; concurrent insertion may appear in a later call and deletion may omit an
entry. Enumeration is not an atomic snapshot. `.`/`..` are synthesized consistently
with lookup. Cookie exhaustion fails new entry creation without mutation.

## Access-context boundary

VFS entry points receive an explicit access context, initially permissive, and
identify traversal, parent-directory mutation and target-object operations at
their authorization boundaries. Do not invent temporary Unix mode bits or an ACL
scheme. Later identity ACL/sandbox checks must precede granting open authority;
open handles carry the granted rights. Revocation policy remains a later approved
security decision. The ordinary process root is the complete namespace.

## Validation plan

Run kernel test threads inside the QEMU guest against production VFS/backend
interfaces. Retain locations directly to model future opened-resource/cwd owners;
no process filesystem syscalls, fake process handles or host filesystem substitution.
Verify exact data, metadata and identities, not just success return values.

Cover absolute/relative paths, `.`, `..`, separators, trailing slashes, ordinary
names spanning storage pages, malformed paths, non-directory traversal and two
mounted ramfs instances. Resolve an entry independently several times, remove it,
and verify every location observes shared detached membership. Remove a retained
directory and successive ancestors, recreate their names, traverse original parents,
reconstruct paths and check complete lifetime recovery. Include deep/wide trees.

Exercise create-exclusive races, concurrent same-file and independent-file progress,
unlink with retained resources, mount-root parent traversal, EBUSY on mountpoints
and ancestors, and nested mounts. Use internal mount APIs and controlled barriers
to race backend lookup, topology substitution, attachment and removal, including a
pinned pre-attachment location and attachment to detached/replaced membership.

Verify file-page reuse, shared content through independent retained resources,
sparse holes, shrink/regrowth zeroing and writes crossing existing pages, missing
pages and multiple radix-index levels. Inject failures before/after every page
step; check short counts, exact prefixes/length, unchanged suffixes, retry behavior
and private-index rollback. Verify truncation remains all-or-nothing at zero frames,
partial writes survive cancellation and enumeration has stable nonreused cookies.

Inject constructor/location/name/index/content allocation failures and identity or
cookie exhaustion. Check namespace rollback and exact recovery. Exercise zero-frame
prepared removal, truncate and iterative retirement, while acknowledging that new
path/location construction may require memory. Account separately for live slab
backing, temporary buffers, retained ancestors and file frames. Rerun targeted M9a
and inherited memory/synchronization/reaper regressions appropriate to changes.

## Qualification and handoff requirements

Run rustfmt, configured Clippy variants, affected host tests, a full-system build,
the milestone's specified guest demonstration, normal-workload preservation and
targeted inherited regressions selected for actual changes. Run guest cases on
one and four CPUs. Host tools only boot, drive, observe, enforce timeouts and
inspect results; they must not implement guest behavior. Commit coherent increments
locally, supply a separate evidence-backed handoff and await independent acceptance
before beginning the next part.

BOOT-001, VM-001, FB-001, DOC-001 and PAYLOAD-001 retain their independently
resolved dispositions. Preserve applicable regressions. PAYLOAD-001's standing
reference/both-library obligation applies to any syscall change, including changes
to error behavior; verify unchanged artifacts when no contract changes.
Prior hardware exceptions do not authorize an exception for this milestone.
Designated ThinkPad preservation remains unverified until physically executed or
explicitly excepted by the founder. No builds, guest runs or hardware tests were
performed for this documentation-only proposal. Implementation and independent
review remain pending.
