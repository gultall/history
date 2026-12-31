# M9a design proposal: fallible kernel object allocator

Status: proposed architecture under the `Architecture: Required` rule in
milestones/. The founder approved the three-way M9 subdivision and its testing
boundaries; this does not itself approve all architectural details or accept an
implementation.

Implement on local branch `milestone_09a_dev` from accepted
M8c. [M9b](M9b-DESIGN.md) follows independent acceptance of M9a. Follow
[the Git workflow](../git_for_gultall.md); do not push or create acceptance tags.
The original preparation branch `milestone_09_dev` starts at accepted M8c commit
`8d520a5bf8f3003d1e549f52dc1b0dd20be8dc85` and contains design work only;
it is not an accepted implementation base.

## Scope and boundaries

Provide a reusable fallible kernel allocator for byte-sized buffers and objects
above the existing physical frame allocator. This milestone has no VFS dependencies:
no inodes, namespace objects, filesystem handles, filesystem syscalls or process
filesystem contexts are implemented. Future consumers are specified separately in
[M9b](M9b-DESIGN.md) and [M9c](M9c-DESIGN.md).

## Kernel byte-sized allocator

Keep `Frame` as the physical page ownership primitive. Add a kernel allocation
API taking a checked size/alignment layout and returning owned storage or an
explicit allocation error. Small allocations use size-class slabs: each backing
page holds multiple suitably aligned objects, plus allocator metadata. Rounding
to a size class is allowed; dedicating an entire page to every small allocation
is not the default. Larger buffers use owned page-backed storage. Physical
contiguity, virtual contiguity and logical contiguity through segmented operations
are separate properties; each public API must state which it guarantees.
Choose the concrete large-buffer representation during implementation, subject to
the contiguity contract below. Handle oversized layouts and unsupported
alignment without arithmetic overflow, truncation or a kernel panic.

Expose owned storage suitable for future subsystem metadata, reference-counted
objects and temporary buffers. Any ownership wrappers introduced here must remain
subsystem-independent and preserve fallible construction and destruction hooks.
Migrating every preexisting page-backed kernel allocation is outside M9a; document
which existing consumers remain page-backed. VFS-specific adoption belongs to M9b
and process-handle adoption to M9c.
Do not introduce an abort-on-OOM Rust global allocator or infallible collection
growth. Document zero-size behavior, initialization, alignment, matching release
and ownership in the allocator API. Uninitialized storage must not leak to users.

Slab bookkeeping uses short acquire/release critical sections per size class,
with no payload copying, object destruction, sleeping, frame allocation or
frame freeing under those locks. Obtain fresh backing outside the bookkeeping
lock and handle concurrent refill without leaks. Allocator metadata must bootstrap
from owned backing rather than recursively requiring its own allocation.
Allocate only from permitted preemptible thread contexts, retaining the current
ban on allocation in interrupt/atomic context. Free must not allocate, and must
remain available during cancellation and zero-memory retirement. Return completely
empty slabs to the frame allocator after detaching them under synchronization;
do not retain an unbounded high-water population of empty slabs. No global heap
execution lock or fixed allocation/object population limit is introduced.

### Buffer contiguity contract

No allocation interface may promise a single contiguous address range unless it
actually supplies one. For a nonzero allocation, an API returning a payload pointer
and an accessible length, or a slice over the whole allocation, guarantees one
contiguous kernel virtual address range covering that length with the requested
alignment. This does not imply physical contiguity: the implementation may map
discontiguous frames into that virtual range. It must own those mappings and frames
for the allocation's lifetime, or return an explicit allocation/unsupported error
if it cannot provide the requested range. It may not silently return only the
first segment while reporting the total length as pointer-accessible.

A segmented-buffer API guarantees logical byte ordering through checked offsets,
iteration or copy operations, with contiguous addresses only within each exposed
segment. It uses a distinct type/interface and exposes no pointer or slice claiming
to cover the full buffer across nonadjacent virtual segments. A physical-contiguity
guarantee, if offered, must be explicit and separately satisfied; neither of these
interfaces implicitly promises it. The zero-size sentinel rule below is unchanged.

The implementation agent retains discretion over contiguous backing, virtual
mapping and segmented-storage mechanisms. There is no requirement to implement
every representation, but the chosen API must make its guarantees unambiguous and
reject requests it cannot honor without weakening those guarantees.

### Allocation ownership and release metadata

Each successful allocation carries, or permits unambiguous recovery of, all
metadata required to release it through the allocator that created it. Represent
this in the public kernel API with an opaque owned descriptor whose fields are
private. It records the original validated layout and an allocator-created release
token identifying the backing kind and its owner. A caller-supplied pointer plus
layout is not an ownership token. Public release consumes the descriptor (or its
Drop implementation does so) and accepts no replacement size/alignment or
allocator selection from the caller. Layout accessors are read-only; rounding to
a slab class does not change the requested accessible byte range.

The private release token must distinguish these cases:

| Backing | Metadata retained by the owner and release action |
| --- | --- |
| Slab slot | Exact slab-header identity, class identity and slot identity. Its outstanding slot reservation pins the backing/header until the class-locked free transition below. Class identity is immutable while published; class lock/control storage outlives every associated slab. Release never recomputes class selection from a caller's layout. |
| Large virtually contiguous buffer, if supported | Exact owned frame records, allocation base/extent and any virtual mapping ownership needed for unmap/reclamation. Physical contiguity is a separate guarantee. The payload pointer may be aligned within a larger backing extent; release retains the real backing base, not just the exposed pointer. |
| Segmented buffer | Owned segment/frame records, links and initialized length needed to walk and reclaim every segment and its metadata iteratively without allocating. It has a distinct segmented-buffer owner/API; it must not masquerade as one contiguous pointer/length allocation. |
| Zero-sized allocation | An explicit no-backing token and the validated layout. A pointer accessor, if present, supplies a suitably aligned non-dereferenceable sentinel. Release is a no-op and does not consult slab metadata or the frame allocator. |

The implementation may choose the private representation, including embedded
headers or address-derived slab identity, but must preserve this descriptor
contract. A backing variant not offered by the implemented API must fail explicitly
rather than be misclassified at release. Each supported path documents how its
token is constructed before ownership publication and how partial construction
owns and unwinds every acquired resource.

Ownership is exclusive: descriptors are neither Copy nor Clone and cannot be
constructed from arbitrary caller-provided fields. Moving an owner transfers the
sole release obligation. A reference-counted or typed ownership abstraction may
retain the descriptor internally and release it exactly once after its final
owner and all payload accesses/destruction are quiescent. Access to payload bytes
borrows the owner; exposing a pointer alone does not transfer allocation ownership.
Do not add a safe raw-pointer release API. If raw ownership transfer is needed,
transfer the complete opaque token and document unsafe reconstruction obligations
for exact provenance, uniqueness and absence of outstanding accesses; a pointer
and supplied layout alone cannot reconstruct the allocation owner.

Backing and all allocator metadata needed by release remain valid until their
last required access in the release protocol. Metadata in a slab page remains
pinned by its reservation until class-locked detachment transfers exclusive backing
ownership to the retirement token. When releasing embedded headers or segment
records, capture remaining release information before freeing their storage; never
read a record after its frame is returned. Release and construction rollback
require no fresh metadata allocation and must work at zero free frames.

### Slab selection and reclamation invariant

For each size class, one class lock protects slab registration, every allocation
selection structure, free-slot bookkeeping and the count of outstanding slot
reservations. Selection and reservation are one indivisible locked operation:
remove a free slot and increment the count before releasing the class lock.
The count includes returned live allocations and slots whose initialization is
still in progress outside the lock. Such a reservation pins the slab's backing
until that allocation is relinquished through the free protocol.

An allocation path may not retain an unreserved slab pointer, list cursor or
header reference after releasing the class lock. No per-CPU magazines, lockless
selection caches or separate slab-selection locks are introduced in M9a. A later
optimization would need its own explicit lifetime pin and reclamation proof.
Freshly allocated backing remains private to its constructor until registration
under the class lock; concurrent refill uses the same selection/reservation rules.
An unused private refill can be released outside the lock without publication.

Free receives an exclusively owned allocation after all object accesses and
destruction are complete. Its outstanding reservation pins the header while free
derives the class and acquires the class lock. Under that lock, return the slot
and decrement the count. If it becomes zero, detach the slab from **all** class
selection/registration structures and transfer its backing to an exclusive local
retirement token before unlocking. The slab is then permanently unselectable.
Do not publish an empty slab, unlock, and later recheck it for reclamation.

Finish every shared slab-header/list access before releasing the lock. A nonfinal
free must not touch the slab afterward: another free can immediately detach and
reclaim it. A final free may access only backing exclusively owned by its local
retirement token, and returns that backing to the frame allocator outside the
class lock. No access follows frame release. Rollback of a reserved but failed
initialization follows the same free protocol; it cannot bypass reservation
accounting or release backing directly.

Thus allocation racing final free has only two outcomes. If allocation reserves
first, the count remains nonzero after free and reclamation cannot occur. If free
detaches first, allocation cannot discover that slab and selects another or
refills. There is no interval where a reclaimable slab remains selectable. Class
lock acquire/release orders these transitions; no allocator path relies on an
unsynchronized empty-count observation. Frame-address reuse cannot revive an old
selection because no unreserved pointer survives the lock boundary.

## Validation plan

In-kernel guest threads call the production allocator directly. Verify small-object
packing into shared pages, layout/alignment and size-class boundaries, zero-size
behavior, invalid/oversized layouts, initialization and matching release. Include
larger or segmented buffer paths according to the concrete interface selected.
For any full-buffer pointer/slice API, verify access across every virtual page
boundary in the promised range. For segmented APIs, verify cross-segment logical
operations and their bounds without manufacturing a whole-buffer pointer/slice.
Test explicit failure when a requested contiguity guarantee cannot be provided.

For every supported backing kind, verify that consuming its owner selects the
correct release path using its original token, including class-rounded layouts,
over-aligned payload offsets, zero-sized allocations and multi-segment cleanup.
Move owners and, where supplied, transfer them through typed/reference-counted
wrappers; verify no premature release and exactly one final reclamation. Review
API privacy and ownership traits to ensure callers cannot replace release metadata
or safely manufacture owners from a pointer/layout. Exercise partial initialization
and zero-frame destruction of descriptors and their embedded metadata. Test only
valid unsafe ownership transfers; deliberately forged/double-free descriptors
are not valid runtime tests of the allocator contract.

Exercise concurrent allocate/free/refill on multiple CPUs, including simultaneous
refill, release of the last object racing a new allocation, cancellation/cleanup,
and repeated growth/shrink cycles. Verify exclusive ownership and that no live
object's storage is recycled. Force allocator-metadata bootstrap and partial
construction failures at every backing allocation site. Exercise actual exhaustion,
failed refill and zero-free-frame release without allocating during cleanup.

Use controlled guest interleavings for both final-free outcomes. First pause an
allocator after reservation but before initialization/return; free the previous
last live allocation and verify backing stays owned until the reservation is
released, including failed-initialization rollback. Then pause a final free after
detachment/unlock but before frame release; allocate from that class and verify
it cannot select the detached slab. Resume reclamation and check contents of the
new allocation plus exact ownership/frame accounting. Also pause a nonfinal free
after unlock while another free reclaims the slab, verifying the first free needs
no further header access. Schedule barriers only outside IRQ-masked class-lock
critical sections; instrumentation must not create blocking waits inside them.
Repeat with actual frame reuse and allocator failure injection, not merely with
an empty-count assertion. Tests supplement source review of the lifetime proof.

Account for live objects, slab backing and any large-buffer backing separately.
Check empty-slab detachment and exact backing-frame recovery after all test-owned
allocations are released; retained allocations must remain intact. Retain relevant
physical-frame, memory-ownership, reaper and existing userspace regressions. This
milestone's demonstration is kernel guest allocator testing, not a VFS demonstration.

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
