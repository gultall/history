# M7 implementation contracts

M8b supersedes the process-local object-state/ownership serialization described
below: mutexes and semaphores can be published/opened across processes, with
per-object condition and per-thread ownership/park locks. See
[M8b contracts](M8b-IMPLEMENTATION.md). Historical qualification remains below.

M7 extends the accepted M6 anonymous typed-object and shared-process thread
contracts. Independent review and acceptance remain pending. No naming,
cross-process sharing or IPC service is introduced; those belong to later work.
Independent schedulable userspace threads coordinate the M7 demonstration.

## Native interface

[The syscall reference](SYSCALLS.md) defines calls 14–16, descriptor layout,
registers, all errors and safety requirements. Both C and Rust libraries expose
creation, blocking acquisition and single-permit release. Calls 0–13 retain their
implementation and machine ABI. The mutex-create reference now explicitly records
the pre-existing EINVAL on termination racing installation; its wrapper is unchanged.

Creation accepts a versioned 40-byte descriptor with initial and maximum u64
counts. Maximum is positive; initial cannot exceed it. The application chooses
this bound to catch over-release, including at u64::MAX without wrapping.
Semaphore population derives from available object/handle frames and identity
space. There is no fixed semaphore or waiter array. Unsupported flags, malformed
counts/layouts, bad copies, missing rights, stale/wrong-type handles, exhaustion
and over-release return ordinary errors. Failed installation drops object and
entry allocations. No public rights restriction or handle alias API is added.

## Synchronization and lifetime

The existing short per-process IRQ-safe condition lock protects counts, wait
queues and each thread's intrinsic grant bit. Its acquire/release ordering
publishes application writes across semaphore transfers. Independent processes
retain independent condition locks; no global execution lock is introduced.
This uses M6's simple process-local serialization policy rather than adding a
second lock hierarchy. No condition lock spans a VM copy, allocation, sleep,
run-queue publication, or userspace work.

Acquire pins the object through lookup and, with the condition lock held,
consumes an available permit or registers its intrinsic wait link. Registration
uses the existing Parking/Blocked/Woken handshake. Release removes the oldest
eligible waiter and reserves its permit by setting the intrinsic grant bit before
publishing its wake outside the condition lock. New acquisitions cannot steal
that grant. Spurious wakes remove their old registration and recheck/re-register.
FIFO applies to current queue registration, not arrival before registration or
scheduler return order. Wait and release allocate no memory.

Semaphores have no owner: any release-right holder may release, and thread exit
does not restore permits. A grant winning before cancellation remains consumed.
Cancellation winning before grant removes the waiter without consuming a permit;
process termination prevents cancelled kernel continuations returning to userspace.
The existing process termination lock and parking handshake interlock with grant
and cancellation, retaining exactly-once runnable publication.

Close removes one handle; pinned operations remain valid. Closing the final handle
while waiting does not revoke the operation or synthesize a permit. Applications
must retain a release handle or terminate the process. Suspended calls pin the
object until queue removal/grant resolution; normal preemptible process retirement
releases remaining handles after all members become quiescent. There are no owner
references or cycles for semaphores. No timeout, try-acquire, batch release,
priority policy, naming or cross-process transfer is promised.

## Guest integration and qualification

The normal A workload preserves COMMIT, VM, demand, mutex and A/B/C behavior,
then runs independent producer and consumer threads. Two semaphores implement
four reusable slots: empty starts at four and full at zero. The producer writes
1..1000; the consumer checks every value in order, reports halfway progress,
checks sum 500500 and joins through the ordinary thread API. No busy loop is
used to wait for application work. Four slots are an application buffer size,
not a kernel resource limit. The linked-in one-page image remains the accepted
bootstrap scaffolding until M10; ELF command metadata is not introduced here.

`just qualify-m7` runs the curated 1/4-CPU 128 MiB guest qualification including
inherited isolation, VM, commitment, mutex, parking and reaper regressions because
the process object/task state and shared handle dispatch are affected. M7 adds:

- Actual userspace producer/consumer ordering and total checks, eight queued
  waiters with FIFO direct-grant assertions and final-handle close during wait.
- Initial/max count validation, u64 overflow without state change, bad pointer,
  malformed descriptors/flags, stale/wrong-type and internal rights errors.
- Both object and handle allocation failures with exact frame recovery.
- Acquire/release and overflow at zero free frames without allocation.
- A spurious Parking wake during semaphore waiting and ordinary blocked wakeups.
- Cancellation before grant, inside Parking and after direct grant, with real
  zero-free-frame pressure and exact post-retirement frame-baseline checks.
- Production C and Rust wrapper execution, including semaphore success/errors.

Private hooks observe registrations, alias a handle for close-race coverage,
assert FIFO and control cancellation timing. They never supply application
permits, buffer data or producer/consumer synchronization. Mode 7 cancels a
registered waiter; mode 9 drains memory before the waiter enters acquisition,
then cancels locally from Parking; mode 8 pauses a direct-granted continuation
before syscall return. The mode-9 pre-acquisition pause is preemptible so one-CPU
qualification can progress. None of these private calls exists in normal builds.

The normal capture helper waits up to 90 seconds with `--expect-semaphore`
(45 seconds for earlier modes), allowing the full VM/mutex/semaphore sequence to
run against continuously computing B/C on one TCG CPU. This changes only the host
observation budget, not guest scheduling or qualification deadlines.

Hardware preservation requires an actual ThinkPad run; QEMU does not establish it.
Existing BOOT-001, VM-001, FB-001 and PAYLOAD-001 remain independently resolved.
M7 maintains the standing syscall reference/both-language binding obligation;
implementation does not declare debt closed or milestone accepted.
