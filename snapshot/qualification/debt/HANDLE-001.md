# HANDLE-001: linear process handle lookup

Status: resolved by independent M17 review of source `a62af90` on 2026-11-17.
Subsystem: `kernel/src/threads.rs`, State handle list, lookup/close and ordinary/
attachment handle publication.

Lookup scans the process handle list under the process lock. Increasing handle
populations increase per-operation work and lock hold time, particularly for a
long-lived service with many clients. M9c established correct ownership and
concurrent-close behavior; it did not establish an efficient large-population index.

Deferral is acceptable for current workloads. An index can retain existing IDs,
rights, object pins and process-local ownership without changing the ABI.

**Deadline: resolved before M17 (Userspace compositor) acceptance.** The compositor
is a long-lived IPC service serving independent clients. Bring resolution forward
if earlier service workloads demonstrate unacceptable lookup/lock costs.

Closure requires a fallible process-local index with lookup scaling better than
scanning all live handles. Preserve monotonic nonreused IDs, rights/type checks,
concurrent-close pins, pending attachment invisibility, atomic batch publication
and transactional failure cleanup. Prepare index capacity before irreversible
publication so receive remains allocation-free; close and retirement must remain
allocation-free. Verify scaling, contention, allocation failure and slot reuse
through ordinary and attachment operations. No fixed handle-count cap or increased
constant is an acceptable remedy. Independent review verifies closure.

## Independent M17 disposition

The process-local AVL tree uses links in each pre-funded handle. Pending batches remain invisible until release publication. On one and four QEMU CPUs the independent IPC suite measured height 11 with 512 ordinary and 512 delivered handles, checked reduced rights, mixed close order, nonreuse, pending visibility, cancellation and exact recovery at zero free frames. The concurrent storage fixture exercised close and reuse with four workers. The process suites also passed. See the [review evidence](../evidence/m17-review/results.json).
