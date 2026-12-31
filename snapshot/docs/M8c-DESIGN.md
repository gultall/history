# M8c design proposal: message handle attachments

Status: implementation assigned after independent acceptance of M8b. Part three
of the founder-requested M8 split. The local implementation follows this design,
including its preexisting export, batch-lifetime and retirement amendments. See
[the index](M8-DESIGN.md) and [implementation contracts](M8c-IMPLEMENTATION.md).
Independent review, acceptance and physical qualification remain separate.

## Scope and authority

Extend messages with ordered handle attachments alongside their opaque bytes.
Each attachment specifies a sender-local handle and requested rights. Sending
copies authority: the sender retains its handle, and the queued message retains
the exact object with equal or reduced rights. No move semantics or revocation
API is added. Copying integer handle values in payload bytes still grants nothing.

Attachments export object identity, validated rights and the corresponding
lifecycle grant only. They never copy a source handle's publication `Binding`,
directory/entry pins, provenance or unlink authority. Every received handle is
unbound, including one exported from a named open or publication cleanup handle.
This preserves M8a's raw-installation contract: object rights do not imply unlink
authority. A rightless attachment remains rightless and still retains its object.

Support endpoint, mutex and semaphore attachments. Directory and thread completion
attachments are unsupported in this initial design and fail explicitly. Directory
authority can still be provisioned at bootstrap and granted by M12 spawn; directory
delegation through messages requires a later extension accounting for directory
publication edges in the reference graph. Directory publication remains the
rendezvous mechanism for otherwise unconnected processes.

Validate and pin each source handle under the sender's table synchronization before
enqueue. For requested endpoint RECEIVE rights, acquire the additional receive
grant in that same critical section, before a concurrent close can detach the
source grant. An object pin alone is insufficient. This uses the existing atomic
authority transition without acquiring an endpoint lock. Explicit shutdown may
still win that transition and return EPIPE. Close racing export either wins first
and fails that attachment or leaves an authorized pinned reference and grant.
Prepare storage first, process attachments in separate short critical sections,
and unwind earlier exports outside the table lock on any later failure; the batch
does not require a simultaneous snapshot of all sender handles.
Rights are captured at send time; later close,
unlink, republication or sender death cannot redirect or revoke accepted grants.
All attachments and bytes enqueue together or none do. Endpoint lifecycle checks
still apply: no new RECEIVE authority may resurrect a terminally closed endpoint.

M12 remains responsible for spawn with startup grants. Expose internal fallible
grant preparation, rights validation and transactional installation primitives
which M12 can reuse; do not implement process creation in M8c.

## Capacity, backing and queued authority

Extend endpoint creation with a configured maximum attachment count per message;
zero preserves byte-only operation. Preserve the existing creation/send/receive
ABI and introduce explicitly versioned extensions or new calls, rejecting unknown
layouts. Old receive on a message with attachments returns a capacity error and
leaves it queued rather than silently discarding authority.

Capacity derives from checked configured bounds and available resources, not a
global handle/message table limit. Preback slot attachment metadata at creation.
Before tail reservation, send allocates the batch control block and handle-entry
backing needed for all attachments, pins the source objects and prepares
rights/lifecycle grants.
Accepted messages own that backing, so receive need not allocate handle entries.
Failed preparation unwinds every allocation/reference/grant; full, closed or
cycle-rejected sends publish neither payload nor attachments.

Queued RECEIVE rights are live receive authority, although not installed in a
process table. Extend M8a's last-receiver rule to count installed and in-transit
RECEIVE grants. Transfer between sender preparation, queued message and receiver
table must neither momentarily reach zero nor double-count authority. Discarding
the last in-transit RECEIVE grant triggers terminal shutdown just as closing the
last installed grant does. Transient object pins without RECEIVE rights do not
keep an endpoint open. Shutdown remains terminal and allows existing queued
messages to drain; their grants remain owned until delivered or discarded.

## Transactional receive without allocation

Receive supplies separate resident writable buffers for bytes and returned
child-local handle values, with explicit capacities. Return actual byte and handle
counts through a fixed-width result descriptor validated before delivery. The
payload, handle-value array and result descriptor must be disjoint writable
ranges, or the call fails without consumption. No fallible output copy follows
commit. Insufficient capacity leaves the entire message queued.

Acquire the receiver's VM guard and any sleeping graph transaction guard before
head reservation. Validate resident permissions for all output ranges and use
the M8a copy progress/rollback rules. Reserve sufficient fresh receiver-local IDs
before irreversible delivery; ID exhaustion returns an error without consuming
the message. IDs burned by a failed transaction are never reused. Entries use
send-time backing, so receiving at zero free frames remains possible.

### Batch representation and publication

Each nonempty attachment message owns a separately allocated, reference-counted
batch control block, never a control word embedded in a reusable queue slot or
syscall stack. It contains an atomic publication state, entry-list head/tail,
entry count, reserved receiver-ID range, and intrusive table/graph list links.
Its send-funded entries each own exactly one object reference and any RECEIVE
grant. Slot metadata only points to this block. No new grant is acquired, released
or duplicated when the block changes from queued to installed ownership.

The receiver table supports batch records as well as ordinary handles. Reserve
the complete contiguous ID range with checked arithmetic in one short table
critical section; overflow installs nothing. Initialize IDs and entry links
preemptibly while the batch is private. Link a complete pending batch as one
table record, using constant-size metadata updates under the table lock. A
doubly linked batch record permits constant-size rollback detach. No IRQ-masked
operation walks the attachment array to install or remove the pending batch.
The existing ordinary-handle representation need not be converted wholesale.

The states are QUEUED -> PENDING -> COMMITTED on success, or PENDING -> QUEUED
after rollback. QUEUED batches have no table membership. PENDING batches are
linked but invisible: every handle consumer, including export, binding lookup
and close, must check the batch state with acquire ordering under the table lock
before reading an entry. Only COMMITTED entries can confer authority. The
receiver's reserved continuation is the sole publication/rollback writer.

Copy bytes, handle values and result counts while mappings remain stable; partial
output on error confers no authority. With the graph guard held, detach the
message's graph record before commit; the guard excludes graph observers until
commit or restoration. Under the endpoint lock, perform the final cancellation
check and update dequeue metadata, then release-store COMMITTED. That store is
the delivery linearization point. Queue observers cannot see the preceding
dequeue changes until the endpoint lock is released; table observers can see
the entire initialized batch immediately at the store. No fallible operation or
cancellation rollback follows it. No process-table lock nests with the endpoint
lock. A zero-attachment message retains the ordinary byte-delivery commit path.

### Batch lifetime and concurrent close

The slot holds a batch reference until commit/rollback finalization. The receive
continuation holds a separate reference through its last access. Table membership
holds another reference from pending linkage until rollback detach or removal of
the last installed entry. These references keep the publication word alive even
if another thread closes every delivered handle before receive returns. The
control block owns entries; its reference count does not duplicate their grants.
Table records have no owning back-reference to their process or queue.

While PENDING, only the receive continuation accesses entry contents; table
readers skip the batch after observing PENDING. After publication, entry lookup,
pinning, close and list mutation are serialized by the process table lock.
Lookup obtains its object pin (and any new export grant) before unlocking; no unpinned entry pointer
escapes. Close detaches an entry and its receive authority under the table lock,
then performs wakeups and destroys detached storage/references outside the lock.
The last close also unlinks the table record and releases its batch reference
outside the lock. Atomic publication does not prevent subsequent individual
closes: separate lookups may observe those later closes, but never a partially
published batch. The receive continuation must not
read or mutate entries after publishing COMMITTED: they may already be freed.
It only finishes queue bookkeeping and releases its control-block references.
Likewise the slot must not dereference entries after publication and becomes
reusable only once its batch pointer and graph membership are detached.

On precommit failure, unlink the pending table record under the table lock before
resetting its IDs/state or restoring graph membership. No reader retains a
pending entry pointer or observes pending IDs as usable handles. The slot and
continuation references preserve the batch and all grants throughout rollback.
Restore QUEUED and COPYING -> COMMITTED (the queue slot state), then release the
reservation. A retry uses fresh IDs; burned IDs are never reused. Reusing the
control block is safe only after its old table membership has been detached.

Termination preserves the reserved continuation and its process reference and
defers final handle-table destruction until all member continuations are
quiescent. Cancellation observed before the publication check rolls back;
cancellation racing after that check may lose to commit and never redelivers.
Process teardown closes committed entries normally. Reclamation walks entries
preemptibly outside table/endpoint locks. These rules, including the prohibition
on postpublication entry access, are implementation invariants, not decisions
deferred to implementation review.

## Reference-cycle prevention

Plain reference counting is insufficient: queued endpoint handles can retain
their own queue, or two queues can retain one another. Reject retention cycles
explicitly instead of adding a tracing collector in this milestone.

Model each queued endpoint attachment as a directed retention edge from its
destination queue to the attached endpoint, regardless of granted rights.
Mutexes and semaphores have no owning edges back to queues; attachment exports
strip publication bindings, and directories cannot be attached or published,
so their existing directory-to-object references do
not create a return path. Audit ownership bookkeeping to ensure no hidden strong
edge through owner Tasks/processes invalidates this model.

Before accepting a message, reject self-attachment and any edge whose target can
already reach the destination queue. Check the entire attachment batch against
one consistent graph version. Return a documented cycle error without enqueuing
anything. Thus self-retention and indirect cycles are unsupported observable
cases, not resource leaks. Bidirectional application communication remains valid:
process-held endpoint handles do not themselves form queue-to-queue edges.

Serialize graph inspection/mutation with a dedicated preemptible sleeping graph
transaction lock. This serializes reference-graph mutations, not ordinary kernel
execution, mutex operations or byte-only queues. Reachability traversal is
fallible, dynamically sized, cancellation-aware and runs before tail reservation
with no IRQ-safe lock held. Prepare traversal storage before reservation; no
graph traversal or allocation occurs while a slot is reserved. A suspended
transaction owner must resume through ordinary cancellation-safe cleanup.

Graph guard acquisition precedes endpoint reservation and never occurs under an
endpoint lock. For attached receive the order is VM guard -> graph guard -> short
endpoint lock. Send obtains its graph guard after all user copies/staging work.
Graph mutations, enqueue/dequeue and queue discard maintain matching graph edges
and object references. Do not recursively acquire the graph guard during object
destruction: detach edges under it, then release references through preemptible
deferred cleanup outside it. Graph traversal uses stable graph metadata rather
than nested endpoint locks.

### Graph ownership and final destruction

Each endpoint embeds its graph node and a list of outgoing message-batch records.
Each queued batch provides its own intrusive graph record; traversal follows its
endpoint entries, including duplicates, without allocating persistent edge nodes.
The graph list is non-owning: queue ownership retains the batch, and each entry's
ordinary object reference retains its target endpoint. There is no owning global
node registry and no edge back to the source queue. The graph guard protects list
membership and traversal; a traversal begins from an owned endpoint pin and every
subsequent target remains retained by the protected queued entry. Mutations and
entry destruction cannot invalidate those paths while that guard is held.
Enqueue links one fully prepared graph record; dequeue/discard unlinks one record,
with bounded pointer updates. Pending receive entries keep their grants and
references unchanged until commit or rollback. Graph traversal cannot observe
the temporarily detached record during the guarded receive transaction.

Final endpoint reference release must use a retirement hook rather than directly
running the current recursive `Shared` destructor through queued attachments.
At zero references, the endpoint allocation becomes exclusively owned retirement
storage; it cannot be cloned or resurrected. An intrusive worklist link embedded
in that allocation transfers it to a cleanup context without allocation. The
worklist owns retired allocations, not live reference-counted endpoint pins.
There can be no incoming queued edge to a zero-reference endpoint, since such an
edge would retain it. The retired node nevertheless remains allocated until its
outgoing graph records have been detached under the graph guard.

Drain retirement iteratively in preemptible context: acquire the graph guard,
detach outgoing records, release the guard, then release message entries/grants
and backing. Any endpoint reaching zero during that release is appended to the
same worklist, never destroyed recursively. Free the retired endpoint only after
its queue and graph links are gone. Final release while a graph transaction is
active only queues retirement; drain after releasing that guard and all IRQ-safe
locks and reservations. Ordinary close, preparation rollback and process teardown
use the same retirement path. Cleanup is mandatory even for cancelled callers:
the preserved continuation drains or transfers ownership to the reaper before
retiring. No worklist or detached batch may be left on a discarded stack.

Byte-only messages need not acquire the graph guard. An extended receive may
inspect the current head before acquiring it, but must revalidate that same head
when claiming COPYING; a changed message requires retry before reservation.
Graph lock wait and reachability work must not occur while holding a process
table lock, an IRQ-safe guard or a reserved slot. Release both graph and VM guards
before parking for an empty queue or another receiver's reservation; retry head
inspection and guard acquisition after waking. No transaction waits for another
continuation's queue progress while retaining the graph guard.

The resulting queue-retention graph is acyclic. With external handles, names and
in-flight calls gone, ordinary reference release can reclaim all remaining queues
and messages. Cascading destruction must be iterative/preemptible and require no
allocation; adversarial graph depth cannot overflow the kernel stack. Explicit
shutdown does not silently discard accepted messages; final destruction and
session unlink cleanup release undelivered grants according to these rules.

## Demonstration, errors and qualification

A client creates an unpublished reply endpoint and attaches a SEND-only handle
to a request sent to a named service. The server receives a local handle and
replies through it. Also pass a mutex and semaphore between independent ring-3
processes and verify shared behavior without publishing those objects. Sender
close after enqueue must leave accepted attachments usable by the receiver.

Specify per-call errors for invalid descriptors/copies, capacity, stale/wrong-type
source handles, denied or amplified rights, unsupported types, closed endpoints,
cycle rejection, cancellation, memory exhaustion and identity exhaustion. Update
the living syscall reference and both C/Rust libraries with layouts, register and
memory outputs, rights, cleanup and unsafe obligations in the same change.
Resolve DOC-001's stale rights-reduction overview as part of that documentation
update, before exposing the new syscall contract.

On 1/4 CPUs, verify exact object identity after name replacement, reduced rights,
multiple and duplicate attachments, zero attachments/bytes, FIFO, sender death,
receiver death, close/unlink/shutdown races and queued last-RECEIVE authority.
Exercise insufficient output capacity, invalid/reserved demand buffers, partial
copies and cancellation on both sides of batch commit; failed delivery must
install no handles and permit whole-message retry. Race other threads' lookups
and closes against pending and committed batches. Inject every preparation
failure and ID exhaustion; check exact frame/grant/reference baselines.

Specifically pause after source lookup and race last-RECEIVE close: successful
export must already own its grant, while close winning lookup must fail export.
Export named handles with unlink authority and verify received handles cannot
unlink and retain no directory binding. Include a directory publishing the
destination queue to exercise the otherwise-hidden binding retention cycle.

Pause after pending table linkage and before the release-store; guessed/copied
IDs must be unusable through every handle consumer. Pause immediately after the
store and close all delivered entries from another thread before receive resumes;
verify no stale entry access, double grant release or control-block reclamation.
Exercise partial close followed by export of surviving entries, last close racing
lookup, rollback followed by fresh-ID retry, immediate slot reuse, and receiver
termination on both sides of publication. Check the batch control-block and table
membership baselines as well as frames and grants, including zero-frame retries.

Reject self, mutual and longer queue cycles, including concurrent sends that
would form a cycle only together. Permit acyclic graphs and test reclamation of
long chains at zero free frames without recursive stack growth. Verify graph
guard contention occurs before reservation and cancelled graph owners release
it. Receive attached messages at zero free frames with no allocation, then close
the handles and reclaim queues. Exercise final endpoint release during an active
graph transaction, cancellation with retirement work pending, and traversal
racing final close; verify deferred nodes remain allocated until graph detach and
all retirement work completes without recursive destruction. Retain M8a/M8b and
affected VM/reaper/OOM/SMP
regressions, formatting, configured Clippy variants, full build and a real guest
demonstration. Hardware qualification requires a milestone-specific physical run
or explicit exception. Implementation test results are recorded in the M8c handoff;
existing resolved debt and continuing syscall-wrapper obligations remain intact.
