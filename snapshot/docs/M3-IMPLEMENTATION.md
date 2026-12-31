# M3: Userspace virtual-memory allocation

The founder approved [the revised M3 design](M3-DESIGN.md) before implementation.
This contract describes the implementation submitted for independent review; it
is not milestone acceptance or physical-hardware qualification.

## ABI and observable capability

The existing syscall convention is unchanged: RAX number, RDI/RSI/RDX arguments,
nonnegative result or negative errno in RAX, RCX/R11 clobbered. Calls 0/1 remain
console_write/exit. New calls operate on the caller's private Space:

| Number | Operation and arguments | Success |
| --- | --- | --- |
| 2 | reserve(length) | Automatically placed base, no resident pages |
| 3 | allocate(base, length, permissions) | Base of a fully resident zeroed region |
| 4 | release(base, length) | 0, after complete physical reclamation |

Positive lengths and nonzero bases must be 4096-byte aligned. Complete intervals
must fit `[4096, 0x600000000000)`, without overflow. Allocate base=0 reserves and
populates a fresh region atomically; otherwise base/length must identify exactly
an existing unpopulated dynamic reservation. Release requires the exact dynamic
region, removing both reservation and resident storage. Invalid operations return
-22; unavailable virtual space, metadata or physical frames return -12. Unknown
syscalls still return -38; console validation errors still return -14.

Permission bits R=1, W=2, X=4 accept R, RW or RX only. All dynamic leaves are USER;
nonexecutable leaves have NX. Existing image RX, data/stack RW/NX and supervisor
mappings retain their permissions. Initial mappings and user-stack guards are
fixed exclusion records, visible to placement but inaccessible to release or
population. Reserved/unmapped access faults terminate the offending process.
There is no demand population, overcommit, protection change or partial unmap.

Normal A performs actual reserve/allocate, zero/read/write and release syscalls,
checks an ordinary -12 allocation failure, and reports the result through the
mirrored console before continuing its original computation/printing loop.
B/C preserve their original workloads. Reporting once avoids simultaneous long
messages interleaving through the existing glyph-bounded SMP framebuffer sink.
No host tool constructs the result or renders guest pixels.

## Ownership and fallibility

Space owns its private table hierarchy, resident leaves and sorted region list.
Each region record uses one fallibly allocated frame; list population has no fixed
ceiling. Linear placement and metadata traversal are preemptible. This is simple
but uses 4 KiB metadata per region and linear search; it is not a general heap or
balanced VM tree. Frame/node capacities derive from available managed memory.

Region state sits behind UnsafeCell independently of immutable root identity.
Only the owning task's syscall continuation obtains mutable VM state. Interrupt
and scheduler paths do not access that state. Root references never borrow actual
page-table bytes. All table walkers use raw aligned volatile u64 access, including
console validation, copying shared supervisor entries and destruction. Hardware
may set Accessed/Dirty; existing present entries are not rewritten to reassert
flags. New entries and removals intentionally replace the whole value, discarding
unneeded A/D history. There is no in-place A/D clearing or permission-edit API.

Population failure removes every newly installed leaf and empty table, including
partially constructed paths to the failed page. Fresh failure also removes its
metadata; an existing reservation stays unpopulated. Release validates completely
before changing anything, then needs no allocation. Leaf frames, empty tables and
metadata are returned before success; concurrent allocators may immediately consume
them, so the global free count is not itself an ABI guarantee. All frames are
zeroed before becoming user accessible. Borrowed M0 qualification grants remain
explicitly pinned and are not freed as owned leaves.

## Root, TLB and scheduling protocol

Live VM syscalls execute under the caller's process root on its supervisor stack.
SYSCALL does not switch CR3. Scheduler departure pivots to a permanent CPU stack,
finishes all old-task accesses, clears current, and flushes to the kernel root
before runnable or retired publication. Queue release unlock transfers ownership;
acquire-locked pop obtains it. Every activation reloads CR3 before restoring the
continuation, including a preempted kernel syscall. PCID is disabled and no Gultall
leaf is global. M3 retains one thread per process and has no asynchronous kill,
independent user-copy borrower, shared dynamic region, or remote mapping editor.

A bounded interrupt-masked store/invalidation sequence asserts active CR3 equals
the edited Space. Removal stores an absent leaf and executes INVLPG before returning
its frame. Detaching an empty table stores an absent parent and reloads that same
CR3 with flushing semantics before returning the table. Newly published live
entries are also invalidated. All raw table access uses volatile u64 helpers;
interrupt mask/restore and invalidation assembly have compiler memory effects.
Generated code was inspected for aligned whole-entry MOV, store before INVLPG/CR3,
and interrupt restoration only afterwards. Whole-range scans and allocation run
outside these bounded masked sections.

Former CPUs have flushed before giving up ownership; the current CPU invalidates
before reuse; future activations cannot retain an older translation. Preemption
between steps preserves unique detached-frame ownership. This proof covers syscall
exit, invalid syscall return and user faults, which all abandon their continuation
through the same scheduler quiescence/publication path. Pending IPIs do not own
another task reference. No task/Trap/VM reference is used after publication.

M6 must establish active-CPU/generation tracking, mutation and copy synchronization,
acknowledged remote invalidation/quiescence, and borrower lifetimes before adding
shared-address-space threads. PCID/no-flush activation, global user mappings, DMA,
external editors or independent mapping borrowers also invalidate the M3 proof.
Local INVLPG alone does not implement those future contracts.

## Reaper and initialization

A permanent kernel Task is provisioned before user construction, with its own
Space, guarded stack, saved kernel continuation and intrusive scheduler link.
Its root contains shared supervisor mappings and its private supervisor stack;
it has no userspace payload. This root is distinct from both the victim's root and
the permanent scheduler root. Reaping uses direct-map aliases after whole-victim
root quiescence. The worker never depends on allocations or victim-owned storage
in order to run or destroy a process.

Runtime exit changes Running -> Retired, publishes to an intrusive reap list with
no allocation, and never places that task on a run queue again. A fully initialized
retirement shell precedes fallible process construction. Failure consumes the
Constructing owner into the same list, with optional root/partially built tables
handled by the same destructor. Failure to allocate the shell owns no process
resources. Failure to provision the boot reaper is a fatal initialization error.

The reap lock protects links and Running/Parking/Blocked/Ready wait state. It never
nests with any run-queue lock in either direction. Parking retains interrupt
exclusion through scheduler entry, which saves the continuation and leaves its
stack/root before committing Blocked or claiming Ready. A producer observing
Parking sets wake_pending; Blocked -> Ready or parking completion grants exactly
one non-copyable publication token. Ready observers cannot publish again. The
claimant keeps IF clear while releasing the reap lock and publishing to the
destination queue; that interval allocates nothing and has no fallible return or
scheduling point. Acquire/release run-queue locking publishes the already quiescent
continuation. No old owner accesses it after publication.

The reaper sleeps on an empty queue and runs as ordinary preemptible kernel work
when nonempty. It drains outside the reap lock, using bounded-depth four-level
traversal and single-frame allocator lock scopes. LIVE counts published workloads
until actual destruction; REAP_PENDING also covers failed/unpublished shells.
Completion counters are release-updated only after frames/control storage have
been freed; qualification acquire-waits for completion before checking baselines.
Neither waiting nor completion accesses the freed Task.

## Qualification and limits

`just qualify-m3` runs selected 1-CPU and 4-CPU 128 MiB guests. The existing opt-in
qualification also retains M0/M1 regressions. The guest checks ordinary ABI use,
invalid operations, rollback at every fresh/existing population allocation site,
new PML4/three-level rollback, zero reuse, synchronous release, local and migrated
released-address faults, reserve faults, RO/NX/RX enforcement, failed construction,
retirement with zero free frames, and exact post-retirement frame recovery.

Controlled qualification-only barriers expose producer races with Parking and a
Ready publication claim on another CPU. A temporarily shortened calibrated CPU0
LAPIC quantum makes large teardown's real timer preemption observable; the prior
count is restored. No barrier or quantum change exists in normal builds. The
zero-free-frame case runs in the dedicated low-memory configuration and is
explicitly skipped in larger guests; pressure/concurrency still runs there.

Independent CPL3 workers repeatedly populate/check/release private regions while
migrating both between and inside VM calls. First/last-word canaries per page use
unique task identities. Other processes exercise the same syscalls concurrently;
an IF-enabled cross-CPU rendezvous inside VM code rejects hidden global VM
serialization. Actual physical pressure yields ordinary -12 errors, followed by
recovery. Timers must preempt live VM operations. After all retirement completion,
the managed-frame baseline must match exactly. The host separately measures vCPU
execution overlap during this VM phase and rejects missing evidence or timeout.
These checks provide correctness/overlap evidence, not a scalability benchmark.

Fresh commands, results, hashes and guest captures are under
`qualification/evidence/m3/`. No physical ThinkPad is attached; continued physical
boot and the new VM demonstration on that machine remain unverified. BOOT-001 is
unchanged and due before M5. VM-001's remedy is implemented and tested, awaiting
independent validation rather than being unilaterally declared closed.


Visual inspection found an inherited text-loss issue associated with the QMP
splash pause/capture/resume sequence. It reproduces on the unchanged accepted M2
kernel and is present in a raw guest framebuffer dump; its cause is undiagnosed.
The complete unpaused console boot is the M3 output evidence. Separate paused
captures establish the splash only. See newly reported `qualification/debt/FB-001.md`;
its proposed nonblocking disposition remains for independent review.
