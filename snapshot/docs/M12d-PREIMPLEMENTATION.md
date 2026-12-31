# M12d: Seats and init input ownership — focused review proposal

Status: **proposal approved by the founder on 2026-11-14; implementation authorized**.
The subsequent explicit assignment to implement M12d supersedes the earlier hold.
Contracts below remain the approved architecture, including feedback through
`7067153` and explicit M17 enforcement deferral. Implementation and qualification
are described in [M12d-IMPLEMENTATION.md](M12d-IMPLEMENTATION.md); independent
validation and acceptance remain outstanding.

The founder's approved lifetime amendment replaces explicit seat deletion with
reference-counted lifetime, including subscriptions as references. This supersedes
the milestone/design's explicit-deletion and deletion-wakeup criteria. Independent
implementation validation and milestone acceptance remain required.

Local branch: `milestone_12d_dev`. Clean accepted base:
`321ed1b8db54b64989245352b63907e317111880` (peeled `milestone_12c`).
Fetch and remote inspection on 2026-11-14 confirmed master, origin/master and the
published peeled tag agree. No M12d implementation branch previously existed.

## Scope and authority

Deliver a managed default seat, independent subscriptions, real two-keyboard
aggregation and init's consumption-only startup grant. Preserve M11b source
events and direct diagnostic readers, existing init supervision and filesystem/
IPC demonstrations. M13 consumes this same seat interface. Pointer and touch
extensions use typed source events; no character translation enters the kernel.

Propose three new typed objects, using existing process-local handles:

| Object | Rights | Operations |
| --- | --- | --- |
| Input manager, kind 8 | MANAGE=1, DELEGATE=8 | Create seats |
| Seat control, kind 9 | MANAGE=1, SUBSCRIBE=2, DELEGATE=8 | Bind/unbind; create independent subscriptions |
| Seat subscription, kind 10 | CONSUME=4, DELEGATE=8 | Read, inventory/state synchronization, stream metadata |

Unknown rights bits are invalid; requested rights must be a subset of the
source handle's rights and the object's mask. Delegating any of these objects
additionally requires DELEGATE on the **source** handle, even when the requested
rights omit it. Zero-rights grants cannot bypass that requirement. Subscription
metadata reveals only that subscription's seat and observed source information.
There is no named object-directory publication or lookup for these new kinds.
Existing IPC attachments continue rejecting them with EOPNOTSUPP; enabling a
new attachment kind later must apply these same delegation/domain checks.

Bootstrap gives only the initial init process the manager handle, as an explicit
additional startup grant. Neither executing `/bin/init` nor being init's child
recreates it. No process-global implicit management privilege is inherited.
Seat identities are diagnostic metadata, not lookup keys that acquire references
or authority. There is no global seat registry, LIST or REOPEN operation; new
control references come only from CREATE or authorized sharing of an existing
control handle. A subscription cannot be opened by numeric seat ID. Consuming,
creating independent queues, assigning sources and passing authority are separate
checks.

Extend call 38's existing startup grant acquisition for kinds 8–10, retaining
object identity and reducing rights. Init creates a subscription with CONSUME |
DELEGATE and grants only CONSUME to its configured input service. Shared grants
share one queue, read reservation, loss state and future authorization domain;
they do not create a reader. Independently created subscriptions have independent
queues. Failed grants follow the existing unpublished-child rollback protocol.

For M12d binding, require MANAGE on the seat and READ | CONTROL on an input-device
open. CONTROL becomes the explicit binding permission; a plain READ open cannot
assign a source. This is an observable refinement of existing input opens and
must be documented and tested in both wrapper libraries and the syscall reference.
It is not raw-input isolation: ordinary processes can still request CONTROL at
open until the M17 enforcement described below.

## Proposed syscall and data interface

Reserve call 42, `seat_control`, with RDI pointing to eight little-endian u64
words: `size=64, version=1, operation, handle, argument, rights, output,
output_bytes`. Unused words must be zero. Return a new positive local handle for
object-creating operations, zero for successful mutation, and negative errno on
failure. No fallible output copy occurs after publishing a new handle.

| Operation | Required handle / argument | Other fields |
| --- | --- | --- |
| 1 CREATE | manager / zero | rights selects control handle rights |
| 4 BIND | seat control / device-open handle | other fields zero |
| 5 UNBIND | seat control / source identity | other fields zero |
| 7 SUBSCRIBE | seat control / zero | rights selects subscription rights |

Operations 2, 3 and 6 are unassigned and rejected with EINVAL; the removed
proposal's numbers convey no implemented compatibility obligation. All operations
require zero output/output_bytes. There is no explicit seat-destruction operation.

CREATE requires manager MANAGE; BIND/UNBIND require seat
MANAGE; SUBSCRIBE requires seat SUBSCRIBE. New control rights are bounded by the
manager's authority: MANAGE permits MANAGE | SUBSCRIBE; adding DELEGATE requires
manager DELEGATE. Creating a CONSUME subscription requires SUBSCRIBE; creating
one with DELEGATE additionally requires seat DELEGATE. IDs never repeat.
No public name conveys input access. Counters fail on overflow rather than wrap.

### Initial synchronization belongs to the consumer

SUBSCRIBE always creates an independent subscription in UNSYNCHRONIZED with
reservation NONE, an empty funded FIFO and no committed starting boundary.
It does not perform an implicit SYNC or replay observed held keys as presses.
Link its queue into seat fanout under the seat serializer before publishing the
new handle, so reports after registration use the normal enqueue/loss rules.
Reports queued before the consumer starts do not make the subscription readable.
Overflow or membership invalidation may change UNSYNCHRONIZED to OVERFLOWED;
neither state permits ordinary delivery before a successful consumer SYNC.

Init creates the subscription and grants its handle, but performs neither SYNC
nor reads on it. Startup grant publication shares that exact subscription without
changing its current UNSYNCHRONIZED/OVERFLOWED state, consuming queued records or
selecting a boundary. The consumer allocates its own snapshot/output storage and calls SYNC
before its first read. Only that successful SYNC establishes its initial valid
boundary and installs the consumer's initial observed key/modifier state. Failed
attempts leave no committed boundary; EAGAIN is retried under the existing SYNC
contract. An ordinary read attempted first returns EOVERFLOW.

For respawn, init creates and grants a new UNSYNCHRONIZED subscription with its
own FIFO, reservation, invalidation generation and committed-position state.
No unread records, partial report position or synchronization state are copied
from the old subscription. The replacement consumer performs its own first SYNC;
seat membership and continuously tracked source state persist independently.
Closing init's old handle does not reset or revoke references held elsewhere;
the old subscription follows the reference-counted lifetime and M17 revocation
contracts. Authorized grants of an existing subscription still share its current
state; only SUBSCRIBE creates an independent reader.

Reuse call 29 file-read's existing 56-byte I/O descriptor for subscription reads
by extending typed dispatch, requiring CONSUME, zero flags and offset zero.
Reuse call 37 ioctl for seat metadata and synchronization, with CONSUME and
operations 0x200 INFO and 0x201 SYNC. Do not pretend a seat is a VFS pathname or
change ordinary filesystem/device rights. Close remains the common handle close.

INFO uses a 64-byte v1 descriptor: `size, version, seat_id, record_bytes=40,
capacity, inventory_generation, stream_sequence, flags`. SYNC uses an 80-byte
v1 descriptor: `size, version, entries, entry_capacity, entry_count,
inventory_generation, stream_sequence, aggregate_modifiers, flags, reserved=0`.
Entries are 128 bytes: `source_id:u64, source_sequence:u64, flags:u64,
modifiers:u32, reserved:u32, keys:[u8;96]`. M12d entry flags indicate keyboard
and observed-state-only. Inventory is ordered by source ID. A too-small array
returns ERANGE with required entry_count, without changing queue state.

SYNC follows the boundary, reservation and commit contract below. Output is valid
only on success, except the required entry_count on ERANGE. Failed calls may have
written tentative output; callers must ignore it. No user pointer is retained.
Acquisition never holds a seat lock while waiting for VM.

### Subscription state and SYNC linearization

Persistent delivery state and temporary operation ownership are separate:

| Persistent state | Meaning and permitted delivery |
| --- | --- |
| UNSYNCHRONIZED | Newly created subscription; no committed starting boundary. Reads return EOVERFLOW; SYNC may establish one. |
| SYNCHRONIZED | A committed snapshot boundary and a contiguous event suffix exist. Reads may consume that suffix. |
| OVERFLOWED | FIFO overflow or a membership change invalidated continuation. Reads return EOVERFLOW; only successful SYNC restores delivery. |
| TERMINAL | An unrecoverable stream failure (including sequence/generation exhaustion) has closed delivery. Reads and SYNC return ENODEV; no recovery or new reservation is permitted. |

RESERVED is temporary ownership, not a fifth persistent delivery state. Each
subscription has `reservation = NONE | READ | SYNC`, an exclusive operation token,
a nonwrapping invalidation generation, and a committed position. The position
records a completed report boundary plus any successfully delivered record prefix
of the next report; reads may split reports as in M11b. All shared handles observe
these same fields. Independent subscriptions have separate fields.

Acquire/release reservation under the subscription condition. At most one READ
or SYNC owns it; competing calls park with cancellation/terminal-failure wakeups. Do not
hold the condition while parked. SYNC can reserve any nonterminal persistent
state. READ reserves only SYNCHRONIZED with available records; an empty queue
wait does not monopolize a reservation needed by SYNC. Recheck persistent state
after every wake. INFO neither reserves nor advances delivery.

The transitions are:

- Creation -> UNSYNCHRONIZED, reservation NONE.
- Successful SYNC commit -> SYNCHRONIZED at its returned complete boundary B,
  whether previously UNSYNCHRONIZED, SYNCHRONIZED or OVERFLOWED.
- A report that cannot fit in full -> OVERFLOWED and generation increment.
  Binding, unbinding and source disappearance do the same at their membership
  boundary, including when the previous state was UNSYNCHRONIZED/OVERFLOWED.
  These transitions are allowed while READ or SYNC owns a reservation; the
  reservation pins backing but does not freeze producers or validity.
- Unrecoverable stream failure -> TERMINAL from any state; wake all waiters.
  Increment generation if representable; the terminal flag itself always
  invalidates a pending operation, even at counter exhaustion.
  TERMINAL is absorbing. Source disappearance alone is a membership
  invalidation, not subscription termination; an empty live seat remains usable.
- Reservation release -> NONE without changing persistent state or committed
  position. Allocation/copy/validation failure or cancellation does not itself
  synchronize, consume or discard records. Concurrent producer/failure effects
  still apply; failure does not undo an independently committed invalidation.

Generation/sequence exhaustion must cause a terminal diagnostic transition,
never wrap and permit an ABA match. Retain pinned queue backing until the active
operation releases it, even if invalidation logically discards unread records.

SYNC has two distinct points, **capture** and **commit**:

1. Reserve SYNC. Prepare fallible snapshot storage outside the seat serializer.
   Under that serializer and then the subscription condition, capture complete
   inventory, per-source observed keys/sequences, aggregate modifiers, inventory
   generation M, seat report boundary B and subscription invalidation generation
   G. B identifies state immediately after report B, including any membership
   transaction at or before it. If prepared storage is insufficient, release
   locks and grow/retry without advancing the committed position. Never allocate
   while holding the subscription condition.
2. Release serialization before acquiring/pinning VM; validate and copy all
   snapshot outputs. Input producers continue normally. A previously OVERFLOWED
   queue may be recovered, but every *new* report that cannot fit must increment
   G even while already OVERFLOWED. Producers append a complete report whenever
   it fits, including while delivery is invalid; this retains a possible recovery
   suffix without making old history readable. Thus a pending recovery cannot
   overlook further loss. Recovery under continuing overflow may return EAGAIN
   repeatedly; no wait-free recovery is promised.
   Do not clear loss, consume old records or advance the position at capture.
3. Reacquire seat serializer -> subscription condition and arbitrate with caller
   cancellation through the existing task-park admission mechanism. Verify the
   same reservation token, a live seat/subscription and caller, unchanged M/G,
   and retention of the complete report suffix B+1 through the seat's current
   boundary C. A new overflow or membership invalidation returns EAGAIN; terminal failure
   returns ENODEV; caller cancellation returns ECANCELED. No failure advances the
   subscription's committed position.
4. With those checks and locks still effective, discard only queued records at
   or before B (including any old partially delivered report), set the committed
   position to complete boundary B with no partial prefix, clear the old loss
   indication and set SYNCHRONIZED. **This atomic subscription update is SYNC's
   successful linearization point.** No allocation, output copy or other fallible
   action follows it. Release reservation and locks, notify competing consumers,
   and return success. The caller installs snapshot outputs only on that success.

A successful SYNC therefore returns observed state **at B**, not necessarily the
latest state at return. At commit, every report B+1 through C is retained in order;
every later committed report extends that suffix or explicitly invalidates it.
The next consuming read begins with the first record of report B+1, blocking if
none exists, unless another operation on a shared handle has already advanced
the same subscription or an intervening invalidation/termination is reported.
No event at or before B is delivered after that commit. With multiple shared
readers, this guarantee applies to the subscription's serialized consumption
order, not to whichever thread happens to issue the next syscall.

Each READ record commit rechecks SYNCHRONIZED, its reservation token and captured
generation under the subscription condition, ordered against membership/loss/
terminal-failure transitions. An invalidated reservation cannot commit another record.
Return any already committed complete-record byte prefix; otherwise return
EOVERFLOW or ENODEV. A prefix may end inside a report: consumers must discard
that partial report when the next call reports invalidation, as in M11c.
This prefix consists solely of record commits that won serialization **before**
the invalidation. It is not permission to drain old queued records afterward.
An overlapping read can return that earlier successful prefix after overflow has
occurred; a read with no earlier committed prefix returns EOVERFLOW. No ordinary
read record can commit while OVERFLOWED, even if queue capacity later becomes
available. A new read observes this error before delivering any records, including
when old records remain in storage. TERMINAL takes precedence over loss.

Source disappearance/unbind before SYNC commit changes M/G and prevents success
using that old inventory. A later capture can succeed with the source absent and
its modifiers withdrawn. Terminal failure before commit prevents success permanently.
Invalidation or terminal failure **after** successful commit may precede syscall return;
it does not retroactively fail the earlier operation, but the next read observes
the new delivery state. This distinction fixes the race boundary explicitly.

The guarantee concerns kernel-committed reports, subject to M11b's accepted silent
transport-loss limitation; it does not reconstruct events never received.

Errors: EBADF for missing/wrong-kind handles; EACCES for insufficient operation
or delegation rights/amplification; EINVAL for layout, flags, rights-mask, length
or offset errors; EOPNOTSUPP for unsupported version or non-input binding;
EFAULT for invalid user ranges; ENOMEM for fallible preparation; ENODEV for
disconnected sources or terminal seats; EBUSY for a source already assigned;
ENOENT for an unbound source; EOVERFLOW for lost/initially
unsynchronized subscription or exhausted sequence/identity space; ECANCELED for
caller termination. Unsupported ioctl returns ENOTTY. Document exact precedence,
copy-exhaustion mappings and register/clobber contracts alongside implementation.

## Reports, membership and state

Keep the 40-byte M11b event layout. Seat sequence is a separate monotonically
increasing report sequence shared across its sources; source identity is retained.
The per-source observed sequence remains available in SYNC inventory. Whole
reports from concurrently active sources are serialized per seat; reports never
interleave. Timestamp each seat report at serialization with the common monotonic
clock, making timestamp order agree with stream order. Direct-source timestamps
and sequences retain their existing contract.

Membership reports use a reserved new event type (0x100), code ATTACH=1 or
DETACH=2, the affected source ID, followed by SYN_REPORT. Attach/detach forces
affected subscriptions to resynchronize before further input consumption. SYNC
provides the complete inventory and source states at one boundary; no enumeration
gap loses attachments. This deliberately permits discarding queued pre-snapshot
input on a membership change, with explicit EOVERFLOW, rather than silently
substituting new state. Document this limited policy for M13 consumers.

Track held keys per source. Aggregate physical modifier bits are the bitwise OR
of all attached sources' physical modifier states. Releasing Shift on one source
does not clear another source's held Shift. Each typing transition remains a
distinct source-attributed event even for an already-held key on another keyboard.
Set seat event modifiers from the aggregate after that transition. Caps/Num Lock
remain consumer policy, toggled by received press transitions and reset on loss
as in M11c; they are not physical modifier bits. Unbinding/removal withdraws all
state from that source before subsequent seat reports.

Allocate a funded 64-record FIFO per subscription, matching the existing maximum
complete report bound. This bounds buffering/latency per reader, not seats,
sources, processes or reader population. Publish complete reports or record loss;
never silently drop a release or report terminator. Fanout/read/unbind/cleanup
allocate no storage. Independent queues overflow independently. An empty seat
blocks on the existing park/wakeup mechanism and remains usable for later binds.
Virtio's accepted silent transport-loss limitation remains: snapshots contain
observed state and do not certify physical key state.

### Report-atomic enqueue and overflow retention

Decide admission for the **entire** incoming report, including SYN_REPORT, under
the subscription condition. If all N records fit, append all N and publish the
new tail/length atomically with respect to readers. Otherwise append **zero**
records, leave the old head/tail/length unchanged, set OVERFLOWED and increment
the invalidation generation. Never append a prefix, overwrite old records, or
evict only part of a report to make room. This decision is per subscription;
overflow in one reader does not alter delivery to another or source/seat state
tracking. Validate and stage the full source report before fanout.

For 50 occupied records and an incoming 20-record report in a 64-record FIFO,
reject all 20. The original 50 remain physically retained but are immediately
unreadable; they cannot be drained as a reliable history. Loss latches delivery
invalid until a successful SYNC, regardless of later reports fitting. Ordinary
reads never clear loss or discard queued records as a recovery shortcut.

Overflow itself does not discard the queue. Successful SYNC discards records
through its captured boundary B and retains the complete suffix after B; failed
SYNC discards nothing and does not advance the committed position. Terminal failure
may logically discard all unread records, and final reference release reclaims backing,
subject to reservation lifetime. These are terminal cleanup, not loss recovery.
A partially consumed head report can exist because reads split reports; capacity
exhaustion must never create a truncated report at the enqueue tail.

Producers continue the same whole-report admission rule while SYNC is reserved.
They do not wait for its VM work or treat the reservation as extra FIFO capacity.
If another source's report cannot fit after SYNC captures B/G, append none of
that report, increment G and leave delivery OVERFLOWED. The pending SYNC must
return EAGAIN without committing B, even if it has already copied its outputs.
Loss before capture can be recovered at the newer captured boundary; loss after
capture invalidates that attempt. A complete report that does fit changes neither
G nor the latched validity state and must survive a successful SYNC when its seat
sequence is greater than B. Retaining newer reports never rehabilitates the old
queue without SYNC's explicit successful commit.

## Ownership, binding transactions and locking

Separate the managed seat owner from its delivery core. The owner retains source
pins and binding records; the core owns observed inventory and subscriber queues,
but no source/device references. Source fanout links retain only the delivery core.
This makes source -> core retention acyclic: there is no core -> source edge.

### Reference-counted seat lifetime

Every control object retains the seat owner. Every subscription object also
retains the **seat owner**, not merely its delivery core; subscribers therefore
keep source bindings and aggregation alive. Grants retain these same objects.
In-flight operations pin their object through completion/cancellation, and private
construction/grant preparation retains its own references until publication or
rollback. The manager has no implicit reference to seats it created. Source
bindings, source fanout and diagnostic identities do not retain the owner.

Keep the subscription object distinct from its FIFO backing. The core's subscriber
list retains queue backing only, never the subscription object or seat owner.
The subscription retains its queue and owner, and its finalizer removes its queue
link before releasing the owner. Thus owner -> core -> queue has no return edge;
subscription -> owner does not create a cycle. Physical fanout's core reference
cannot keep the seat owner alive after its last real reference is released.

Closing a control handle releases only that handle's reference. If a subscription
or another control reference remains, the seat and its bindings remain live.
Closing the last control handle does not invalidate subscribers or confer control
rights on them. Once all control references are gone, no new control reference
can be acquired by identity, including by the manager. Existing subscriptions can
continue consuming and can be shared only with their existing delegation rights.
Source disappearance still withdraws state; explicit reassignment requires a
retained control handle. Init therefore retains its control reference for policy.

After the last owner reference is released, retire the seat through an
allocation-free, preemptible teardown: unlink each source fanout under source ->
core serialization, clear exclusive membership and release binding/source pins
outside short locks. A source remains busy until its old link is detached; do not
reuse membership early. Reports racing teardown serialize with unlink and may
finish using the still-retained core, but cannot resurrect the owner. Finalize
core/queue backing only after fanout and in-flight references quiesce. Use the
existing iterative retirement mechanism to avoid recursive destruction.

Final owner release cannot race a live subscriber read or SYNC: the subscription
and its in-flight object pin are themselves owner references. Consequently last
close has no deletion-style wakeup contract and no terminal transition visible to
surviving subscribers. A blocked read is stopped by existing caller cancellation/
process termination (or future explicit domain deactivation), not by closing an
unrelated handle. Closing its numeric handle in a sibling thread does not cancel
the already-pinned operation. This follows existing concurrent-close semantics.

BIND prepares source pin, separate seat-owned fanout link, source-state entry and
all backing before mutation. It never borrows or drains the caller open's FIFO.
Under source serialization, verify connection, exclusive membership and caller
authority, then acquire the target seat serializer, install observed source state
and the link at one report boundary. Recheck seat liveness before publication.
Only then is the binding visible. Failure destroys private preparation and leaves
source assignment, existing queues and caller open unchanged. Closing the caller
open after success has no effect on the binding. Direct readers receive the same
hardware reports independently.

### Initial observed state at BIND

Preparation funds an empty source-state entry; it does **not** capture the
initial key state. The authoritative starting state is the source's continuously
maintained, kernel-observed committed state (`input::Source`'s held-key bitmap
and source report sequence), not the binding caller's open queue, its last SYNC,
or a zero-filled bitmap. Source tracking continues with no readers and before
seat assignment. BIND neither drains old events nor queries the physical keyboard.

Hold the source serializer across state capture and binding publication. After
checking connection and assignment, acquire the seat serializer while retaining
the source serializer. Copy the source's current committed key bitmap and report
sequence S into the prepared entry, derive its physical modifiers, insert it in
the seat inventory, and recompute the aggregate OR including that entry. Publish
the source fanout link, exclusive membership and seat ATTACH boundary as one
transaction under both serializers. This is BIND's successful linearization
point; no fallible step follows publication. Subscribers are invalidated at this
same boundary and must SYNC before consuming further input.

Source report commits use that same source serializer through state update and
seat fanout. Thus every source report through S is represented by the initial
state, without replay as typing, and every subsequent committed source report
is routed through the installed link. There is no unlocked capture-to-subscribe
gap. Concurrent seat reports from other sources serialize either before ATTACH
using the old aggregate or after it using the newly installed state. Successful
BIND needs no later key transition to make an already-held modifier effective.

For example, if the kernel has observed Shift down on A before binding A, and
A has not committed a Shift release before a later `a` report from bound keyboard
B, that report carries aggregate Shift. After synchronizing the attachment, the
console therefore types `A` under the proposed US layout (assuming Caps Lock is
off). A Shift release serialized before BIND is absent from the initial state;
one serialized afterward is routed normally and withdraws A's contribution before
later seat reports. A release still pending in the transport has not committed:
seat behavior follows observed report order, not an inferred physical order.

This is the observed-state guarantee inherited from M11b. If the transport never
delivered the original Shift press, BIND cannot discover it; a stale physical
state cannot be repaired by snapshotting a queue or inventing a held-key event.

Order: source sleeping serializer -> seat sleeping serializer -> subscriber short
condition -> task park. Process-table lookup only pins handles and rights; drop
that lock before source/seat operations. No VM acquisition, allocation, user copy,
parking or destruction under a short condition. Fanout traversal is preemptible;
short conditions protect one bounded queue step, not population-wide work.
Reports serialize only their source and destination seat, never unrelated seats.

### Reader wait predicate, publication and wakeup proof

The **subscription condition** exclusively protects FIFO head/length, persistent
delivery state, invalidation generation, reservation/token and intrusive waiter
membership. No reader tests those predicates using only a source/seat serializer
or an unlocked load. Source/seat serializers order production and snapshots;
they do not replace the subscription condition on the read side.

Under that condition a READ can proceed when state is SYNCHRONIZED, reservation
is NONE and the FIFO is nonempty. UNSYNCHRONIZED/OVERFLOWED/TERMINAL yields the
specified error instead of waiting. SYNC can proceed when nonterminal and
reservation is NONE. An owned reservation prevents a second owner; it does not
prevent observing a terminal/error state or registering a waiter. Waiters always
loop and retest; a wake is a hint, not a reservation or delivery grant.

Reader registration uses this exact sequence:

1. Pin the subscription object and current task. Disable interrupts, retaining
   the prior flags, then acquire the subscription condition. Check delivery/error
   predicates and caller cancellation. If ready, acquire the reservation through
   `task::grant` while still holding the condition (condition -> task park), then
   release the condition and restore flags. No blocking registration is needed.
2. If waiting is necessary, hold that same condition while preparing the task's
   park handshake and linking it once into the subscription's wait queue. Preparing
   the handshake takes the task park lock and sets PARKING unless a terminal
   cancellation request already requires WOKEN. Release the park lock before
   releasing the subscription condition. Never release the condition between the
   predicate check, handshake preparation and queue linkage.
3. Release the condition, keep interrupts disabled, and invoke `task::park`.
   The scheduler handles PARKING -> BLOCKED or an already WOKEN handshake after
   pivoting off the continuation's stack. On resumption, consume WOKEN -> RUNNING
   handshake state, restore saved interrupt flags, remove any still-linked wait
   entry under the condition (removal is idempotent), and repeat step 1.

The existing task handshake encodes RUNNING=0, PARKING=1, BLOCKED=2, WOKEN=3.
Its preparation currently checks process termination. The seat implementation
must also ensure preparation checks any supported task cancellation/ownership
closure flags **under the same task park lock**, before choosing PARKING; simply
copying an unchecked wait loop is insufficient. This is an explicit integration
requirement, not a claim that the current helper already checks every flag.

Notification follows every whole-report enqueue, overflow/membership invalidation,
terminal transition and READ/SYNC reservation release, including failure cleanup.
Mutation is first published under the subscription condition. Retain a queue pin
and release source/seat serializers before traversing notification waiters. Take
a finite waiter-count snapshot under the condition; for at most that many entries,
disable interrupts, take the condition, detach one waiter and call
`WakeBatch::wake` (condition -> task park), drop the condition, publish the batch
to scheduler queues, then restore flags. Each critical section claims at most
one waiter; population-wide traversal remains preemptible. No allocation, blocking
or cancellation point may occur between wake claim and publication. Do not enqueue
a runnable continuation while holding a subscription condition. Repeated/spurious
notifications are safe because the task park lock arbitrates the wake claim.

**Empty-queue interleaving proof:** Let R be a SYNCHRONIZED reader with no active
reservation, and P publish a report. If P takes the condition first, R later sees
the nonempty FIFO and reserves without sleeping. If R takes it first, R observes
empty, sets PARKING and links itself before dropping the condition; P cannot
publish between R's predicate test and registration. P then appends the whole
report under that condition and notifies the linked R. If notification wins before
R finishes parking, PARKING -> WOKEN prevents blocking. If R has already blocked,
BLOCKED -> WOKEN claims one runnable publication after the condition is released.
In both cases R resumes and retests the predicate. Another shared reader may
consume the report first, in which case R correctly waits again; an available
report cannot be missed by the check-to-sleep race.

Cancellation does not acquire source, seat or subscription locks. Its request and
wake handshake take the task park lock, release it, then publish any wake outside
object locks. If cancellation wins before registration, preparation observes the
request and cannot sleep; if it wins afterward, it sees PARKING/BLOCKED and wakes
the task. A standalone flag store is not a complete cancellation protocol.
The current process-termination path sets its termination predicate before waking
members, which provides this ordering. Read/SYNC admission and commits use
condition -> task park via `task::grant`: cancellation that wins prevents the
next commit; a commit that wins may return its already committed prefix. Cleanup
releases the reservation under the condition and notifies peers before any
cancellation safe point can discard the continuation. A waiter racing reservation
release either sees NONE while holding the condition or is already registered
for the release notification, by the same proof as the report case.

There is no DELETE operation under the founder's lifetime amendment. Final owner
release cannot have a live subscriber waiter, because its subscription/operation
pins the owner. Terminal stream failure still wakes waiters by changing their
predicate under the condition and using the notification protocol above; it never
acquires source/seat locks while holding the condition. Future domain-deactivation
wakeups must obey the same rule and the separately proposed revocation gate.

UNBIND pins the binding under the owner lock, releases it, then takes source ->
seat locks and revalidates binding identity. Its operation pin prevents final owner
retirement until completion. No path holds seat serialization while acquiring a source lock.
Removal uses the same source -> seat boundary as unbind and leaves the source
unassigned, without automatic reassignment. Rebinding to the same or another seat
is explicit and may return EBUSY during detachment. There is no atomic move API.

Cancellation and user-copy errors preserve unread records except a successfully
committed prefix, consistent with existing device reads. Terminal delivery failure
is distinct from object lifetime: references retain backing until cleanup even
when no future input can be delivered.

## Init and console integration

Before service launches, init enumerates `/devices`, probes supported keyboards,
opens each with READ | METADATA | CONTROL, creates the default seat and binds all
sources. Retain source handles and seat management independently of services.
Enumeration/path/source collections grow fallibly without population limits.
Disappearance before binding is diagnosed and skipped; any other construction or
attachment failure is fatal after closing partial subscriptions/control handles
and releasing private references; final-reference retirement detaches any already
successful bindings. No partially configured seat is granted to a service.
No keyboard is a supported empty default seat: diagnose it and let the consumer
block, keeping serial diagnostics and other services operational. Later physical
hotplug enumeration policy is outside M12d; terminal removal is supported now.

Extend the existing service-grant names with `default-seat`, resolved in init.
Each service selecting it gets a newly created independent subscription; retained
parent subscriptions carry CONSUME | DELEGATE, startup grants carry exactly
CONSUME. Reject other rights for this config name. Init neither synchronizes nor
reads these subscriptions. On respawn, close init's old subscription and create
a fresh UNSYNCHRONIZED one, preserving seat membership. Each consumer performs
SYNC before its first read, including every replacement instance.
M12d makes no security claim about old delegated handles; M17 adds mandatory
domain deactivation before replacement. Continue existing startup stage reporting.

Change the normal `/bin/keyboard` service to require the seat startup grant,
instead of enumerating/opening raw sources. Track source-specific keys and use
aggregate modifiers for cross-keyboard typing; retain layout, deferred newline
echo, editing, fallible line growth, loss diagnostics and cleanup. Keep the direct
source reader as an explicitly configured diagnostic/test program. Preserve both
C/Rust input APIs and add seat wrappers and syscall documentation together.

Advance `config/version.jsonc` to `Milestone 12d` with the runtime implementation;
package through M12c's existing snapshot/handoff and verify actual splash pixels.
This proposal alone leaves the accepted runtime and its version unchanged.

## Explicit M17 deferral: raw-input authority and revocation

Recommend deferring raw-open enforcement and authorization-domain deactivation,
as M12d explicitly permits. Current permissive paths include any ordinary process
opening `/devices/keyboardN` with READ (or CONTROL), retained raw device opens,
and kind-6 startup grants without distinct raw delegation permission. Seat
management is protected, but **M12d does not establish input isolation**.

By M17, add a bootstrap-delegated raw-input authority capability and an associated
authorization domain retained by every physical open, seat subscription and
descendant grant. Init owns domain management; ordinary clients receive neither
raw-input authority nor seat subscriptions. Opening a physical input class checks
raw authority as well as file rights, and binding checks that authority's binding
permission. Directory enumeration and ordinary non-input files remain unaffected.
Extend all applicable lookup/startup/transfer paths; no reopened name creates a
fresh domain or revives an inactive one. Existing kind-6 sharing retains domains.

Each consumer replacement receives a fresh domain. Deactivation permanently sets
the old domain inactive, discards unread input and wakes blocked calls. Read/SYNC
must prepare/pin user memory before taking the short domain gate, then recheck
and copy/commit bounded output under that gate. Larger output uses bounded steps
and explicit prefix semantics. Deactivation's inactive transition is ordered with
those commits; no delivery commit is permitted afterward. Bytes already delivered
cannot be erased. Do not use physical removal's weaker reservation rule here.

Grant acquisition retains the original domain and checks delegation; final child
publication must arbitrate with deactivation after grant preparation, including
all domains in a multi-grant spawn. Use a defined stable domain-ID lock order and
bounded commit admission, preserving parent state -> task park -> run queue
publication and avoiding sleeping under those locks. Revocation that wins denies
publication and rolls back the private child; publication that wins creates a
handle to the same subsequently inactive domain. Finalize and review that exact
protocol with M17 implementation, including interactions with future IPC transfer.

Before M17 protected startup, revoke all earlier permissive development authority;
changing future opens alone cannot protect existing handles. Execute raw-open
denial, diagnostic exceptions, retained/shared/delegated revocation, read/SYNC/
grant races and old/new compositor exclusion tests. This deadline is independent
of general ACLs, multi-user login or M18 application focus policy.

## Implementation and validation after separate authorization

The plan below is approved design guidance, not permission to execute it while
the founder's implementation hold remains in effect.

Implement coherent local increments: typed seat objects/rights and production
operations; source routing/transactions and focused kernel tests; init grants and
seat console plus both libraries; guest qualification/documentation/version.
No development push, integration merge or milestone tag.

Required focused tests include allocation-failure sweeps through create/bind/
subscribe/SYNC/spawn with exact post-quiescence frame/slab baselines; zero-memory
read/unbind/close/final retirement; invalid descriptors/ranges/types/rights; cancellation;
two-seat assignment races; concurrent report/bind/unbind/remove/retirement/SYNC;
independent loss; shared queue identity and reduced-rights spawn checks. Force
both race winners with production-boundary hooks, without blocking under locks.

Force the empty-reader/report race before registration, after linkage but before
the park trap, and after BLOCKED publication; verify no missed report or duplicate
runnable publication. Repeat for reservation-release and terminal notifications,
and cancellation before/after handshake preparation and commit admission. Observe
wait-queue removal, reservation release and quiescent task/queue lifetimes; the
interleaving argument above is a design proof, not executed test evidence.

For SYNC, force reports between capture/copy/commit and verify snapshot B followed
by exactly B+1 onward; force new loss while already OVERFLOWED and require
EAGAIN without position advancement. Cover membership/removal before commit,
terminal failure on both sides of commit, overlapping shared-handle READ/SYNC reservations,
failed copy/allocation/cancellation, old partially delivered reports, empty-seat
recovery and independent subscribers. Check committed positions and returned
prefixes as well as output bytes; tentative failed-SYNC output is not success.

Verify SUBSCRIBE initializes UNSYNCHRONIZED, init issues no read/SYNC for service
subscriptions, and grant publication preserves the current state, including
OVERFLOWED if pre-start reports have already caused loss. A child reading before
SYNC must get EOVERFLOW even with queued input. Exercise delayed child startup
with pre-start reports/overflow, then require the child's first successful SYNC
to establish its boundary with no replay of earlier typing. Respawn while the
old subscription has unread input/partial delivery and retain a diagnostic old
reference: the replacement must have independent initial state and queue, perform
its own SYNC and receive only its valid post-boundary suffix. Sharing an existing
subscription must continue to share state rather than implicitly initialize it.

For report admission, fill 50 of 64 slots with complete reports, then deliver a
20-record report: require zero appended records, unchanged old queue contents,
OVERFLOWED and no post-loss read commits. Exercise an overlapping read with a
prefix committed before loss, repeated failing reads, a later report that fits
without clearing loss, successful SYNC's exact discard/suffix boundary, and a
report from a second source overflowing during reserved SYNC (EAGAIN with no
position advancement). Test exact-fit admission and an independently progressing
subscriber as well; inspect records through the report terminator.

For BIND initialization, deliver and observe Shift down on A before opening its
binding handle, bind A while held, SYNC the seat, then type on B and check both
the aggregate event modifiers and framebuffer `A`. Verify A's initial source
sequence/key bitmap, no synthetic press/replay, and independence from the caller
queue's synchronization or unread contents. Force source reports/releases on
both sides of publication and removal before capture; require state-through-S
plus routing-after-S with no gap, duplicate typing or partially published binding.

On QEMU with one/four CPUs and two real virtio keyboards, init must discover and
bind both, and the consumer must read both source IDs through its startup grant.
Inject actual input, including cross-keyboard held modifiers; observe newline
editing/echo in framebuffer captures. Verify direct readers cannot steal events,
closing source handles preserves bindings, removal/unbind withdraws state, empty
seat blocking, cancellation wakeup and later fresh-seat delivery. Verify a
subscription keeps a seat delivering after the last control handle closes;
shared/delegated subscriptions retain that lifetime. Release the final subscription
and in-flight references and verify bindings detach, sources become assignable and
resources return exactly to baseline. Retained source diagnostic opens must not
keep the retired seat alive. A process with only
a known seat ID must fail to obtain access; CONSUME-only handles must fail manage,
subscribe and delegation; authorized shared grants must preserve one queue.
Host tools inject/observe, never manufacture guest event records.

Run rustfmt, configured Clippy, full image build, focused M11b/M11c affected
regressions, M12a grant/rollback regressions and M12c startup/version checks.
Select cases by actual changed boundaries; do not claim unexecuted suites.
Hardware remains unverified until the founder-approved M15 physical integration.

Debt audit: FS-001 is due before M13 acceptance, HANDLE-001 and ALLOC-002 before
M17 (or documented earlier measured triggers), FS-002 before M23. No execution
or new load measurement in this proposal demonstrates an earlier trigger.
DEVICE-001 and PAYLOAD-001 retain their recorded resolutions; ongoing syscall
reference/C/Rust maintenance applies. No debt is declared closed or weakened.
No build, test or guest demonstration has run for this documentation-only proposal.
