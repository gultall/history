# M9c design proposal: userspace filesystem integration

Status: proposed architecture under the `Architecture: Required` rule in
milestones/. The founder approved the three-way M9 subdivision and its testing
boundaries; this does not itself approve all architectural details or accept an
implementation.

Implement on local branch `milestone_09c_dev` from accepted
M9b. M10 follows independent acceptance of M9c. Follow
[the Git workflow](../git_for_gultall.md); do not push or create acceptance tags.
The original preparation branch `milestone_09_dev` starts at accepted M8c commit
`8d520a5bf8f3003d1e549f52dc1b0dd20be8dc85` and contains design work only;
it is not an accepted implementation base.

## Scope and boundaries

Integrate the accepted [M9b VFS and ramfs](M9b-DESIGN.md) with real process contexts,
typed opened-resource handles and the native syscall ABI. Reuse its resolver,
mounts, locations, backend I/O, short-write semantics and authoritative ramfs pages;
do not add a parallel filesystem namespace or a duplicate content cache.
[The M9a allocator](M9a-DESIGN.md) supplies fallible small-object storage.

Deliver both C/Rust bindings, the living syscall reference and a normal ring-3
filesystem demonstration. No ELF loader, shell, public mount administration or
filesystem-handle delegation is added. Linked-in payloads remain scaffolding
until M10. Accepted M9c completes the original M9 user-visible capability.

## Process filesystem context and working directories

All ordinary files inhabit one namespace rooted at `/`. Absolute paths start
there; relative paths start at a pinned snapshot of the caller's working
directory, initially `/`. Threads share that process working directory.
`chdir` atomically replaces it after successful directory resolution; concurrent
operations retain their original snapshot. Process construction supplies the
filesystem context explicitly; M12 will define child inheritance.

Use M9b's byte-oriented path rules and mount-aware location identity unchanged.
The ordinary process root is the complete namespace. Absolute and relative lookups
use the same production resolver; descriptor strings are copied before traversal.
No handle or cwd stores a path string to re-resolve for its future operations.

`getcwd` returns the namespace absolute path; insufficient output capacity returns
ERANGE without a partial result. A detached working directory returns ENOENT.
It remains usable for handle operations and `chdir("..")`; creation through a
removed directory fails with ENOENT. `getcwd` checks every membership record in
the retained ancestor chain and returns ENOENT if any is detached. Racing namespace
changes may invalidate a returned path immediately, as on conventional systems.

`chdir("..")` on a detached cwd reaches its retained original parent, even if
that parent was also removed; recreated names never redirect it. A later chdir
to an attached chain restores getcwd success. M9b owns the membership/ancestor
reference graph and allocation-free reclamation; process cwd is a strong external
owner of a location, not a reverse edge from an inode into process state.

## Opened resources and process lifetime

An opened object owns a strong location reference and granted rights. The process
handle table owns the object; each in-flight operation pins it under table
synchronization and releases the table lock before backend work. Close removes
only the caller's handle. A concurrent operation either obtains that pin before
close, or fails with EBADF. Closing never invalidates a pin already obtained.
Open regular files remain readable/writable after unlink until their last owner
releases them. Use byte-sized allocation for new handle/opened-object backing;
preserve existing IPC handle ownership and retirement hooks during integration.

Process death releases handles and cwd only after member continuations quiesce.
Cancellation unwinds guards, staging and uncommitted allocations before retirement.
A committed write prefix remains visible even if termination prevents returning
its count. Constructor failures leave no partially installed handle or leaked
location. Preserve monotonic, nonreused process-local handle identities.

## User copying, locking and commit boundaries

Process table/cwd locks never nest with sleeping filesystem locks. Copy descriptors
and each bounded input chunk before mutation. For output, pin and validate resident
writable mappings before acquiring filesystem locks: VM guard -> filesystem lock;
never filesystem lock -> VM guard. No filesystem work runs under an IPC condition
lock. Validate outputs before namespace/metadata commit. Copying a descriptor must
not leave live inputs vulnerable to aliasing by output writes.

Writes/reads expose M9b's completed contiguous prefix. Stage bounded write chunks,
then call the backend; never stage an entire large request or copy the whole file.
If a later user-copy or allocation failure follows progress, return the positive
completed byte count; without progress return EFAULT/ENOMEM as applicable. No
negative result may conceal already completed I/O in a returning call. Concurrent
operations may interleave between chunks; no syscall-wide I/O atomicity is promised.
Retain resident-output validation through each read copy so inaccessible output
cannot be counted as delivered. Reject invalid rights/arithmetic/descriptors before
mutation, as documented per call.

Create/delete, metadata operations and cwd replacement retain all-or-nothing
failure behavior. Before create/open publication prepare location/handle backing,
membership, cookie and identity storage. Namespace publication and handle
installation require an infallible prepared commit; no later allocation or output
copy may fail. Cancellation before commit publishes nothing; after commit preserve
the completed operation and let process retirement close installed handles.
Close, handle-based truncate and retirement allocate nothing. Resolving a new path
can return ENOMEM before a removal commit; its commit/cleanup remain allocation-free.

## Native interface and authority

Add versioned fixed-width descriptors for open/create, mkdir, positional read,
positional write, metadata, enumerate, truncate, unlink/rmdir, chdir and getcwd.
Assign syscall numbers after existing call 26 during implementation, preserving
calls 0–26. All descriptors carry size/version and reserved-zero flags; unknown
features return EOPNOTSUPP. Results use the established signed RAX convention.
Specify exact field/register layouts and per-call errors in docs/SYSCALLS.md and
both C/Rust libraries in the same implementation change. Descriptor/output
aliasing must not allow an output to corrupt a still-live input. Validate all
outputs before namespace/metadata commit. Read/write validate per chunk and return
the completed prefix on later failure, as specified above; no negative error may
conceal already completed I/O in a returning call.

Opened filesystem objects have explicit read/write/enumerate/metadata/truncate
rights as applicable, with unsupported combinations rejected. Existing call 13
closes them through the same table and monotonically allocated handle IDs.
M8 publication and attachment operations explicitly reject filesystem object
types in M9c; adding delegation would require its own lifetime/security contract.

VFS entry points receive an explicit access context, initially permissive, and
identify traversal, parent-directory mutation and target-object operations at
their authorization boundaries. Do not invent temporary Unix mode bits or an ACL
scheme. Later identity ACL/sandbox checks must precede granting open authority;
open handles carry the granted rights. Revocation policy remains a later approved
security decision. The ordinary process root is the complete namespace.

## Validation plan

Add real freestanding C and Rust callers using the production wrappers. Normal
ring-3 programs create, inspect, modify, list and traverse files across two mounted
ramfs instances, using absolute and relative paths. Verify actual contents,
metadata and identities. Preserve attachment, named IPC/shared synchronization,
semaphore, mutex, VM, commitment, demand and continuous A/B/C demonstrations.

Verify process cwd sharing/snapshots under concurrent chdir, detached cwd and
successive removed ancestors, getcwd failure/recovery, repeated `..` and name
recreation. Exercise handle close racing I/O, unlink with open handles, process
exit, cancellation before/after namespace commit and after partial I/O, exact
resource recovery, and surviving-peer progress. Verify shared content and file-page
reuse through independent opens. Rerun targeted M9b mount/lifetime/sparse-file cases
through real filesystem syscalls without duplicating backend mechanisms.

Cover invalid/stale/wrong-type handles, denied rights, rejected filesystem object
publication/delegation, malformed descriptors, unsupported flags/versions,
overflowing intervals and unknown operations. Test nonresident, read-only, invalid,
aliasing and cross-page user buffers, undersized enumeration/getcwd outputs, and
input-copy failure after write progress. Inject allocation/identity exhaustion at
process context/open/handle/staging construction and backend growth; check exact
returned prefix/size, unchanged suffixes, retry behavior and namespace rollback.

Exercise zero-frame close, handle-based truncate, cancellation, prepared cleanup
and process retirement; distinguish these from path/preparation allocations.
Compare each new/changed call against docs/SYSCALLS.md and both libraries, including
registers, descriptors, outputs, clobbers, every error condition and unsafe caller
obligations. Require guest result markers and reject missing/contradictory evidence
in the host harness. No host tool may impersonate guest filesystem functionality.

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
