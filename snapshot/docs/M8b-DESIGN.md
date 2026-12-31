# M8b design proposal: interprocess mutexes and semaphores

Status: implementation requested by the founder after accepted M8a. Part two of
the founder-requested M8 split. See [the index](M8-DESIGN.md),
[M8a contracts](M8a-DESIGN.md) and [M8b implementation](M8b-IMPLEMENTATION.md).
Independent acceptance and physical preservation remain pending.

## Scope and integration

Extend M8a's typed publish/open operations to existing mutexes and semaphores,
including expected-type checks, immutable export ceilings and reduced-right opens.
Do not create another directory or synchronization API. Preserve calls 0–16 and
M8a's endpoint ABI. Anonymous creation and same-process use remain supported.
No shared-memory API, message attachments or spawn syscall is added here.

## Shared mutexes and semaphores

M8b removes the M6/M7 process-local restriction. A mutex or semaphore created with
the existing ABI may be published and opened by another process, yielding a local
handle to the same kernel object. Threads within a process already share the
handle table. Opening never copies the mutex state or semaphore count. Callers
use the existing mutex lock/try-lock/unlock and semaphore acquire/release wrappers
with the returned handles. Named and anonymous objects use the same implementation.

Move mutex state, semaphore counts, wait queues and direct-grant bookkeeping
under per-object condition locks. Retain non-recursive mutex semantics, FIFO
direct handoff, maximum-count overflow errors, allocation-free acquire/release,
and acquire/release memory ordering. A semaphore release may satisfy a waiter
from any authorized process; test that waiter's cancellation state independently
of the releasing process. Cancelling one process must not suppress grants to its
live peers, lose permits or abandon a mutex owned by another process.

Mutex ownership is a stable thread identity across the system, not a process-local
handle number. Ownership pins the object even if the owner closes its handle.
Protect each thread's intrusive owned-mutex list with a separate short ownership
lock. Separate list-link protection from the object's condition-state protection;
do not traverse another mutex's mutable condition fields under the wrong lock.
Acquisition, release and direct handoff take the mutex condition lock before the
relevant thread ownership lock. Never hold two ownership locks simultaneously.
For handoff, detach from the old owner's list, release its ownership lock, then
take the candidate new owner's ownership and park locks while retaining the
object lock. Recheck grant eligibility under the park lock before attaching;
commit the new owner identity, intrusive list link and direct-grant state before
releasing either thread lock. The ownership-transfer linearization point is this
commit under the new owner's park lock, with ownership already discoverable in
its list. Detaching the old owner alone does not establish a new owner. Skip an
ineligible candidate without granting ownership and continue FIFO selection.

Reaping selects and pins one owned object under the dying thread's ownership
lock, releases that lock, then acquires the object lock and revalidates ownership
before detaching it under the ownership lock. It never holds an ownership lock
while acquiring an object lock. Before starting its final owned-mutex drain,
retirement permanently closes ownership admission under the dying thread's park
lock, then releases that lock before inspecting the owned-mutex list. Complete
abandonment before publishing thread completion. Owner thread/process death
terminally abandons each mutex it still
owns, waking waiters in all processes with the existing owner-death error.
Semaphores have no owner and death does not restore consumed permits.

A name holds an object reference. Unlink and session teardown remove discovery
without revoking existing handles, mutex ownership, counts or pinned waits.
Publisher death alone does not abandon a mutex owned by a surviving peer or reset
a semaphore. An abandoned mutex stays abandoned even if opened by name again;
service recovery requires a newly created object and explicit republication.
Closing the last handle does not revoke a pinned mutex/semaphore wait. As in M6/M7,
applications must retain an authorized peer able to unlock/release or terminate
the waiting process. Only endpoints have last-RECEIVE-handle shutdown semantics.

This does not add shared-memory mappings. Cross-process synchronization is usable
for service admission, resource tokens and message workflow coordination now;
future shared memory uses these same objects and memory-ordering guarantees.

## Locking and cancellation

The process lock continues to protect handle tables and membership; completion
objects may retain their existing process-local lock. Shared mutex and semaphore
state uses per-object locks. Audit all ObjectData access and qualification hooks
for the right synchronization domain. Grant bits belong to their condition lock,
not to the releasing process's lock.

Lock ordering is object condition -> thread ownership -> thread park when all
are needed. Never acquire two ownership locks or two condition locks together.
No object lock nests with a process table/member lock, VM lock or run queue.
M8a's receive-only VM guard -> endpoint lock exception is unchanged.
Termination takes membership then park locks and no object or ownership lock.
Serialize each thread's cancellation request and eligibility for a direct grant
under its park lock; a process-wide atomic test alone cannot replace M6/M7's
former process-lock interlock. Cancellation winning before grant skips the waiter
without transferring ownership or consuming a permit. A prior grant retains the
existing owner-abandonment/consumed-permit cleanup semantics.

Explicit retirement invariant: a thread cannot become the owner of a mutex after
its retirement has crossed the point beyond which its owned-mutex list will no
longer be examined. Enforce the stronger rule that ownership admission closes
before the final drain begins. The permanent admission-closed state is protected
by the same park lock as cancellation and grant eligibility. All ownership paths,
including uncontended lock/try-lock and direct handoff, check this state and
cancellation under that lock, and hold it through the ownership/list commit
described above. Retirement must close admission even when no cancellation
request preceded it; later park-state transitions cannot reopen admission.

If the grant wins the park-lock interlock, its list link is visible before
retirement can close admission, so the final drain must examine that ownership
(unless an intervening release removes it). If cancellation or retirement wins,
the grant cannot establish ownership. An empty final drain is conclusive only
after admission has closed. Neither retaining the mutex condition lock nor
hoping that reaping encounters an in-flight handoff satisfies this protocol.
Retirement never holds the park lock while acquiring an ownership or condition
lock; it closes admission, releases the park lock, then drains in the order above.

Reuse intrinsic waits and Parking/Blocked/Woken publication. Each suspended call
pins its object and removes its wait link before releasing that pin. Publication
tokens are claimed once and consumed outside condition locks with interrupts
masked. Process cancellation must wake its own members without cancelling peers
waiting on the same object. Reaping and bulk abandonment remain preemptible;
no global kernel execution lock is introduced.

## ABI and documentation

Publish/open gain supported mutex/semaphore type values and their existing rights.
Preserve existing acquisition/release layouts and error meanings, including stale
or wrong-type handles, denied rights, self-lock, nonowner unlock, busy, overflow,
owner death and cancellation. Document cross-process behavior, naming, rights,
ownership and cancellation in the living syscall reference and both C/Rust
libraries in the same implementation. Update M6/M7 implementation documentation
to identify their superseded process-local restriction without rewriting history.

## Demonstration and qualification

Independent ring-3 processes open a named semaphore controlling service admission
and a named mutex serializing a coordinator-backed resource transaction. Verify
transaction identity/results through M8a messages; kernel or host code must not
perform application coordination. No shared user mapping is assumed.

On 1/4 CPUs, exercise cross-process FIFO contention, peer release, count overflow,
wrong type/rights, stale handles, close/unlink while waiting or owning, publisher
exit with surviving owners, and owner death observed by another process. Opening
an abandoned mutex must still report owner death. Cancel one process while live
peers remain queued on the same mutex and semaphore; peers must progress with
correct ownership/counts. Force cancellation before/after grants, inside Parking,
and during owner-list handoff and retirement. Verify exactly-once runnable
publication and no stale Task references. Operate acquire/release and teardown at
zero free frames; inject new allocation failures and check exact frame recovery.

Force both orderings of the grant/retirement park-lock interlock, including a
handoff paused after old-owner detachment and before new-owner attachment. When
retirement wins, verify that even an empty completed drain cannot be followed by
a grant to that thread. When grant wins, verify that retirement observes and
abandons the committed ownership before publishing completion. Cover retirement
without a prior cancellation request and uncontended lock/try-lock admission as
well as queued handoff; assert that no completed thread owns a mutex or retains
an owned-mutex list link.

Retain same-process mutex/semaphore tests and targeted M8a, VM, OOM, reaper,
commitment and SMP regressions. Run formatting, configured Clippy variants,
relevant host tests, full build and the real guest demonstration before handoff.
Physical preservation needs an actual ThinkPad test or an explicit exception for
this milestone. BOOT-001, VM-001, FB-001 and PAYLOAD-001 remain independently
resolved; preserve their relevant regressions and ongoing syscall obligations.
The M6/M7 sharing boundary must be resolved here before exporting these types.
The implementation evidence records executed builds/guest runs separately; no
physical hardware validation is claimed.
