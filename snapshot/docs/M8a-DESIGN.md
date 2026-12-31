# M8a design proposal: byte messages and named rendezvous

Status: original proposal; M8a implementation subsequently requested by the founder.
See [implementation contracts](M8a-IMPLEMENTATION.md) for delivered behavior,
qualification and the founder-approved handle-only unlink amendment. Independent acceptance
is not claimed. Part one of the founder-requested
M8a/M8b/M8c split; see [the design index](M8-DESIGN.md). Depends on accepted M7.
This document does not record implementation approval or milestone completion.

Prepared on local `milestone_08_dev`, based on accepted integration commit
`fdceea44afd87324365a25c04cf788c2de44284a`. Remote refs were fetched and the
integration tip matched `origin/master`; the latest accepted milestone is M7 at
`22e2be5ea6a774a8e52c302b9910ccb3295c51fe`. The subsequent integration change
only reorders Phase 4. The initial worktree was clean.

## Approved unlink amendment

The founder explicitly approved and requested implementation of publication-aware
handle unlink in the implementation conversation. This supersedes the original
name-based unlink proposal and resolves its zero-frame allocation conflict.
Publish returns a prepared rightless endpoint handle with exact binding/unlink
authority. Named open retains the binding and can request unlink authority with
OPEN_UNLINK, requiring directory LOOKUP|PUBLISH independently of endpoint rights.
Call 20 takes only that handle. No name is copied or resolved during unlink;
acquisition can allocate/fail, unlink cannot. Closing a handle does not unlink.
Old bindings cannot delete replacements or aliases; anonymous handles have no
publication to unlink. See SYSCALLS.md for exact ABI, errors and lifetime rules.

## Original design decisions

Use unidirectional, bounded, copied-message endpoints and explicit object-directory
handles for rendezvous. Send is nonblocking; receive and optionally open-existing
sleep. A successful send transfers a private byte copy into a FIFO, not a promise
that a receiver has processed it. Applications build replies with another
endpoint. There is no RPC framework, shared-memory transport, handle transfer,
timeout or process-spawn API in M8a. M8b extends the same publication/open
mechanism to mutexes and semaphores; M8c adds message handle attachments.
M8a exports endpoints only and preserves existing process-local synchronization.

Queue capacity and maximum message size are selected at endpoint creation and
backed in full before success. The last receive-capable handle closes the endpoint
terminally. Explicit shutdown does the same. Already accepted messages can be
drained; new sends and new receive-handle acquisition fail after shutdown.

These choices establish new observable delivery, authority, capacity and failure
contracts. They require the dedicated design approval mandated for M8a in
milestones/. Existing M6/M7 process-local synchronization contracts do not
authorize cross-process access to their UnsafeCell state.

## Endpoint model and delivery

An endpoint is a typed reference-counted object. Rights are SEND, RECEIVE and
SHUTDOWN; close continues to use call 13. Creating returns an ordinary handle
with all three rights. Naming exports only an explicitly chosen rights subset.
Numeric handles remain process-local and never confer cross-process authority.

The creator supplies a positive slot count and positive maximum message length.
Checked arithmetic computes a page-backed ring and metadata. Creation reserves
all queue backing, object storage and the initial handle before publishing any
resource. Oversized or unrepresentable requests fail normally. There is no global
endpoint count, message population or arbitrary byte ceiling: actual backing,
address-space and ABI integer constraints bound capacity. Allocation/identity
exhaustion is reported and partial construction unwinds preemptibly.

Send copies a message into fallibly allocated private staging storage before
locking the queue. It checks message length before reading the source. With the
endpoint lock held, it reserves the tail slot or returns full/busy/shutdown.
One tail reservation is allowed at a time; competing nonblocking sends return
retry rather than wait. Copy staging into that reserved slot outside the lock,
then publish the whole record under the lock. Shutdown winning before publication
rolls the reservation back. No partial message is enqueued, and no arbitrary-size
copy occurs with interrupts masked. An empty message is valid and consumes a slot.
Staging is released on every path. Sends may fail for memory even if queue space
exists; prebacking guarantees storage for accepted messages, not infallible
source staging. No endpoint lock spans allocation or user-copy operations.

FIFO means successful append order under the endpoint lock. Each successfully
received record is consumed once. If multiple receivers wait, serve eligible
registered receivers in FIFO order; scheduling return order is not guaranteed.
Producers retry full queues according to application protocol rather than spin
inside a kernel call. The demonstration uses message credits/replies to avoid
busy waiting and to respect queue capacity.

Receive requires a buffer large enough for the endpoint's configured maximum
message size; otherwise it fails before claiming anything. It returns the actual
message length, including zero. A receiver reserves the head under the endpoint
lock, retaining its slot and endpoint reference, then copies outside that lock.
Only one head reservation may be active per endpoint; other receivers sleep.
Successful copy commits removal; a bad copy or cancellation before commit releases
the reservation and leaves the record queued. Failed receive may have modified
part of the destination and must document that fact. The caller retains its own
VM lock only during the bounded validated copy, never while waiting for a message.
Concurrent VM release cannot invalidate a copy in progress.

### Ring states and storage ownership

Each slot has states FREE, RESERVED (producer), COMMITTED, and COPYING (consumer).
All state/index/count transitions occur under the endpoint lock; byte copies
occur outside it. Normal transitions are FREE -> RESERVED -> COMMITTED ->
COPYING -> FREE. Producer rollback is RESERVED -> FREE; failed or cancelled
receive rolls COPYING back to COMMITTED. COPYING still contains an accepted
record and occupies capacity. RESERVED occupies capacity but is not receivable.
The sum of slots in all four states always equals the configured slot count.

Head identifies the oldest accepted record, including a COPYING record; tail
identifies the next append position and advances only on publication. At most
one producer reservation and one consumer reservation exist per endpoint, and
they cannot refer to the same slot. When the last accepted record is removed,
head reaches the next append position, which may currently be RESERVED. A
RESERVED slot does not count as an accepted record or permit head advancement.
Consumers may drain earlier COMMITTED records while a tail reservation exists.
They cannot pass a COPYING head or observe unpublished tail bytes. A rollback
leaves tail at that same position for the next producer.

The endpoint owns all ring backing from successful creation through final
destruction. A reservation grants its continuation exclusive access to that
slot's payload, retains an endpoint reference, and prevents reuse until that
continuation commits or rolls back under the lock. No other thread, shutdown
operation or reaper can recycle or free the slot on its behalf.

Shutdown may set the terminal closed flag while either reservation exists; it
does not wait for the copy or reclaim its storage. A producer finishing after
shutdown must roll RESERVED back to FREE and return shutdown, never publish.
A consumer may finish draining its already accepted record after shutdown.
Once closed, an empty accepted-record count reports closure even if an unpublished
producer reservation still exists. That producer's reference keeps backing alive
until rollback; final object destruction additionally requires all reservations
and other references to have been relinquished.

### Copy progress, VM and scheduler contract

Receive, including wait registration, delivery and rollback, allocates no kernel
memory. It uses creation-time queue backing, intrinsic Task wait links and fixed
stack state. Its complete 48-byte input descriptor must already be resident and
user-readable; VM-stabilized ingestion returns EFAULT for absent backing without
population or queue changes. Its destination must already have writable resident pages for the
bytes actually delivered. A valid demand reservation with absent backing returns
the documented bad-buffer error without populating pages or consuming the message;
callers may touch/commit their buffer before receiving. Existing copy_user can
populate demand pages, so it cannot supply this receive guarantee unchanged.
Implement a VM-guarded, permission-checking copy-out through resident RAM aliases
which neither allocates nor faults in user pages. Receiving at zero free frames
with a resident writable buffer must succeed.

Before claiming a head slot, acquire the destination Space's sleeping VM guard;
any wait for that guard occurs without an endpoint reservation. Then recheck and
reserve the eligible head under the endpoint lock. If none is available, release
the VM guard before entering the ordinary receive wait/recheck protocol. Retain
the guard across validation, copying and commit/rollback so release/protection
changes cannot invalidate destination frames. Do not call a helper which tries
to reacquire the same guard. This introduces one explicit lock-order edge:
VM guard -> endpoint condition lock, for short reservation/finalization checks
only. No endpoint path acquires or waits for a VM guard while holding its lock.
No VM guard is held while parked on endpoint work.

Producer source validation, demand population if needed, staging allocation and
user-to-staging copy all finish before claiming a tail slot. Once reserved, the
producer only copies between owned resident kernel buffers and finalizes state.
Neither reservation owner waits on application code, another process, a sleeping
lock, I/O, page population, allocation or a TLB acknowledgement. Short endpoint
lock acquisitions cannot depend on such operations either. Copies have a finite
length bounded by the endpoint's configured maximum; process them in page-sized
chunks with cancellation checks between chunks, then complete or roll back.

Copies remain preemptible and migratable. The existing round-robin scheduler must
retain and eventually reschedule their kernel continuations, including after
process termination; cancellation cannot discard a reserved continuation or retire
its stack. Each scheduled chunk makes finite progress without external waits.
Under the scheduler's ordinary fairness/progress assumptions this guarantees
completion or rollback; no hard wall-clock deadline is promised. Required cleanup
ends the reservation and releases VM/object pins before the cancellation safe
point permits retirement. Forced suspension hooks exist only in qualification
and must release the continuation to test this guarantee.

The reservation owner must finish or roll back through normal control flow even
after termination is requested. After commit, cancellation does not redeliver a
record. Application acknowledgement is necessary for recovery from receiver death
after delivery; M8a does not promise durable or transactional application delivery.
No receive operation retains another process's user pointer or memory mapping.

Shutdown is idempotent, terminal and serialized with append, head reservation and
receive-handle acquisition. It wakes all receivers. Receivers drain existing
records before reporting peer closure; an empty closed endpoint reports closure
immediately. No new receive handle may resurrect it. Existing pinned receives
may finish after their handle closes. Count receive authority in installed handles,
not in transient object pins or names. Handle-table detach, directory open and
last-receive close must interlock with this count transactionally. In particular,
failed handle installation cannot transiently close a live endpoint.

Process retirement closes its handles after cancelled continuations finish.
Thus receiver-process death eventually closes its endpoints without killing
unrelated senders. Sender death does not close an endpoint: producers have no
exclusive owner identity. Applications requiring producer completion send an
explicit end message. An abandoned published name can retain queue memory until
unlink/session teardown; this is explicit namespace ownership, not a hidden leak.

## Naming and startup authority

Implement F2's distinct object-directory API. Bootstrap owns a system directory
and one initial session directory. Give each initial process explicitly selected
directory handles through a versioned startup record in its private mapped data;
pass its address at entry. Preserve the original workload arguments in that
record. Later spawn/init can supply the same authority explicitly. No syscall
returns an ambient writable global directory to every caller.

M8a directories are flat: no user directory creation, parent links or entries
referring to directories. This prevents directory-reference cycles by construction
without introducing a VFS-like object tree. System and session scope are explicit
bootstrap-owned directory instances, not special interpretations of name strings.

Names are nonempty byte strings containing only ASCII letters, digits, underscore,
hyphen and dot; dot and dot-dot alone are invalid. Slash and NUL are invalid.
Comparison is exact and case-sensitive. Length is explicit; fallible dynamic
storage and checked size arithmetic avoid an arbitrary name-length cap. Validate
and copy names before directory locking.

Directory rights are LOOKUP and PUBLISH (including unlink). Bootstrap grants
PUBLISH only to the designated coordinator/service publisher, and LOOKUP to its
peers. A name cannot be squatted by a lookup-only process. This is the initial
authority policy; identities, ACLs and sandboxes are not implemented early.

Publish takes a directory handle, name, object handle and exported rights. It
is create-exclusive: duplicates fail, never silently open. The directory entry
holds an object reference and immutable exported rights ceiling, but no
RECEIVE-handle count. Publication checks the publisher's directory authority and
that the export is a subset of its pinned object handle's granted rights at
publication time. The resulting entry owns that grant independently; later
publisher handle close or publisher exit does not revoke or change it. Open
takes a directory handle, name, expected object type and requested rights;
requested rights must be a subset of the entry's stored ceiling. It does not
consult the publisher's current handle table. Each opener still requires directory
LOOKUP authority and must satisfy endpoint lifecycle checks. Only endpoints are
publishable in M8a. Define type validation and rights handling so M8b can add
mutexes and semaphores through these same APIs. Directories and thread completion
objects are not publishable. Wrong-type and denied opens fail.
Preallocate handle storage before locking; lookup pins an entry/object before unlocking and
installs only a fully authorized handle. No directory lock nests with a process
table or endpoint lock. If close wins before RECEIVE installation, open fails.

Open optionally waits for publication, using a directory condition queue. This
allows independently booted programs to rendezvous without polling or a host
dispatcher. Registration rechecks name presence under the directory lock;
publication wakes waiters, which recheck under that lock. Absence without WAIT
returns not-found. An entry found and pinned before unlink remains openable,
subject to endpoint shutdown. Replacing a name never redirects an existing pin.

Unlink takes a publication-aware handle with separately granted authority, removes
only that exact discovery binding and releases its list reference outside the lock.
It does not close handles or shut down an endpoint. Bound handles retain immutable
entry/directory pins until close. Publish returns a rightless bound cleanup handle;
OPEN_UNLINK requires directory LOOKUP|PUBLISH and is independent of endpoint rights.
There is no name-based unlink call. Restart requires the publisher
to unlink the stale name, create a new endpoint, and publish exclusively. Old
handles continue to refer to the old endpoint. Explicit session teardown closes
the session directory to new operations, wakes open waiters with cancellation,
and releases its entries preemptibly; existing object handles remain valid.
System-directory names require explicit publisher cleanup. The kernel bootstrap
owns the initial session lifetime; no public session-management API is added.

## Locking, cancellation and ownership

Use a short per-endpoint lock for ring state, reservations, receive-authority
count and receive waiters. A separate short per-directory lock protects entries,
directory closure and open waiters. Unrelated endpoints and processes progress
independently. Endpoint/directory state must not rely on process-local locks.
Existing mutexes, semaphores and thread completion retain their M6/M7 protection
until M8b; do not export their UnsafeCell state prematurely.

Reuse intrinsic Task wait links and the existing Parking/Blocked/Woken handshake.
Each queued call pins its condition object until removal. A waker tests each
waiter's own process termination state, never the sending process's state.
Cancellation wakes a continuation through its park lock; the resumed call removes
its queue link under the correct condition lock before releasing its object pin.
Spurious wakes recheck/re-register. No raw queued Task pointer outlives that pin
and suspended continuation. Registration checks cancellation through prepare_park
to close the request-versus-registration race.

Endpoint/directory condition locks may nest only with a thread's park lock.
They never nest with process table/member locks, other condition locks or run
queues. The sole VM nesting exception is VM guard -> endpoint lock for receive;
no condition lock may acquire a VM guard. Termination takes process membership
then park locks and never endpoint/directory locks. Claim exactly one wake token
and publish outside condition locks with interrupts masked. Allocation, copying,
destruction and namespace teardown remain preemptible. Lock acquire/release
publishes queue contents. No shared user mappings are introduced.

### Lock-order verification

The current kernel has IRQ-safe lock and preemption guards but no general
lockdep facility. M8a must add focused debug/qualification instrumentation for
the receive-only VM guard -> endpoint lock exception; a full lock dependency
framework is not required. Assert at every VM-guard acquisition entry, before
attempting acquisition or parking, that the current execution context holds no
endpoint/directory condition lock. Instrument those lock guards with balanced
entry/exit tracking, covering helpers and error/Drop paths as well as direct
syscall bodies. An assertion only at the receive call site is insufficient.

Track sleeping VM ownership with the continuation so preemption/migration cannot
attribute it to a different task. Track IRQ-safe condition ownership only for its
actual guard lifetime, including interrupt context where applicable. Checks must
allocate nothing, introduce no sleeping dependency and report an inversion before
the forbidden acquisition can deadlock. Enable them explicitly in qualification
builds even if ordinary release builds omit debug assertions.

Audit the transitive paths from endpoint operations through wake-token claiming,
cancellation, guard cleanup, final reference release and object destruction.
None may acquire a VM guard while a condition lock remains held. Release detached
references outside condition locks; defer destruction if a final drop could enter
VM/reaper cleanup. Likewise, receive rollback must drop its condition guard before
releasing the VM guard or invoking cleanup that can publish wakes. Record the
actual lock edges and checked cleanup paths in the implementation handoff;
runtime checks supplement that source-level ownership/ordering proof.

## ABI and error contract to implement

Add versioned fixed-width descriptors for endpoint create, publish, open, send
and receive, plus handle-only unlink and shutdown calls. Preserve calls 0–16. Assign
exact numbers and field offsets in implementation, updating docs/SYSCALLS.md and
both payload libraries in the same change. Existing mutex/semaphore syscall
contracts and wrappers remain process-local and unchanged in M8a; verify consistency.
Descriptors include size/version and reserved-zero flags; reject unsupported
flags separately from malformed inputs.

Define errors for invalid descriptors/ranges/arithmetic, unsupported flags, bad
user copies, stale/wrong-type handles, insufficient rights, not-found, duplicate
name, full queue or active tail reservation (retry), oversized message/undersized
receive buffer, terminal shutdown,
cancellation and allocation/identity exhaustion. Use established errno-style
negative returns, with explicit per-call conditions. Send returns accepted byte
count and receive returns delivered byte count in RAX; errors are negative. No
output descriptor write may fail after an irreversible delivery commit.

## Integration and validation plan

Preserve COMMIT, VM, demand, mutex, semaphore and continuous A/B/C workloads.
Add real independent ring-3 coordinator and worker programs with private address
spaces. The coordinator creates/publishes work and reply endpoints; workers open
through their authorized session handles, receive numbered jobs, compute results
and send replies. Coordinator verifies job identity, exactly one result per job
and an exact aggregate, then sends end messages. Queue credits are messages.
Startup supplies authority only; it never computes replies or transfers work on
the programs' behalf. Retain linked-in executable scaffolding until M10.

Curated 1/4-CPU guest qualification must cover blocking rendezvous/receive, FIFO
and exact-once successful receive, full queues, zero-length/max-length records,
bad pointers and failed-copy retry, invalid descriptors/rights/names, duplicate
publication, stale handles and cross-process numeric-handle isolation. Exercise
unlink/open and restart races, last-receive close, explicit shutdown/drain,
session teardown, receiver death with live senders, and independent progress.
Force a producer pause in RESERVED while consumers drain earlier records; race
shutdown with both copy reservations and check that unpublished bytes never
appear, slot reuse waits for rollback, and backing survives last-handle close.
Exercise ring wraparound and one-slot endpoints with these same interleavings.
Verify open against the immutable rights ceiling after publisher handle close
and exit, plus denial of rights beyond that ceiling.

Inject every constructor/handle/name/staging allocation failure and check exact
frame recovery. At zero free frames verify receive, shutdown, unlink, cancellation
and retirement without allocation; send must return ordinary staging exhaustion.
Receive into resident writable pages must succeed with unchanged allocation
counters; receive into untouched demand pages must fail without population and
leave the message available for retry. Contend the VM guard before receive and
verify no slot is reserved while it sleeps. Preempt/migrate both reservation
owners, cancel between copy chunks, and verify rollback/commit completes before
retirement without waiting for any peer action.
Run these cases with lock-order instrumentation enabled, including normal wakes,
cancellation before/after parking, failed-copy rollback, shutdown, last-handle
close and final object destruction while receive contends with VM mutation.
Verify that the detector rejects an injected forbidden acquisition using a
nonblocking validation probe or isolated expected-failure case, without executing
the potentially deadlocking lock operation. Exercise preemption/migration while
holding the VM guard and check balanced tracking after every cleanup path.
Force cancellation before/after registration, inside Parking, during a reserved
head copy and after commit; verify no duplicate runnable publication, stale wait
links, premature object reclamation or return to cancelled userspace. Use bounded
guest assertions and host observation; host tools cannot implement IPC.

Run formatting, configured Clippy variants, affected host tests, full-system build,
the normal multi-process demonstration and targeted VM/mutex/semaphore/reaper/OOM
regressions. Cross-process waits and shared handle dispatch warrant integration
coverage beyond isolated queue tests. Physical ThinkPad preservation remains
unverified until actually tested; prior milestone exceptions do not waive M8a.

BOOT-001, VM-001, FB-001 and PAYLOAD-001 are independently resolved. Retain relevant
regressions and the ongoing syscall-reference/C/Rust-library obligation. The M6/M7
process-local lock boundary for shared synchronization is explicitly assigned to
M8b; M8a never exports those objects. Cross-process endpoint waits must already
meet the per-condition synchronization and cancellation requirements above.
No executable code changed, and no builds or guest/hardware tests were run during
this proposal. M8a implementation and independent acceptance remain outstanding.
