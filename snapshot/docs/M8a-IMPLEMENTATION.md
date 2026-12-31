# M8a implementation: byte IPC and named rendezvous

Implementation is on local `milestone_08a_dev`, based on accepted integration
`fdceea44afd87324365a25c04cf788c2de44284a` (accepted M7 is `22e2be5`). The founder
requested implementation of the M8a proposal in this session. Independent
acceptance, integration, tagging and publication have not occurred. The founder
subsequently approved publication-aware handle unlink; its implementation resolves
the zero-frame unlink conflict. No ThinkPad qualification is claimed.

## Integration and interface

`ipc.rs` owns copied byte endpoints and flat object directories; `threads.rs`
retains process-local handles, membership, mutexes and semaphores. Existing Object
storage gains typed IPC payloads without exporting the UnsafeCell synchronization
state of M6/M7. The scheduler and parking protocol remain intact. Calls 17–23,
fixed-width descriptors, all error returns and startup grants are defined in
[SYSCALLS.md](SYSCALLS.md) and exposed by both C/Rust libraries. Calls 0–16 retain
their ABI and observable contract; their existing wrappers are unchanged because
no arguments, results, error meanings, clobbers or descriptor layouts changed.
Handle close additionally performs the documented endpoint lifecycle operation.
ELF command metadata/manual generation begins at M14 and does not exist yet.

Bootstrap owns separate system/session directory instances through explicit
references until reboot. Initial A/B/C receive lookup-only grants. A coordinator
receives lookup/publish; two worker processes receive lookup-only grants. Startup
RDI points to a versioned private record preserving the original label/argument;
the legacy DATA label remains intact. There is no ambient directory syscall.
Linked-in RX programs/private RW data and stacks remain M0 scaffolding until M10.

The coordinator publishes a work endpoint with RECEIVE and a reply endpoint with
SEND. Workers wait on publication and receive, compute squares of numbered jobs
1..100, and send actual replies. The coordinator verifies every expected result
and the exact sum 338350, then sends one termination message and receives an
acknowledgement per worker. Replies provide credits for one outstanding job; no
application wait polls or spins. Kernel/host code neither computes results nor
transports work. The continuous A/B/C, committed/demand VM, mutex and semaphore
workloads remain separate and execute normally.

## Publication-aware unlink

The founder approved unlink through an already obtained handle. Publish now returns
an additional rightless endpoint handle, with exact binding provenance and unlink
authority. It preallocates that output handle before committing discovery; successful
publication cannot strand the caller without its cleanup handle due to allocation
failure. Endpoint rights remain on the original handle; the returned handle holds
no RECEIVE grant. Closing it does not unlink.

Named opens retain a Binding (entry pin + directory pin + unlink-authority bit).
OPEN_UNLINK=2 requires LOOKUP|PUBLISH; endpoint rights continue to be limited by the
entry's immutable ceiling. Ordinary named opens cannot unlink; anonymous handles
have no binding. Authority survives closing the originating directory handle.
Call 20 receives only a process-local handle, pins its Binding under the table
lock, unlocks, then detaches the exact entry under its directory condition. Pins
and detached references drop outside both locks. No name copy, user access, VM
acquisition, allocation or output write occurs. Only one concurrent unlink wins;
stale bindings return ENOENT and cannot remove a replacement or another alias.
Directory teardown returns ECANCELED for retained unlink handles. Entry/directory
metadata can remain owned by stale handles until close. Raw object installation or
publication never copies a handle’s provenance/unlink authority. The graph is Handle ->
Binding -> Directory/Entry -> Endpoint; no Entry or Endpoint points back to Binding
or Directory, so there is no cycle.

Namespace revisions saturate instead of preventing unlink at u64::MAX. Publication
rejects revision exhaustion before commit; only deletion remains possible at
saturation. Finds then check pinned membership before following successor pointers,
so deleted nodes cannot cause stale traversal or ABA. Opens/teardown still work.

## Storage, ownership and failure

Each endpoint has a creation-time ring of page-backed slot headers and independent
noncontiguous payload page lists. Page-list headers leave 4088 bytes per payload
page. Maximum length and slot count are positive caller choices, bounded by
checked backing arithmetic, signed result/address representation and actual RAM.
There is no fixed endpoint/message/handle/name population or length ceiling.
Page-per-header metadata favors explicit ownership over packing; namespace and
handle lookup are linear. Name comparison is exact and case-sensitive.

Ring states are represented by accepted count, head/tail and exclusive producer/
consumer reservation bits. FREE -> RESERVED -> COMMITTED -> COPYING -> FREE is the
normal path; cancellation/copy failure returns RESERVED to FREE or COPYING to
COMMITTED. Count includes COPYING and excludes RESERVED; a producer reservation
also occupies capacity. At most one of each exists, and they cannot reference the
same slot. Tail advances only at successful append; head advances only on delivery
commit. Old payload bytes beyond a later record's length are never exposed.

Producer staging is private and fallible before reservation. Its source copy can
populate demand pages. Once reserved, only resident kernel copies and short queue
checks occur. Receive first copies its complete resident readable descriptor under
a VM guard without populating missing pages (EFAULT); other descriptor calls
retain demand population. It releases that guard before dispatch. Receive acquires the destination VM guard before head reservation,
checks all page-table levels for resident user write permission, and copies via
RAM aliases without allocation or demand population. The guard pins mappings
through commit/rollback. Capacity is checked before claiming a record. Errors can
partially modify the destination, but do not consume the queued message. No
fallible user output follows delivery commit. Empty records consume a slot.

Copies use at most 4088-byte chunks with cancellation checks, remain preemptible/
migratable, and have no production pause hook or external dependency while
reserved. A syscall pins its Object and therefore endpoint/ring storage until
normal finalization. Termination preserves kernel continuations; cleanup releases
reservations, wait links, VM ownership and references before syscall retirement.
After delivery commit cancellation never redelivers. Application acknowledgement
is still necessary for death after delivery.

Directory entries own immutable object/right grants independently of publisher
handles/processes. They do not count as RECEIVE authority. Directories cannot be
published; entries reference endpoints only, preventing namespace reference cycles.
Unlink detaches discovery only. A pinned lookup remains bound to that old object
after unlink/restart. Teardown closes the directory, wakes open waiters, detaches
entries, and destroys names/object references preemptibly outside its condition.
The bootstrap session lasts until reboot; no public session API is added.

All constructors unwind through owned page lists/reference storage. Handle backing
and identity are reserved before lookup/installation; authority acquisition is
followed by infallible table linking. Failed installation cannot transiently shut
a live endpoint. Startup rolls back its first directory handle if the second fails.

## Lock graph and transitive cleanup audit

Per-endpoint/per-directory IRQ-safe conditions protect ring/list/wait state.
Conditions can acquire a Task park lock to register/claim a wake. Conditions never
nest with each other, process membership/table locks, VM acquisition, allocation,
user copying, run queues or reference destruction. Wake tokens publish after the
condition is dropped with IF still clear. VM guard -> endpoint condition is the
receive reservation/finalization edge; there is no VM -> directory edge.

Receive-authority count and terminal closure share one atomic word: bit 63 is
terminal and the lower bits count installed grants. This refines the proposal's
condition-protected count to interlock table detach without forbidden lock nesting.
Close atomically detaches authority while holding the handle table lock, before
unlinking the handle; wake/endpoint pin destruction occurs after unlocking. Thus a
stale-handle observation cannot precede last-receiver terminal closure. Open's CAS
either acquires authority before closure or fails EPIPE. The count limit follows
ABI/address representation and greatly exceeds actual addressable handle storage.
Shutdown sets terminal under the endpoint condition. Append's final closure check
is its ordering point against concurrent last close; receivers cannot observe
partially published records. Wake claims occur under the endpoint condition after
the atomic transition. Atomic acquire/release and condition acquire/release publish
lifecycle and payload state respectively.

The checked cleanup paths are: staged-source failure; producer rollback/commit;
receiver registration, spurious wake, cancellation, failed copy and commit; close
and last-receiver wake; pinned open success/failure; publish duplicate/error;
unlink; directory teardown; endpoint construction rollback/final destruction; and
Process/Task retirement. Detached entries and handles release all strong references
outside conditions/table locks. Endpoint destruction frees slot/page lists and
cannot enter a VM guard or reaper wait. Directory entries reference endpoints,
never processes or directories. WakeBatch only claims park tokens under conditions;
its run-queue publication occurs after unlock. Receive finalization drops its
condition before publishing wakes and dropping the VM guard. Existing mutex owner
cleanup cannot contain IPC objects. There is no new reference cycle or global
execution lock.

Instrumentation is always enabled, including optimized qualification builds.
Every sleeping-VM-lock acquisition checks the CPU's balanced IPC-condition depth
before acquisition/parking, covering helper/reaper paths. Condition guards increment
only while IRQ-masked and cannot migrate. Sleeping guards carry their owning Task
pointer, cannot be sent across continuations, and account VM depth on Task across
preemption/migration. Directory acquisition checks VM depth before locking. Guard
Drop checks ordering and owner identity; task retirement asserts zero VM depth.
The qualification probe uses the exact production predicate to reject an injected
forbidden edge before executing a potentially deadlocking VM acquisition.

## Validation and outstanding scope

`just qualify-m8a` selects 1/4-CPU 128 MiB qualification, including inherited VM,
demand, commitment, isolation, mutex/semaphore, parking, TLB and reaper regressions.
Guest assertions cover constructor/handle/name/staging failure rollback; multi-page names and namespace
revision exhaustion; malformed
ABI/rights/type/name/stale errors; full/empty/max and failed-copy retry; shutdown
and drain; true last-receiver close; immutable grants after publisher exit; pinned
open/unlink/replacement; pending RECEIVE open losing to terminal close; one/two-slot
reservation races; draining earlier messages during a tail reservation; zero-frame
resident receive, handle-only unlink, shutdown, cancellation/retirement and session teardown; untouched
demand buffers; VM contention before head claim; and preempted/migrated producer/
consumer cancellation before/after copy and after delivery commit. Tests pause only
qualification continuations and release them to prove ordinary cleanup progress.
Reservation stages 6/7 cancel between large-copy chunks. Exact frame baselines are
asserted after cleanup, and cancelled userspace continuations are forbidden.

Both C and Rust payloads execute the new endpoint ABI; the Rust example verifies
actual copied delivery, shutdown/drain errors and close through its library.

The implementation evidence records actual commands and results; earlier failed
attempts are not passes. The initial 4-CPU failure was a test expecting EAGAIN while
a second slot was available; it was corrected to assert concurrent append and
preservation of both accepted records. Intermediate lint failures were missing
unsafe-comment placement and an unused mutable binding; final checks must pass.

Hardware preservation on the designated ThinkPad remains unverified. No physical
access or milestone-specific hardware exception was available. BOOT-001, VM-001,
FB-001 and PAYLOAD-001 remain independently resolved; inherited regressions and the
ongoing syscall-reference/both-language obligation are retained. M8b's shared
mutex/semaphore boundary is not reached by endpoint-only publication.

The prior copied-name/zero-frame unlink contradiction is resolved by the explicitly
approved handle-only API. The current proposal, syscall reference and both bindings
match that amendment. New guest coverage includes rightless publish handles,
ordinary-open/lookup-only denial, anonymous/stale/wrong-type errors, aliases,
replacement safety, concurrent unlink, directory-handle close, publisher exit,
zero-free-frame Rust delivery/unlink and teardown with retained bindings. Earlier
evidence in qualification/evidence/m8a predates the amendment; current evidence
is in qualification/evidence/m8a-handle-unlink. Hardware preservation and independent
acceptance remain outstanding; no debt closure is claimed by implementation.

## Review corrections (R8A-01 / R8A-02 / R8A-03)

Call 22 now ingests its descriptor using `Resident::read`, with a sleeping VM
pin and user-readable checks at every page-table level. No demand page is created;
other input descriptors still use the existing populating copy. The ABI sizes,
registers, rights and wrappers are unchanged; their residency documentation and
the reference header now match the complete allocation-free syscall contract.
Regression cases exercise a descriptor split 47/1 bytes across a page boundary,
absent backing with/without memory pressure, unchanged free-frame counts, queued
record preservation, and successful resident boundary delivery via the C wrapper
at zero frames. The Rust resident-stack receive/unlink case remains exercised.

Qualification-only IPC hooks stop open and receive before registration, then
inject cancellation either there or after registration with intrinsic park state
1 (Parking). The latter self-injects with IF clear after dropping the condition,
so one CPU can exercise the exact window without spinning with interrupts masked.
It observes state 1 -> 3, repeats termination, and counts exactly one runnable
publication at scheduler handoff; the pre-registration case counts zero. Both
check forbidden userspace continuation, empty directory/endpoint wait lists and
exact reclamation at zero free frames. Existing blocked-wait tests remain.

Two independent receiver processes register sequentially; guest instrumentation
records registration and head-reservation order. The first reservation pauses
while a second record is available; the second receiver cannot pass it. Each
userspace receiver also verifies its expected record. A separate receiver dies
with its handles intact, after the driver relinquishes its own receive grant.
Only ordinary termination/reaping closes the last receiver; a surviving ring-3
SEND-only peer observes EPIPE and completes unrelated endpoint work. Before open,
that peer tries a foreign numeric handle which is absent from its own table;
production send/shutdown both reject it with EBADF.

Hooks/counters exist only in qualification builds and do not change production
scheduling, handle or queue semantics. Mandatory transcript tokens and negative
host tests require every new case. Current correction evidence and limitations
are recorded separately from the immutable independent review and historical runs.
The founder's M8a QEMU-only acceptance exception is recorded in MILESTONE_REVIEW.md;
physical validation remains unperformed, with no claim of hardware qualification.
