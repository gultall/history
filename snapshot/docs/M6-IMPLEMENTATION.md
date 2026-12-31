# M6 implementation contracts

M8b supersedes the process-local object-state/ownership serialization described
below: mutexes and semaphores can be published/opened across processes, with
per-object condition and per-thread ownership/park locks. See
[M8b contracts](M8b-IMPLEMENTATION.md). Historical qualification remains below.

Implementation is supplied for independent review on local `milestone_06_dev`, based on accepted M5
`ba8ef623113fd08c5291fb5e27aa2157d73545cb`. The founder approved M6-DESIGN.md,
including its cancellation and VM-safety refinements, on 2026-11-08. This records
implementation contracts, not milestone acceptance.

A page-backed fallible reference container retains each process and kernel object.
Tasks share their process's Space and handle table. Each thread has its own guarded
supervisor stack, saved SIMD/integer state and intrinsic wait links. Guarded kernel-stack slots use first-fit placement within the existing supervisor
stack range, under the VM lock. Reclamation makes slots reusable; address-space
or backing exhaustion returns -12. User stacks reserve a
whole guarded interval and cannot be released through the public VM interface.

Calls 0–5 retain their ABI. New calls use the existing register convention:

| Number | RDI | Result |
| --- | --- | --- |
| 6 thread_create | descriptor pointer | thread handle |
| 7 thread_exit | u32 status | no return |
| 8 thread_join | thread handle | nonnegative u32 status, repeatable |
| 9 mutex_create | descriptor pointer | mutex handle |
| 10 mutex_lock | mutex handle | 0 |
| 11 mutex_try_lock | mutex handle | 0 |
| 12 mutex_unlock | mutex handle | 0 |
| 13 handle_close | handle | 0 |

Descriptors are little-endian u64 words, with no Rust layouts or kernel pointers.
Thread: size=48, version=1, flags=0, executable entry, argument, user-stack bytes
(positive page multiple). Mutex: size=32, version=1, flags=0, reserved=0.
Nonzero mutex flags return -95 (recursive kind unsupported); malformed layouts
return -22; copy errors -14. Entry receives argument in RDI and page-aligned RSP
at stack top. A userspace trampoline must call the application routine and invoke
thread_exit on return. There is no implicit kernel return address on a user stack.
The initial x87/SIMD state matches initial process creation.

Handles are typed, process-local, monotonically identified and never reused.
Exhaustion returns -12. Thread handles have join right 1; mutex handles have
acquire right 2 and release right 4 (and reserved observation right 1). Lookup
pins before dropping the table lock. Close unlinks before releasing references;
operations that already acquired references remain valid. No transfer/duplication
or naming ABI is exposed. Errors are -9 invalid/stale/wrong type, -13 missing
right, -35 self-lock/self-join, -1 nonowner unlock, -16 try-lock busy, -130 terminal
owner death, and -125 cancellation observed during a blocking operation.

Application mutexes use FIFO direct handoff. Ownership retains a reference even
when the last handle closes. Each owner has an intrinsic owned-object list.
Preemptible reaping of a quiescent exit abandons all owned mutexes, wakes all waiters with owner-death,
and publishes join completion after reclaiming the thread stack. Completion handles do not retain kernel stacks or
Task pointers. Mutex state, process membership, handle lookup and application
wait queues use one short per-process IRQ-safe lock; it never spans allocation,
sleep or run-queue publication. Independent processes share no execution lock.

Parking has distinct Running, Parking, Blocked and Woken states. Condition-locked
registration occurs with IF clear through the scheduler trap. A wake before
stack/root relinquishment records readiness; only the scheduler may publish it.
A wake after relinquishment claims exactly one publication token. Wake batches
own tokens until infallible publication outside all condition locks, with IF clear.
Cancellation uses this same handshake. A waiting call pins its object until it
removes its wait link or resolves its grant.

Process termination serializes with membership publication, wakes sleeping
members and sends scheduling IPIs. Kernel continuations are retained, including
VM lock owners/waiters and shootdown initiators. Cancellation is acted on at
explicit safe points after internal cleanup, before returning from syscall/fault
work; scheduler user returns also check termination. A kernel interrupt never
discards suspended transaction resources. User faults and demand OOM terminate
the whole process; unrelated processes retain their previous failure isolation.
Reaping runs preemptibly after scheduler-stack/kernel-root quiescence.

The Space sleeping lock serializes software walks, demand population, region
transactions and bounded direct-map copies, including stack construction and
reclamation. It is never held over an application wait or join. An internal
waiter whose cancellation wins before ownership returns an internal error through
ordinary local resource cleanup; handoff skips cancelled waiters. Registration
checks cancellation under the same per-thread park lock used by termination.
If a grant wins first, the owner releases through normal guard cleanup. A second fault
on an already populated permitted page succeeds without allocating/accounting
again and invalidates locally with migration excluded.

TLB invalidation uses per-CPU root membership and monotonic flush requests.
With interrupts masked, selection publishes membership with SeqCst ordering before
loading the process CR3. Departure reloads the permanent root before publishing
membership zero. A remover writes its PTE, issues a SeqCst fence, then reads each
CPU's membership with SeqCst ordering. If it misses a joining CPU, that CPU's
flushing activation follows the PTE store; if it observes membership, it requests
and acquire-waits for that CPU's release acknowledgement before frame/table reuse.
No PCID or global user mappings exist. IPI handlers flush their current CR3 and
acknowledge without taking VM or membership locks. Concurrent independent Spaces
can increment the same CPU's monotonic request counter without overwriting one
another. Acknowledgement of a later request subsumes earlier requests. Waits hold
no IRQ-safe lock or migration pin and execute with interrupts enabled.

This refines the approved design's membership/generation mechanism: per-CPU root
identity and a store/fence/load protocol replace per-Space membership locks and
mapping generations, relying on mandatory flush on every activation. Requests
flush whole roots. This avoids unnecessary remote IPIs for private Spaces while
preserving the activation/removal ordering and acknowledged-reuse guarantees.
The initially tested all-CPU broadcast implementation was replaced after it
exceeded an existing SMP stress deadline; that failed run is disclosed in handoff.

Linked-in userspace remains the accepted M0 scaffolding until M10. The normal
payload preserves COMMIT, VM, demand and A/B/C behavior, then starts eight threads,
forces mutex contention, joins, checks exactly 800 updates and prints the result
through the existing guest console interface. No ELF command metadata exists yet.
Physical ThinkPad preservation requires actual testing and remains unverified.

Qualification runs the actual native CPL3 counter workload and error probes,
with eight threads on 1/4 CPUs and a guest-asserted exact result. It verifies
every injected thread-constructor allocation failure with exact frame recovery,
object/table allocation failure, rights/stale/type/self-join errors, FIFO grant
order, repeated join, detached thread observation, close while owning/waiting,
try-lock busy/nonowner errors and terminal owner death. A forced wake in Parking
and ordinary wakes after Blocked exercise both publication paths.

Eight threads enter nonpresent faults on one shared page before any acquires the
VM lock; the guest asserts one population/resident charge and verifies each
thread's data. It then removes the warmed mapping, consumes its returned backing
in another allocation, repopulates the original address and verifies no stale
translation can corrupt the other allocation. SMP runs assert actual remote
flush requests. Another case forces migration after a shootdown request and
before its acknowledgement check.

Cancellation modes 1/2/6 pause a VM transaction, shootdown or pinned console copy
while an internal VM-lock waiter and application-mutex waiter are blocked. With
zero free frames, process termination must preserve cleanup continuations and
restore exact baselines. Mode 3 causes a real demand OOM with a blocked sibling
while an independent committed survivor reads untouched pages at zero free
frames. Modes 4/5 cancel after a mutex grant and during Parking respectively.
The production return path prevents cancelled continuations reaching deliberate
userspace failure instructions. The full existing VM, demand, commitment,
reaper, ownership, process-isolation and SMP regressions remain in the same
qualification driver. Host validation rejects missing or contradictory M6
markers/baselines and missing SMP flush/migration evidence.

The implementation is deliberately limited to anonymous process-local objects,
non-recursive mutexes, FIFO rather than priority scheduling, and u32 thread exit
statuses. There is no timeout, robust recovery operation, priority inheritance,
handle transfer, thread cancellation ABI or general deadlock detection. Linear
per-process handle/member lists and page-per-object metadata favor simple ownership
over lookup efficiency and packing. Object populations have no fixed array cap.
These are implementation limits, not substitutes for failure/teardown semantics.
