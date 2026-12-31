# DEVICE-001: device-wide wake scans in atomic context

Status: resolved by independent M11b corrective re-review (2026-11-12).
Original record and interim dispositions are preserved below.
Subsystem: `kernel/src/device.rs`, POST and reservation finalization;
`kernel/src/threads.rs::WaitQueue::wake_each`.

POST (device.rs:182) and reservation finalization (device.rs:324) scan every
waiter on the device with interrupts masked and the device condition held.
The wait list includes readers on independent opens whose queues did not change.
Work per notification is O(W) in device waiters, and unrelated opens receive
spurious wakeups. The 64-record queue bound does not bound W. Disconnect already
pops one waiter per short critical section; that improvement does not cover
ordinary delivery/finalization.

This is a concrete latency/scaling deficiency, not an observed lost wakeup or
FIFO/ownership defect. Deferral is acceptable for M11a's qualification-only mock:
normal images expose no device producer, tests have small controlled populations,
and no hardware interrupt delivery is claimed. Queue ownership, reservation and
the public ABI can remain intact while notification is improved.

**Deadline: resolve before M11b acceptance**, before hardware input adopts this
delivery path; earlier if a consumer exposes significant notification latency.
Do not reuse these scans in an interrupt handler or simply cap open/thread counts.

Use bounded notification steps with safe retained/deferred work, or another
mechanism that bounds atomic work independently of waiter population. Per-open
wait conditions can avoid unrelated-open wakeups but must also address multiple
waiters on one open. Preserve registration/parking interlocks, cancellation,
disconnect ordering, allocation-free delivery/finalization and waiter lifetimes.
Verify growing waiter populations, concurrent close/cancellation/removal, SMP
progress and exact cleanup. Moving a whole scan into a worker while retaining
interrupt masking for the scan does not resolve the deficiency.

Independent review verifies closure. This record does not approve the proposed
M11b transport or input design and does not defer any M11a acceptance check.


M11b implementation submission: device notification now snapshots waiter count
and detaches one continuation per short condition-held step, publishing after
unlocking. Intrinsic doubly linked membership makes waiter removal constant time.
The input path uses the same bounded-step notification per subscription; source
fanout is preemptible worker work. Submitted qualification covers 32 blocked
shared-stream consumers and 1/16/64-thread shared-open cancellation at zero free
frames with exact frame/slab recovery, in addition to M11a regressions. Status
remains open pending independent verification of the correction and closure.

Independent M11b review (2026-11-12), implementation `1463592`: **remains open**.
The bounded-step notification and constant-time removal were inspected; focused
1/4-CPU tests and growing-population cleanup passed. However, changed WaitQueue
membership is incompatible with IPC receivers that remain in endpoint FIFO while
blocking on another sleeping lock. Normal one-CPU workloads panic at threads.rs:673;
GDB confirms a second registration into attachment GRAPH from ipc.rs:510.
See MILESTONE_REVIEW.md R11B-01 and qualification/evidence/m11b-review/README.md.
Resolve and independently validate that ownership defect before closure. No
further deferral of this M11b obligation is approved.


R11B-01 corrective submission (2026-11-12), code `6efc248`: separate protocol
admission and internal sleeping-lock links preserve endpoint FIFO membership
through VM/GRAPH contention without changing bounded notification/removal.
Deterministic progress/cancellation tests pass for both locks on one/four CPUs,
with pressure and exact frame/slab recovery. Full inherited, focused M11a/M11b
and normal one/four-CPU demonstrations pass; the previously failing no-HPET
one-CPU fallback also passes. See
[corrective evidence](../evidence/m11b-corrections/README.md).
Status remains **open**; independent review owns finding disposition and closure.


## Independent resolution

Reviewed final implementation `1df4db473c8b5f05565fe65b806ee0cd446f47b7`, with
executable inputs equal to `6efc248`. Device and input notification detach at most
one waiter per short atomic step, publish after unlocking, and allow preemption
between steps. Cancellation removal is O(1); subscriber fanout stays in worker
context. No waiter/open cap or delivery-time allocation replaces the scan.
Separate protocol/internal-lock links resolve R11B-01 while retaining endpoint
FIFO identity and existing wake/grant/cancellation interlocks. Both constructors
initialize both lanes; retirement asserts empty membership.

Independent focused M11a/M11b and full regression runs passed on one/four CPUs.
The keyboard cases cover 32 shared consumers, 1/16/64-reader cancellation at zero
free frames, survivor progress and exact reclamation. Four forced nested-wait
cases verify VM/GRAPH progress and cancellation while retaining endpoint admission,
FIFO and exact cleanup. Normal one/four-CPU and no-HPET demonstrations passed,
including the previously failing configuration. See
[re-review evidence](../evidence/m11b-rereview/README.md) and MILESTONE_REVIEW.md.
The M11b deadline is satisfied; no further deferral is required.
