# M6: Mutexes — approved design

Status: **founder approved for implementation**, 2026-11-08. The founder explicitly
approved the current design, including the cancellation and VM-safety refinements,
in response to the implementation session’s design approval request. This is
architecture approval, not milestone acceptance or hardware qualification.

Accepted base: `ba8ef623113fd08c5291fb5e27aa2157d73545cb`, the fetched
`origin/master` and peeled annotated `milestone_05`, verified 2026-11-08.
Local branch: `milestone_06_dev`. The accepted M5 review remains unchanged.

## Decisions requested

Approve minimal same-process thread creation, exit and join as prerequisites of
the required userspace-thread demonstration. Introduce anonymous rights-bearing
mutex and thread handles under approved F2. Keep named objects for M8.
Separate thread exit from the existing process exit call, and retain process-wide
termination for invalid access and demand-fault OOM. Adopt the terminal abandoned
mutex policy below rather than silently transferring potentially inconsistent
protected data to another owner.

Approve replacing the sole-continuation VM proof with a per-process sleeping VM
lock, synchronized root activation and acknowledged SMP TLB invalidation before
frame reuse. These are necessary cross-subsystem changes: putting a mutex around
the current task-owned Space does not make shared execution safe. In particular,
all existing tasks use the same kernel-stack virtual address inside their private
root, which cannot serve concurrently executing threads in a shared root.

## Thread and process lifetime

A process owns its Space, handle table and thread membership. Each thread owns
its guarded kernel stack, saved architectural state and scheduler/wait links.
Use fallibly allocated reference storage; do not use an allocator that aborts on
OOM. References held by running, runnable and waiting threads pin the process.
Thread handles retain completion state without keeping a completed thread's
kernel stack alive. Avoid process/thread/handle reference cycles.

Thread creation takes a versioned descriptor with size, flags, entry address,
argument and requested user-stack size. Kernel-managed user stacks occupy reserved
regions with guards; callers cannot release a live stack through the VM ABI.
Use distinct guarded kernel-stack virtual slots per thread, accessible during
scheduler/root transitions. Stack sizes and address arithmetic are checked;
available memory and virtual address space bound populations, not a fixed array.
Validate executable entry and initialize the supported FPU/SIMD state as for M0.

Construct privately and acquire all resources, including the output handle,
before runnable publication. Failure releases partial resources and publishes
no thread. Return the new handle as the syscall result to avoid a fallible user
copy after publication. Define a userspace entry trampoline that invokes thread
exit when the application entry returns.

Thread exit records status and releases ownership only after switching to the
permanent scheduler stack and kernel root. Join blocks until that quiescent
completion, returning status; it does not consume the handle. Multiple joiners
may observe completion; joining oneself returns a deadlock error. Closing a
thread handle detaches observation, without terminating its thread. The last
exiting thread ends the process. Existing exit remains process exit, requests
sibling cancellation and prevents new thread publication. Fault/OOM termination
uses that same process teardown path. Remote running siblings must acknowledge
quiescence before shared memory can be reclaimed. Unrelated processes continue.

Process termination first marks the process terminating, serialized with thread
publication, and requests cancellation of its members. Cancellation requests are
distinct from retirement: existing kernel continuations remain schedulable to
complete cleanup. Notify remote running siblings by IPI and wake blocked siblings
through their wait protocol. An IPI must not discard an interrupted kernel
continuation. Check termination before returning to userspace from syscalls,
faults and interrupts; once observed, do not return to userspace. This introduces
no general userspace thread-cancellation API.

Act on cancellation only at explicit kernel safe points. A thread holding an
internal lock, transaction resources or in-flight access pins must complete or
roll back its operation, finish required invalidation acknowledgements and
release those resources through ordinary control flow before retirement. Do not
rely on asynchronous stack unwinding or another thread forcibly unlocking an
internal lock. Long transactions remain preemptible and may check cancellation
at explicit rollback-safe boundaries. Termination latency includes necessary
cleanup; termination must not prevent the scheduling or IPI progress it needs.

Publish thread completion only after internal cleanup, application-mutex
abandonment and the switch to the permanent scheduler stack and kernel root.
Pending wait/publication references must remain valid until resolved; completion
does not permit reclaiming resources still pinned by another operation. Final
process reclamation additionally waits for all members and remote execution and
memory-access references to become quiescent.

## Anonymous mutex and handle contract

Add native ABI calls for thread create/exit/join, mutex create/lock/try-lock/unlock,
and handle close; leave calls 0–5 unchanged. Publish exact call numbers and fixed
width layouts with implementation. Creation descriptors carry size/version,
reserved-zero fields and flags. Initially only the non-recursive mutex kind is
accepted; reject unsupported recursive flags explicitly, preserving extension
space. No user-supplied kernel pointer or Rust layout crosses the ABI.

Handles are process-local, typed and rights-bearing. Threads share the process
table. Use dynamically allocated entries and stale-handle protection; exhausted
identity/generation space returns an error rather than wrapping. Lookup pins the
object before releasing table synchronization. Close removes only that handle;
in-flight operations and ownership retain references. A close concurrent with
lookup either wins first (bad handle) or leaves the pinned operation valid.
No name lookup, cross-process sharing or handle transfer is added in M6.

An unlocked mutex has no owner. Successful acquisition records the thread's stable
identity and establishes acquire ordering; unlock requires that identity and
publishes protected writes with release ordering. Recursive lock and try-lock
return a deadlock error. Nonowner unlock returns an ownership error. Try-lock on
another owner's mutex returns busy. Invalid/stale/wrong-type handles and missing
rights return explicit errors. Allocation failure returns exhaustion. Expected
user errors never assert or panic.

Contended lock queues the thread and sleeps. Unlock directly hands ownership to
the oldest eligible waiter before waking it; new arrivals cannot steal that grant.
Wait storage is intrinsic to the thread, so lock/unlock/wakeup need no allocation.
No timeout, recursive acquisition, priority inheritance or general deadlock
detection is promised. Round-robin scheduling remains in effect.

If an owner exits, mark the mutex terminally abandoned, clear ownership, and wake
waiters with an owner-death error. Future acquisition also fails with owner-death;
there is no recovery/consistent operation in M6. This deliberately avoids claiming
that protected data remains consistent. Track owned mutexes without reference
cycles so thread exit can abandon them even after the last user handle closes.
Close is reference release, not forced destruction. Final reclamation requires no
handles, owner, waiters or in-flight calls. Process teardown cancels its waiters,
abandons ownership and releases handles without allocation.

## Blocking, locking and VM synchronization

Generalize the existing reaper's parking handshake: condition check and waiter
registration occur under the condition's short IRQ-safe lock. A wake racing the
stack switch records pending readiness; runnable publication occurs only after
the scheduler has relinquished the stack/root. Exactly one publication token owns
each wake. Never enqueue a still-executing continuation. Publish outside condition
locks and do not nest them with run-queue locks. Preserve reaper wake-race coverage.

Mutex, join and internal VM-lock waits are cancellation-aware. Wait registration
must interlock with the process cancellation request so a request cannot be lost
between its check and parking. Under the condition lock, serialize cancellation,
waiter removal and any ownership grant. If cancellation wins before a grant,
remove the waiter and arrange its cleanup continuation. If a grant wins first,
retain its ownership bookkeeping: application-mutex ownership is abandoned on
exit, while internal VM-lock ownership is released normally before retirement.
Cancelled waiters are ineligible for subsequent grants.

Cancellation and normal wakeup share the same parking state and exactly-once
publication token. A racing cancellation cannot independently enqueue a thread
already claimed for publication. A claimed token must be consumed without
cancellation, blocking or a fallible operation intervening; the resulting
continuation observes cancellation and cleans up. Keep the thread and wait object
pinned until waiter removal, grant resolution and publication are complete.

The per-process VM lock is sleeping and preemptible, covering region metadata,
software page-table walks/mutation, demand population and bounded user copies
through validated direct-map aliases. No kernel user-copy touches an unstable
user mapping. This serializes VM work within one Space, not unrelated processes
or ordinary userspace execution. No VM lock spans an application mutex wait or
join. A cancellation request may arrive while the VM lock is held, but ownership
must be released through the safe-point protocol before thread retirement.

Demand-fault handling revalidates the current region, permissions and mapping
under the VM lock. If a captured nonpresent fault is already satisfied by a
resident mapping permitting the attempted access, another thread may have
populated the page first: succeed without allocating again or incrementing
population accounting. Invalidate the faulting address locally before retrying
the instruction, with CPU migration excluded through that invalidation; subsequent
root activation follows the synchronization contract below. Genuine protection
faults and accesses invalid under the current region/mapping remain errors.

Root activation/deactivation interlocks with invalidation using short per-Space
CPU-membership synchronization and mapping generations. A CPU joining a Space
flushes before restoring any continuation and cannot miss a concurrent removal.
Invalidate removed mappings on relevant CPUs and wait for release/acquire
acknowledgements before freeing data frames or detached tables. A departing CPU
flushes before publishing quiescence. IPI handlers neither allocate nor acquire
the VM or membership lock; initiators wait with interrupts enabled and hold no
IRQ-safe guard. Concurrent shootdowns for independent Spaces must make progress.
PCID/no-flush activation and global user mappings remain disabled. Batch or flush
whole roots where simpler; optimize later without weakening acknowledgement.

Large mapping transactions, rollback and destruction remain preemptible. Thread
stack reclamation and final Space destruction run through the allocation-free
retirement path after execution, copies and invalidations are quiescent. Preserve
committed backing and exact accounting across thread/process teardown.

## Planned qualification and debt

The normal linked-in userspace workload will create real threads sharing a
counter, contend on the public mutex ABI, join them, verify the exact result and
report it through console_write. Use more threads than CPUs and verify that at
least one acquisition enters the contended wait path; use controlled scheduling
in qualification to exercise parking and handoff deterministically.
Retain prior committed, demand and A/B/C output. Host tools only observe results.

Curated guest tests on 1 and 4 CPUs will exercise forced park/wake races, FIFO
handoff, self-lock/nonowner/stale-handle errors, close during wait/ownership,
owner death, join and thread/process teardown. Inject construction failures,
verify frame/handle baselines and test zero-free-frame unlock/exit. Exercise
concurrent demand faults to the same page (both accesses succeed, with exactly
one population and no duplicate accounting), copy versus release, remote unmap and
frame reuse, migration during invalidation, and process-wide OOM cancellation
with a blocked sibling while an independent committed survivor progresses.
Force cancellation while a VM owner is preempted, while another thread waits for
that lock, during required shootdown acknowledgements, and on both sides of a
mutex grant and parking/publication transition. Verify exactly-once publication,
completed rollback or commit, released internal locks, application-mutex
abandonment, no return to userspace after observing termination, and completion
only after cleanup and execution quiescence, including at zero free frames.

Before implementation handoff run rustfmt, configured Clippy variants, host tests,
the full-system build, normal guest demonstration and affected VM/reaper/OOM
regressions. Hardware preservation requires a ThinkPad run or an explicit
milestone-specific founder exception; none is inferred from M5's exception.

BOOT-001, VM-001 and FB-001 are independently resolved. Retain their relevant
regressions. The documented M6 boundary in M3/M4/M5 is reached and is a prerequisite,
not debt that can be deferred. Linked-in payloads remain disclosed M0 scaffolding
until M10. No executable check or hardware test was run during this design phase;
subsequent implementation evidence is recorded in M6-IMPLEMENTATION.md and
MILESTONE_HANDOFF.md.
