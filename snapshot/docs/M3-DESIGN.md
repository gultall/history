# M3: Userspace virtual-memory allocation — approved design

Status: **founder approved for implementation**, 2026-11-07, following revisions
through `3b26577` and the explicit instruction “you may proceed”. This is design
approval, not implementation acceptance or milestone qualification. M3 is marked
`Architecture: Required` in milestones/.

Accepted base: `d1f427f3e0f26c6fb1671467e69aa575297ce335`
(`milestone_02`, matching fetched `origin/master`). Development branch:
`milestone_03_dev`. Implementation contracts and evidence are recorded in
[M3-IMPLEMENTATION.md](M3-IMPLEMENTATION.md) and `MILESTONE_HANDOFF.md`.
No milestone acceptance, integration, tag or publication is implied.

## Scope and observable behavior

Add anonymous private regions to each process's existing address space. Userspace
can reserve address space, eagerly populate a reservation with zeroed pages, and
release a complete region. The normal guest runs a real CPL3 demonstration that
reports successful reservation/allocation, reads and writes its pages, releases
them, and reports an ordinary allocation failure through the existing mirrored
console. A/B/C, the splash and isolated preemptive SMP execution remain working.

Demand population and overcommit remain M4; commitment accounting and fault-time
OOM recovery remain M5. M3 allocation success means all requested pages are already
resident. Access to an unpopulated reservation remains an invalid access and uses
the existing process-local fault policy.

## Syscall contract

Keep the existing SYSCALL register convention and calls 0/1 unchanged. Add:

| Number | Arguments | Success |
| --- | --- | --- |
| 2: vm_reserve | RDI=length | Base of a new unpopulated region |
| 3: vm_allocate | RDI=base, RSI=length, RDX=permissions | Region base |
| 4: vm_release | RDI=base, RSI=length | 0 |

Lengths must be positive multiples of 4096; explicit bases must be page aligned.
All arithmetic and the complete interval must fit `[4096, USER_END)`. Reserve uses
automatic first-fit placement. Allocate with base zero atomically reserves and
populates a fresh region; otherwise base/length must identify an entire existing
unpopulated dynamic reservation. Release requires the exact base and length of a
dynamic region and drops both reservation and resident storage. Partial release,
replacement, protection changes and arbitrary fixed placement are outside M3.
Boot image/data/stack regions and their guard pages cannot be released or populated
through these calls. They participate in placement exclusion.

`vm_release` is synchronous: before it returns success, every owned physical leaf
of the region, each intermediate table made empty by this release, and the region
metadata have been returned to the allocator. No deferred reap is needed for this
call. Other CPUs may immediately allocate those frames, so this guarantees completed
ownership return, not an observable increase in the global free-frame count.
Validation failure leaves the region unchanged; once validation succeeds, release
requires no allocation and cannot fail from physical-memory exhaustion. The caller
may be preempted while release is in progress, but cannot return to userspace until
reclamation is complete.

Permission bits are READ=1, WRITE=2, EXECUTE=4. Accept R, RW or RX only; reject
unknown bits, write without read, execute without read and writable executable
memory. Read is mandatory because baseline x86 paging has no read-disable bit.
Dynamic user mappings have USER set, and NX unless execute was requested. Kernel image,
supervisor stacks, physical direct-map aliases, and supervisor-only framebuffer
mappings remain inaccessible to userspace. Existing userspace executable and data
mappings retain their established permissions.

Return negative errno in RAX: -22 for invalid arguments, unsupported permissions,
or an inapplicable region operation; -12 for physical/metadata exhaustion or no
sufficient virtual interval. Preserve -14 for console-copy errors and -38 for an
unknown syscall. A failed fresh allocation leaves no reservation or resident
storage. A failed population leaves its original reservation unpopulated and
reclaimable. No kernel pointers or Rust layouts cross this ABI.

This deliberately whole-region interface permits later additional subrange and
mode APIs without changing these calls. M4 must explicitly define the transition
from inaccessible reservations to fault-populated allocations; M5 must define its
additional commitment guarantee. Neither behavior is implicitly promised here.

## Region and frame ownership

M21 replaces the original region-list implementation and batches retirement.
The syscall contract above still applies. [M21 VM implementation](M21-IMPLEMENTATION.md#anonymous-memory)

Keep Space as the owner of private page tables, resident leaves and region records.
Use a sorted dynamically allocated region list with fallible page-backed metadata;
this reuses Frame ownership without introducing an infallible global heap. Region
count is bounded by available memory and virtual extent, not an arbitrary table
capacity. Linear placement is acceptable at this milestone; its traversal runs
preemptibly. Record initial immutable regions and guards during construction.

Allocate metadata and zeroed frames through the existing allocator. Construction,
population and fresh allocation are transactions. On failure, remove every newly
installed leaf and empty intermediate table, reclaim frames/metadata, and restore
the pre-call reservation state. Release similarly reclaims empty private tables.
Never release borrowed qualification mappings as owned frames. Process destruction
reclaims reserved and populated regions even if userspace never releases them.

## Execution ownership and scheduler handoff

Retain one thread per process until M6. Execution ownership covers the entire
user/kernel continuation, including saved syscall frames and any suspended VM
operation. Preemption suspends that owner; it does not create a second one. A Task
is owned by exactly one constructing context, running CPU, runnable queue, reap
queue, or reaper. The following sequence is mandatory on every scheduling handoff:

1. With local interrupts masked, entry saves the complete interrupted continuation
   on the task's stack and pivots to the permanent per-CPU scheduler stack.
   interrupt_dispatch still exclusively owns the old Task at this point.
2. Finish all reads/writes through its Trap, Context and VM accessors, including
   diagnostics and exit/fault decisions. Save the continuation pointer for a task
   that will resume; finish the lifetimes of scheduler-local borrowed references.
3. Clear the CPU's current-task pointer and load the permanent kernel CR3 with a
   flushing reload. The CPU is now off the task's stack and root. Clearing current
   alone is insufficient. No old-task memory or page-table access is permitted
   after the following publication, including in later scheduler callbacks.
4. For rescheduling, change Running -> Ready and link the task into its destination
   queue, changing Ready -> Queued under that queue's IRQ-safe lock. The release
   unlock that publishes the link is the ownership-transfer point from the old
   CPU to the queue. A destination CPU can only obtain the task by an acquire-locked
   pop, changing Queued -> Running. It then owns the continuation exclusively,
   installs current, reloads its CR3 and restores the saved context. An IPI only
   prompts selection; it does not transfer ownership.
5. For termination, change Running -> Retired and publish to the reap queue instead
   of any run queue. The release unlock publishes sole destruction ownership. The
   old CPU must not dereference the Task after that unlock: the reaper may already
   have freed it before interrupt_dispatch returns.

Thus runnable visibility occurs only after the former CPU stops using the old
address-space state. Multiple CPU scheduler functions can still be active, but
only the new execution owner may access the Task. The old scheduler may access its
own permanent CPU state and send an IPI using copied destination information.

M3 has no asynchronous kill or external teardown API. Only the running owner can
request its own exit or encounter a terminating user fault. A timer interrupt in a
syscall saves and transfers that same syscall continuation. It cannot independently
terminate the suspended call. Explicit syscall exit and invalid-user-return exit
abandon their syscall continuation using the nonreturning scheduler entry; that
continuation is never enqueued again. User exception exit follows steps 1–3 and 5
as well. Pending timer/IPI requests refer to CPU scheduling state, not a second
task continuation, and cannot resurrect a retired task. Unexpected kernel faults
remain fatal diagnostics; they do not asynchronously reap a live syscall stack.

Reaping requires both Retired state and completed publication after stack/root
quiescence. No CPU, callback, queue, user-copy pin or deferred VM operation may
retain a usable reference to the retired root or its private tables at that point.
M3 introduces none of those independent borrowers. Qualification-only borrowed
leaf grants retain their separately documented ownership and completion protocol.
The reaper's own direct-map traversal is the sole remaining accessor; the permanent
direct map is not an active user translation and never grants another user process
access to the victim's frames. Compiler reference lifetimes must match these rules;
an ownership comment cannot justify dereferencing an already published pointer.

## Mutation, SMP and TLB lifetime

VM syscalls execute under the calling process's CR3, including while running
kernel code on its supervisor stack. SYSCALL entry does not switch to the permanent
kernel root. Page-table access uses supervisor direct-map aliases available in
that process root. Reserve changes metadata only; allocate, release and rollback
edit that same process's private hierarchy. A preemption may temporarily switch
the CPU to the permanent kernel root or another process, but the scheduler must
reload the caller's root before resuming any instruction of its VM continuation.
The scheduler uses the permanent kernel root after leaving a task. The reaper
uses its own permanent worker Space and guarded stack, with shared supervisor
mappings and no victim user mappings. Neither root is used for live VM syscall
invalidation. See [implementation details](M3-IMPLEMENTATION.md).

Every bounded live PTE-update/invalidation section must verify that the active
CR3 root equals the Space being modified, with interrupts masked for that check
and the complete update/invalidation sequence. INVLPG therefore targets the
modified address space on the current CPU; reloading CR3 for table detachment
reloads that same process root with flushing semantics. Invalidating the permanent
kernel root would not satisfy this contract. Apply the same active-root rule to
publishing newly populated leaves, with local invalidation before exposing the
mapping to user execution. Unpublished construction and retired destruction use
their separate never-active/already-quiescent ownership proofs.

The M3 path needs no remote shootdown only while **all** these conditions hold:

- There is one execution continuation per Space, and only that owner accesses its
  private mappings or mutable region records. No second thread, shared root,
  external VM editor, asynchronous user-copy accessor, DMA pin or mapping borrower
  can access a dynamic region.
- Every departure from the Space flushes CR3 before queue/reap publication, and
  every activation reloads CR3 before restoring either kernel or user execution.
  PCID is disabled; private user mappings never have the global PTE bit set, and
  the kernel root has no aliases at their user virtual addresses.
- The same process cannot execute user instructions while its VM syscall is
  suspended. Interrupt handlers do not access dynamic user mappings or traverse
  the private hierarchy. NMI/fatal paths do not retain such references.
- Removed frames have unique ownership, and all software direct-map references to
  a leaf or detached table end before that frame is returned to the allocator.

A remote CPU that previously executed this process has flushed its translations
before relinquishing ownership. Only the current CPU can retain an old translation;
its invalidation must complete before reuse. The sequence for an owned leaf is:

1. Traverse preemptibly while retaining exclusive process ownership. In a bounded
   local interrupt-masked section, clear the leaf using an aligned volatile PTE
   store and execute INVLPG for that user address before restoring interrupts.
   Do not permit migration between that store and invalidation.
2. End references to the old leaf storage. Only now drop its unique Frame owner
   into the allocator. The allocator's release unlock makes it eligible for
   allocation by another CPU. All prior users have either flushed on departure
   or completed this local invalidation.
3. If a private intermediate table becomes empty, detach it with a volatile parent
   store and perform a flushing local CR3 reload in the same bounded masked
   section before freeing it. This also invalidates local paging-structure caches.
   Never detach a table containing the active kernel stack or another live mapping.

Preemption before a bounded sequence leaves the old mapping owned and intact;
preemption after it leaves a detached, still-owned frame. Migration flushes the
departing CPU and reloads the arriving CPU, so neither case permits stale access.
Returning to this process after release observes absent PTEs; reuse of the same
virtual address requires explicit new allocation and exposes only newly zeroed
owned frames. Apply these rules to allocation rollback too. Destruction after
retirement uses the stronger whole-root quiescence proof above, so it does not need
per-leaf invalidations of a root that no CPU can activate again.

Sharing a Space between concurrent threads at M6 invalidates the single-owner
proof. So would PCID/no-flush activation, global user mappings, an external mapping
editor, independent kernel user-memory access, shared physical ownership, or DMA
into these pages. Before introducing any such capability, establish per-Space
mutation/copy synchronization, active-CPU and generation tracking interlocked with
context switches, remote invalidation acknowledgements (or a proved equivalent
quiescence mechanism), and pin/reference lifetime rules. Detached leaf/table frames
must remain owned until every possible old user has acknowledged invalidation or
quiescence; new entrants must invalidate/observe the current generation before
access. A snapshot of CPUs or a local INVLPG alone is insufficient in that model.

Use an explicit exclusive mutation accessor on the current process's VM state;
avoid creating mutable references that alias a suspended syscall's shared Task
reference. Interrupt/scheduler paths may read immutable root identity but must not
read or mutate region state. Console copy and VM calls cannot run concurrently in
one Space under this model. Copy through validated direct-map aliases while the
Space owns its frames; access hardware-visible entries as specified below.

Keep traversals, allocation, rollback and destruction preemptible. Do not scan a
region or hierarchy with interrupts masked. Empty-table detection must likewise
have bounded atomic work, for example one hardware-sized table scan per step.
Do not hold allocator, scheduler or region spinlocks across a range walk or user
copy. No global VM execution lock is introduced.

### Page-table access, hardware updates and ordering

Page-table frames are owned physical storage accessed through checked direct-map
raw pointers. Space/Frame references describe ownership and physical addresses;
they do not borrow the table bytes. While a table is hardware-visible, do not
create `&u64`, `&mut u64`, array references or slices into its entries, including
temporary `&*ptr` or `&mut *ptr` borrows in a walker. Such references
could assert immutability or exclusivity that hardware updates violate. All walkers,
user-copy validation, empty-table checks and teardown use shared helpers performing
aligned `read_volatile`/`write_volatile` through raw pointers. Each helper's unsafe
contract establishes a live owned/pinned frame, valid direct-map provenance,
alignment, slot bounds and the required software execution ownership. A raw pointer
does not itself establish any of these conditions. If a future wrapper embeds the
actual entry storage behind Rust references, that storage needs UnsafeCell-based
interior mutability; a reference to an ordinary u64 array is insufficient.

Volatile prevents elision/caching of the specified accesses by the compiler; it
does not waive Rust aliasing rules, synchronize software threads, provide atomic
read-modify-write, or invalidate translations. M3 excludes concurrent software
writers/readers of mutable private entries through execution ownership. Naturally
aligned 64-bit entry loads/stores on the supported x86-64 platform provide whole
entry accesses with respect to hardware page walks; this is a platform guarantee,
not a claim that Rust volatile operations are thread-synchronizing atomics. Keep
each access one aligned u64 operation and verify its generated instruction form.

For the supported four-level, 4 KiB paging configuration, hardware may set Accessed
(bit 5) in present entries at every level, and Dirty (bit 6) in leaf PTEs on writes.
Hardware does not change the frame address, Present, permission, NX or software
ownership bits. Large-page leaves are unsupported in private Spaces. A loaded
entry is a snapshot whose A/D state may immediately become stale; do not use A/D
as ownership or software synchronization state. M3 has no page-aging or dirty-page
accounting consumer and does not promise to retain A/D history after unmapping.

The software update policy is deliberately narrow:

- When descending through an existing present parent, leave its entry unchanged,
  preserving hardware A/D updates. M3 never rewrites an existing present entry
  merely to reassert permissions or ownership. In particular, a volatile
  load/modify/store is not a safe way to preserve concurrently set A/D bits.
- Publish a new parent or leaf only in an absent slot, after fully initializing
  its child table or zeroed frame. Store the entire new entry with its intended
  address/permissions and A/D initially clear. Presence, not incidental A/D bits
  in a nonpresent value, determines whether a mapping exists. Never infer Frame
  ownership from hardware bits.
- Release, rollback and empty-table detachment deliberately replace the complete
  old entry with a nonpresent value, discarding its A/D history. Retain the detached
  frame's unique software owner until the required invalidation completes. No
  in-place permission change, live A/D clearing or mapping replacement is allowed
  by this ABI. A future operation that must preserve hardware updates requires
  an architecture-correct atomic read-modify-write protocol or explicit hardware
  quiescence; interrupt masking alone does not stop page walks.

For live updates, compiler and processor ordering must enforce: initialize new
storage before publishing a present parent/leaf; store the changed entry before
INVLPG or the flushing CR3 reload; complete invalidation before frame return,
reuse, or userspace resumption. Keep the active-root check, entry store and
invalidation in the bounded interrupt-masked section already specified. Architecture
helpers must use inline assembly with memory effects, without `nomem` or `readonly`
options, so the compiler cannot move relevant memory accesses across invalidation.
Do not substitute a Rust compiler fence or volatile store for the architectural
invalidation instruction. Use the x86 paging rules for coherent write-back table
RAM and instruction ordering; no MMIO or non-temporal table writes are permitted.
Allocator lock release/acquire then orders ownership transfer to another CPU;
it does not replace the preceding invalidation. New child-table contents must
also precede any release publication that allows another CPU to activate the root.

For detached entries, hardware may have used old translations between the store
and invalidation. Neither userspace access nor frame reuse is allowed in that
interval. Once the specified invalidation/quiescence completes, neither an old
translation nor an in-flight page walk may access a reused frame through that
mapping. Qualification must check zeroed newly published pages, repeated reuse,
and complete reclamation with A/D bits actually set by guest accesses; source and
generated-code review must check raw access and store/invalidation ordering too.

These requirements follow the [Rust volatile-access contract](https://doc.rust-lang.org/std/ptr/fn.read_volatile.html)
and the [Intel system programming manual](https://cdrdv2-public.intel.com/843836/325384-sdm-vol-3abcd-dec-24.pdf),
Volume 3A sections 4.8 (A/D flags), 4.10.4 (invalidation), and 9.1.1 (atomic
operations). The implementation converts user-copy/destruction to the shared
volatile accessors as required by these contracts.

## VM-001: preemptible retirement

Resolve VM-001 before introducing arbitrary mappings. After pivoting to the
permanent scheduler stack and flushing the old root, move a retired Task onto a
no-allocation intrusive reap queue. Never recursively free its Space from
interrupt_dispatch. A schedulable kernel reaper continuation drains that queue
with interrupts enabled, using the ordinary scheduler's preemption and fairness.
Queue operations hold only a short IRQ-safe lock; all destruction happens after
removing the node and releasing that lock.

Provision the reaper's control record, guarded stack, kernel mappings, run-queue
link and wait state before constructing user processes. Initialization failure is
a reported boot failure. Its permanent resources are excluded from victim Spaces
and from their reclamation baselines. Draining the queue, freeing frames, waking
and scheduling the reaper require no allocations, new mappings, user-memory access
or victim-held locks. Teardown uses bounded stack depth (the four-level hierarchy)
and existing metadata. The reaper never reaps itself or depends on a victim freeing
memory before it can run.

Retired has no transition back to Ready, Queued or Running. Run-queue push/pop
assert their allowed state transitions. Retirement reuses the task's now-detached
intrusive link; publication transfers it once to the reap queue and dequeue once
to the reaper. No list node, completion record or wakeup resource is allocated
during exit. Qualification must drive exit/fault retirement at zero free frames
and verify eventual destruction, not merely a successful exit request.

Use this explicit no-lost-wakeup protocol, with queue and reaper wait state under
one short IRQ-safe reap lock:

1. The running reaper checks/pops the queue under the lock. If empty, it changes
   its wait state to Parking before releasing the lock and entering the scheduler.
2. A producer appends under that same lock. If the reaper is Running it needs no
   wakeup because the reaper will recheck. If Parking, set wake_pending without
   enqueuing the still-executing continuation. If Blocked, claim it as Ready and
   arrange exactly one runnable publication and the necessary destination IPI.
3. After the reaper saves its continuation and leaves its stack/root, the
   scheduler finalizes Parking under the reap lock. It either commits Blocked
   (queue empty and no wake_pending), or claims Ready and arranges runnable
   publication. Only this quiesced continuation may be put on a run queue.
   Enqueue racing with finalization sees either Parking or Blocked under the lock
   and therefore cannot leave queued destruction work with a sleeping reaper.

When committing to park, the reaper retains local interrupt exclusion from its
empty-queue check and Parking transition through release of the reap lock and
entry into the scheduler's park operation. A timer therefore cannot independently
enqueue a Parking continuation before the park operation saves it. No lock guard
is held across the park. Restore the prior interrupt state only when the park
operation resumes, and record Running under the reap lock before checking for
work again. The resumed path must not issue a second park for the same transition.

The following lock-order and publication invariants are mandatory:

1. **No nested reap/run-queue locks in either direction.** No path holding a
   run-queue lock may acquire the reap lock, including selection, enqueue,
   retirement, parking completion and callbacks. No path holding the reap lock
   may acquire any run-queue lock. Finish queue pop/link operations and release
   their lock before inspecting/changing reaper wait state under the reap lock.
2. **Exactly one publication owner.** Only Blocked -> Ready by a producer or
   Parking -> Ready by scheduler parking completion grants a publication claim,
   and both transitions are serialized under the reap lock. A producer finding
   Parking sets wake_pending only. A producer finding Ready appends work only;
   it cannot claim or publish the reaper. The claimant receives one exclusive,
   non-copyable publication token. Consuming it performs exactly one Ready ->
   Queued runnable publication under the destination run-queue lock. Distinguish
   this Task scheduling state from the reap-lock-protected wait state: the latter
   remains Ready during publication, queueing and selection until the resumed
   reaper records Running under the reap lock before checking for work again.
3. **A claim cannot disappear between locks.** The token carries the saved,
   quiescent continuation and chosen destination. The claimant keeps local
   interrupts masked from the Ready claim through release of the reap lock,
   acquisition of the destination run-queue lock, and completed publication.
   There is no allocation, cancellation, fallible operation, early return,
   blocking call or context switch in this interval. Contention can only be on
   the bounded run-queue critical section; invariant 1 excludes a reverse wait
   on the reap lock. Only after consuming the token and releasing the run-queue
   lock may the claimant restore interrupts and finish any required wake IPI.
4. **Quiescence precedes visibility.** A producer can claim only Blocked, which
   already denotes a saved continuation off its former CPU's stack/root.
   Scheduler parking completion can claim only after reaching that same
   quiescent point. The destination sees the runnable link only after the
   publishing run-queue release unlock and an acquire-locked pop. It cannot
   select a Parking or merely claimed task; the continuation contents and
   Ready -> Queued transition are published together. After that unlock, the
   publisher accesses no reaper Task/stack state; a remote CPU may already run it.

The ordinary scheduler park transition is the only atomic sleeping boundary;
callers do not sleep with a spinlock guard or preemption guard held. Test enqueue
at each parking and claim-to-publication boundary, including simultaneous producer
and parking completion attempts. Assert one token/one runnable link, and require
publication to complete even when the destination queue is contended. Inspect all
run-queue lock scopes for invariant 1; tests alone cannot establish lock ordering.

The reaper is an ordinary schedulable kernel continuation with saved kernel trap
and register state. Timers can suspend it during destruction and run unrelated
work; resumption continues the traversal rather than restarting it. Reap-queue
locks cover link/state changes only; allocator locks cover one frame return only.
Qualification must observe an actual involuntary switch with kernel RIP inside
a large destruction operation and another workload progressing before completion.

Failed private construction uses the same retirement item and destruction path.
Allocate and initialize the task's retirement shell before acquiring a Space,
stack or image resources; represent each not-yet-acquired resource explicitly.
On failure, consume that unpublished owner through Constructing -> Retired and
publish to the same reap queue; it has no runnable continuation or CPU root to
quiesce. An allocation failure before even acquiring the shell owns no process
resources and returns directly. Resource acquisition must transfer ownership to
the shell or a temporary RAII owner exactly once. Unwinding a temporary owner is
preemptible; the shell's destructor handles missing resources and populated partial
hierarchies through the same ownership-aware teardown as normal exit. No failed
constructor can publish a runnable half-process. Tests must await reap completion
between failure injection points before comparing frame baselines.

Keep logical task exit separate from completed reclamation. Only after freeing
all victim mappings, metadata, private tables, stack and control storage does the
reaper publish completion through a release-ordered counter/token whose storage
outlives the victim. Waiters use acquire ordering and never poll a freed Task.
Frame-baseline assertions wait for this completion and account for all outstanding
constructors/reap items, rather than relying on LIVE reaching zero. Teardown must
remain preemptible and reach completion under allocator pressure.

Focused qualification must cover normal syscall exit, invalid syscall return,
terminating user fault, and every partially initialized constructor state through
this path. Assert that each retired identity is destroyed once and never selected
again. Exercise each producer/parking ordering with controlled qualification
barriers, observe reaper preemption during a large teardown, and verify queue drain
at zero free frames using only the already provisioned reaper resources. These
checks validate the proposed invariants; none is claimed to have run yet.

BOOT-001 remains open and is due before M5. Do not mark VM-001 closed merely by
updating this proposal; independent review must validate its implementation.

## Implementation increments and validation

1. Introduce the preemptible reaper and retirement completion accounting. Build
   and lint affected Rust; run focused population/teardown, idle-wakeup,
   preemption and allocation-exhaustion guest regressions, then commit locally.
2. Add tested pure range/permission/placement logic, fallible region ownership,
   transactional population/release and syscall integration. Exercise injected
   allocation failure at every metadata, table and leaf allocation point; verify
   exact frame-baseline recovery, reservation preservation and zero reuse.
3. Add the normal CPL3 allocation demonstration and qualification payloads for
   permissions, isolation, stale released addresses, overflow, invalid ranges,
   protected boot regions, virtual exhaustion and physical exhaustion. Assert
   real guest output; host tools only observe and record it.
4. Run rustfmt, all configured Clippy variants, a normal full-system build, the
   milestone console/framebuffer demonstration, and selected 1-CPU low-memory and
   4-CPU SMP/high-placement regressions. Inspect complete diffs and commit all
   intended implementation, tests, contracts and handoff evidence locally.

Test release/reallocation and termination after large mappings while independent
processes keep progressing. Verify invalid/reserved/NX/RO accesses terminate only
the offending process. Test allocation failure without depending exclusively on
injection. Preserve prior splash-to-text, framebuffer/serial and A/B/C behavior.

### Explicit SMP concurrency stress case

Run on at least four CPUs, with both normal and deliberately pressured physical
memory. Repeatedly allocate, touch, release, and reallocate regions in a migrating
process while independent processes simultaneously allocate/release their own
regions. Request migration only through qualification scheduling controls; all VM
operations use the production syscalls. Force timer preemption during allocation,
release, rollback and reaping, including migration while a VM syscall is suspended.
Churn short-lived processes with unreleased regions alongside these long-running
workers. Mix successful allocations and expected -12 failures, then release held
pressure frames and require resumed successful progress.

Verify all of the following with guest assertions and recorded evidence:

- **No stale translations:** test accesses on every page with distinct generation
  and per-process patterns before release; reallocation at reused virtual addresses
  must expose zeros before new writes. Sacrificial probe processes each warm their
  own translation on one CPU, release after migration, migrate again, and access
  the released address before any replacement mapping exists. They must fault
  locally. Arrange physical-frame reuse by another process and verify its pattern
  stays intact.
- **No ownership corruption:** validate all surviving processes' patterns while
  other frames are reused; instrument qualification allocation/free ownership to
  catch duplicate ownership, double return and freeing a still-referenced table.
- **No leaks:** stop producers, release pressure storage, wait with acquire ordering
  for every retirement completion, then compare exact managed-frame baselines.
  Include partially constructed processes and injected population failures.
- **No unexpected serialization:** record switches/preempted VM continuations and
  per-CPU progress while another process remains inside a long VM operation.
  Capture overlapping vCPU execution during those VM phases using host runtime
  evidence, with short/non-console-dominated iterations. Audit that only bounded
  allocator and scheduler critical sections are shared; serial output alone does
  not prove concurrent VM progress or acceptable lock scope.
- **No pressure hangs:** use bounded guest progress/completion expectations and a
  distinct host timeout. At zero available frames, release and retirement must
  still run, ordinary allocation must return -12, unaffected work must progress,
  and allocation must recover once storage is returned. Report timeout separately
  from assertion failures and missing evidence.

These are design requirements; executed results are recorded separately in the
implementation handoff. A single CPU run remains the preemption/pressure control;
it cannot prove cross-CPU overlap.

No physical ThinkPad is attached to this workspace. Record physical preservation
as unverified until actual machine testing is supplied; QEMU does not qualify it.
Independent review owns acceptance, integration, annotated milestone tag and
remote publication. Implementation stays local.
