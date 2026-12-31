# M8c: Handle attachments to interprocess messages

Local implementation for independent review; acceptance and physical qualification
are separate. The implementation assignment adopts [the M8c design](M8c-DESIGN.md),
including the preexisting working-tree amendments to batch lifetime, export and
retirement. No spawn, directory delegation, revocation or move API is added.
The exact ABI and exhaustive errors are in [SYSCALLS.md](SYSCALLS.md).

## Integration and observable behavior

Calls 24–26 create an attachment-capable endpoint, send bytes with ordered
`{source_handle,rights}` pairs, and receive bytes with receiver-local handle values
and two result counts. Original calls/layouts remain supported. A call-17 queue
has zero attachment capacity; call 22 refuses an attached head with EMSGSIZE and
leaves it queued. Extended receive needs capacity for the actual message, permits
zero bytes/handles, and validates three disjoint resident writable output ranges.

The normal independent-process C workflow preserves its 100 named-object
transactions and sum 338350. A separate named service queue then accepts an
unpublished reply endpoint with SEND-only rights, an unpublished mutex with
acquire/release, and a semaphore with acquire-only rights. The service replies
through the delegated endpoint; observes the client's mutex ownership, waits for
unlock, then acquires it after the client closes its handle; and consumes permits
from the same semaphore before and after client close. Denied receive, release and
unlink operations verify reduced rights and absence of publication authority.
Each of the two workers completes this workflow. All computation and transport
run in ring 3 through production syscalls. The observer requires the ATTACH report.

## Grant preparation, identity and ownership

`threads::Batch` is a separately page-backed reference-counted control block.
Each send-funded entry owns a page, the exact `Shared<Object>`, a rights mask and
an optional RECEIVE grant. `Batch::export` prepares backing first, authorizes and
pins one source under its table lock, and acquires RECEIVE in that same critical
section. No endpoint condition is taken there. Concurrent close either removes
the source first, or leaves a separately authorized grant; explicit shutdown can
still reject acquisition. Earlier exports unwind outside the table lock. There
is no simultaneous snapshot guarantee across the whole source array.

Bindings are deliberately absent from exported entries: no directory or entry
reference, provenance or unlink authority crosses the message. A rightless entry
still retains the object. Supported objects are mutexes, semaphores and endpoints;
directories/completions fail explicitly. This same fallible preparation and batch
installation machinery can be reused for applicable M12 startup grants; M12 must
separately handle directories and runnable child publication.

A slot owns one batch reference after enqueue. Slot metadata is prebacked at
endpoint creation; batch/entry and traversal backing is acquired by send before
tail reservation. The slot and continuation retain independent control-block
references throughout receive. Table linkage retains another reference. These
references keep the publication word alive without duplicating entry grants.
A speculative head observation can temporarily retain a control-block reference
while acquiring GRAPH; it does not acquire new grants.

The existing atomic endpoint authority word counts both installed and in-transit
RECEIVE. Queued -> pending -> installed transitions change no grant count. Closing
or discarding the final RECEIVE terminally closes the endpoint and wakes waiters;
explicit shutdown remains terminal and accepted messages remain drainable.

## Transactional table installation

The process table retains its ordinary-entry list and adds a list of complete
batch records. `State::find` is the common gateway for lookup, export, unlink
binding lookup and close. It checks each batch state with acquire ordering before
accessing entries; PENDING batches confer no authority, even if their IDs have
already been copied to user memory.

The batch's table links and graph links have independent lock owners; entry
metadata belongs to receive until publication and to the table afterward.
Shared phases use raw field projections, never a borrow of the entire
`BatchData`, because a neighboring table operation may update links while
receive copies output or detaches graph membership. Output copying snapshots
the receiver-owned first ID/count without retaining a whole-structure borrow.

Receive holds the VM guard, observes/pins its head batch, acquires GRAPH only for
an attached head, then revalidates the same batch before reservation. The pin
prevents allocator ABA. A changed head retries before reservation. Empty/reserved
receives release all guards and observation pins before FIFO parking. Byte-only
heads bypass GRAPH, including when using extended receive.

After reserving the head, receive validates complete declared output ranges. It
reserves contiguous IDs with checked arithmetic under one short table lock, then
initializes entry IDs preemptibly. Failed reservations consume no ID range;
reserved IDs from subsequent transaction failures are never reused. The signed
success-return identity limit is preserved. Table linkage and rollback detach use
constant pointer updates; neither walks the attachment array with IRQs masked.

The writer links PENDING, copies payload, handles and result counts, then makes
its final cancellation decision under the endpoint condition. On success it
detaches the graph record and slot batch pointer, updates dequeue metadata and
release-stores COMMITTED. This store is the delivery linearization point. No
fallible copy or cancellation rollback follows. Table and endpoint locks never
nest. The graph guard prevents observers of the temporarily changing retention
edge; the endpoint condition protects queue publication and reuse.

After COMMITTED the receive continuation never accesses entry contents. Another
thread may close every entry and remove table membership before it resumes. Only
control-block reference release and queue/VM bookkeeping remain. Individual close
serializes entry lookup/detach and grant detach under the table lock, then drops
backing/references and performs endpoint wakeups outside it. The final close also
detaches table membership in constant time. The block's now-unused tail can be
stale after individual closes; only the remaining head list is reclaimed.

On precommit failure the slot remains queued, pending table membership is
unlinked, and QUEUED is restored before GRAPH is released. The slot/continuation
keep all entries/grants alive. Partial copied output grants nothing. Retry gets
fresh IDs. Mapping stability makes output stores infallible after prevalidation;
cancellation can still interrupt copy progress, and is checked again at commit.
Process termination preserves kernel continuations until they unwind; final
process destruction occurs only after all members are quiescent and closes
remaining committed batches preemptibly.

## Retention graph and iterative destruction

Every queued endpoint entry creates a source-queue -> attached-endpoint retention
edge, regardless of rights. GRAPH is a dedicated preemptible sleeping lock;
ordinary byte queues and synchronization operations do not acquire it. Traversal
is cancellation-aware and uses fallible page lists for its work/visited set,
without a fixed population/depth ceiling. Self, mutual and indirect cycles return
ELOOP before tail reservation. Concurrent sends check and commit against one
serialized graph version. No traversal/allocation occurs while a slot is reserved.

Endpoints embed non-owning graph-list heads; batches embed non-owning graph links.
A queued slot retains its batch and entries retain targets. There is no owning
global graph registry or source-queue back-reference. Traversal starts with a
pinned endpoint and follows entries protected by GRAPH. Mutex ownership uses a raw
Task pointer protected by its condition/ownership protocol; the task retains the
mutex, not vice versa. It introduces no owning return edge through a process.
Directory publications retain objects, but stripping bindings and excluding
directory attachments prevents a return path through them. Qualification includes
a directory publishing the destination itself, then drops every external handle
without unlink to expose an accidental copied-binding cycle.

`Shared::new_retiring` provides a final-release hook specifically used by
attachment-capable endpoints. The hook takes exclusive zero-reference storage
and appends it to the global intrusive RETIRED worklist using embedded links. The
allocation is never cloned or resurrected. Zero-capacity endpoints retain direct
destruction, since their queues cannot own attachments or outgoing graph edges.

`attachments::drain` pops exclusive storage, obtains the uncancellable cleanup
graph guard, detaches outgoing records, releases GRAPH and destroys slots/entries.
New zero-reference endpoints are appended to the worklist, never recursively
freed. The queue allocation remains live until graph detach. There can be no
incoming queued edge to a zero-reference endpoint, because that edge would retain
it. The worklist owns retired allocations, not live endpoint references.

Syscall dispatch drains after syscall-local guards/storage unwind and before its
cancellation safe point. The reaper drains after task/process destruction and
before decrementing REAP_PENDING. Cleanup lock acquisition must complete even for
a cancelled caller. Final release while GRAPH is held only queues work; it never
recursively acquires GRAPH. Global retirement ownership survives cancellation,
requires no allocation, and cannot be stranded on a discarded stack. Constructor
rollback before sharing has no graph records and can destroy private storage
directly. Internal qualification callers explicitly drain at equivalent safe
boundaries.

## Bounds, failure and limitations

Capacity is application-configured, checked against addressable backing, and
ultimately limited by available frames. Installation allocates one page per entry
and a page per control block; this deliberately reuses the page-backed handle
model rather than adding a heap. Graph scratch uses 510 endpoint pointers per
page. Those are storage-layout sizes, not resource population limits. Table
lookups remain linear, and graph visited-set membership uses linear search;
large graphs can therefore require quadratic work, but run preemptibly. No new
performance guarantee is claimed.

Creation/send exhaustion rolls back all storage, references and grants. Full,
closed, capacity, rights and cycle failures publish no message. Receive does not
allocate; identity exhaustion preserves the message. Unknown layouts/flags and
unsupported types have explicit errors. Existing byte-only behavior and
synchronization contracts remain intact. There is no tracing collector: queued
retention cycles are deliberately rejected, as specified by the design.

DOC-001's stale rights-reduction overview is corrected for independent review;
no debt closure is claimed. PAYLOAD-001's standing obligation is met by the living
reference, both C/Rust layouts/wrappers and real guest callers. Other recorded debt
was already independently resolved and supplies no new M8c blocker. Bootstrap
payload loading, startup directory grants and known earlier hardware limitations
remain existing scaffolding. Physical validation is unverified; prior exceptions
do not automatically authorize M8c acceptance.

Run `just qualify-m8c` for the 1/4-CPU 128-MiB guest checks, including inherited
VM, reaper, OOM, threads, IPC and synchronization regressions. Qualification covers
allocation failure at every measured constructor/send preparation site, exact
identity across name replacement, duplicate/reduced/rightless grants, unbound
exports, insufficient output retry, pending-table invisibility, fresh-ID rollback,
zero-frame receive and cleanup, sender/receiver death, source-close export race,
postcommit close and slot reuse, identity exhaustion, concurrent cycle rejection,
cancelled graph-owner retirement and a depth-384 chain. C and Rust execute the
new ABI. Evidence and actual final results are recorded in the handoff; this
contract document alone is not evidence of execution.

Independent review found and requested correction of two implementation defects:
the documented syscall drain was missing from dispatch, and whole-`BatchData`
borrows overlapped fields owned by independent locks. The corrections add the
drain after syscall-local resources unwind, before cancellation, and use the
field ownership rule above. A resident ring-3 regression repeatedly creates and
closes queues with exact frame recovery, then destroys a carrier containing the
last queued RECEIVE grant and observes EPIPE through a surviving SEND handle.
Observation hooks do not drain storage; the check occurs before process exit.
Another controlled receive pauses inside output copy while its table neighbors
are removed/inserted, then completes with zero free frames.

These are implementation-only corrections: calls 24–26 and close retain their
registers, layouts, documented errors and rights contracts. The living syscall
reference and C/Rust wrappers need no ABI edits; their existing lifetime and
cleanup contract is what the corrected production boundary now implements.
