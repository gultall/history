# Gultall foundational architecture

Status: F1–F5 approved 2026-11-07, with F5 scoped to M0 checkpoints. Consolidated 2026-11-07. Later amendments require the explicit approvals recorded below. M0 implementation authorized by the founder on 2026-11-07; concrete contracts are recorded in [M0-IMPLEMENTATION.md](M0-IMPLEMENTATION.md).

[Vision](../VISION.md) and [milestones](../milestones/README.md) remain authoritative. This document is the canonical foundation and decision record; [M0 implementation specification](M0-SPEC.md) defines the implementation handoff and qualification evidence. [The initial assignment](M0-PREP-AGENT.md) describes the architectural role, not an additional design authority.

Approval applies to the decisions explicitly marked approved. The contracts below consolidate those decisions and their engineering consequences; consolidation does not assert fresh founder approval of every detail. Proposed changes to milestone scope remain marked separately. The original handoff items are listed in the specification; their concrete implementation resolution is recorded in M0-IMPLEMENTATION.md.

## Scope and subsystem boundaries

M0 establishes boot ownership, memory management, isolated execution, concurrent preemptive scheduling, synchronization, and diagnostics. Its linked-in payloads are disclosed scaffolding until M10. M1–M6 constrain memory ownership, framebuffer handoff, thread lifetimes, and failure contracts now. Future VFS, graphics, security, storage, and virtualization implementations are outside this document's scope.

| Component | Responsibility and boundary |
| --- | --- |
| Boot adapter | Validate the native UEFI handoff record, track physical reservations, and reclaim retired transition resources. |
| x86-64 platform | CPU discovery, descriptors, entry/return paths, architectural context, interrupts, local timers and IPIs. Keep register layouts behind this boundary. |
| Physical and virtual memory | Own frames, mappings, reservations, permissions, and reclamation; expose fallible operations. |
| Tasks and scheduler | Own process/thread lifecycles, runnable membership, CPU assignment, and context-switch coordination. |
| Synchronization | Define preemption/interrupt guards, lock ordering, and atomic waiting/wakeup contracts when used. |
| Diagnostics | Provide bounded serial output and emergency reporting without controlling unrelated kernel execution. |

The M1 framebuffer implementation and mirrored console contracts are recorded in
[M1-IMPLEMENTATION.md](M1-IMPLEMENTATION.md). M1 physical boot was subsequently
founder-confirmed and accepted in `milestone_01:MILESTONE_REVIEW.md`. The M2
splash reuses that aperture and diagnostic sink; its boot-only ownership and
transition are recorded in [M2-IMPLEMENTATION.md](M2-IMPLEMENTATION.md). M2 physical
validation was founder-confirmed at `milestone_02:MILESTONE_REVIEW.md`.
The founder approved the revised [M3 design](M3-DESIGN.md) for implementation;
[its concrete contracts](M3-IMPLEMENTATION.md) cover live private VM operations,
root/TLB ownership and preemptible retirement. M3 was independently accepted in `milestone_03`. The founder approved the
[M4 focused design](M4-DESIGN.md) on 2026-11-08, including process-local termination
on demand-fault allocation exhaustion; M5 retains commitment accounting and its
stronger OOM demonstrations. [M5 implementation contracts](M5-IMPLEMENTATION.md)
make the existing eager mode's full-backing guarantee explicit, account dynamic
commitments, and reclaim loader RAM after all-CPU ownership acknowledgement.
These refine existing contracts without changing the accepted allocation ABI or
process-local OOM policy; implementation acceptance remains independent.
The founder approved the revised [M6 design](M6-DESIGN.md) on 2026-11-08,
including thread lifecycle, anonymous rights-bearing handles, terminal mutex
abandonment, shared-Space synchronization and cancellation safe points.
[M6 implementation contracts](M6-IMPLEMENTATION.md) specify the ABI, parking
publication ownership, preemptible retirement and the mandatory-flush activation
protocol replacing the former sole-continuation VM/TLB proof. Implementation
acceptance and ThinkPad qualification remain independent.

M7 extends the accepted anonymous typed-object/handle and parking mechanisms
with counting semaphores; [M7 contracts](M7-IMPLEMENTATION.md) record descriptor,
count, FIFO grant, lifetime and cancellation behavior. No named-object or
cross-process IPC contract is introduced. Implementation acceptance is pending.

M8b extends M8a's approved directory mechanism to mutexes and semaphores without
new syscall layouts. [M8b contracts](M8b-IMPLEMENTATION.md) replace process-local
synchronization state with per-object conditions, thread ownership locks and
park-lock cancellation/admission interlocks. Retirement permanently closes
ownership admission before draining/abandoning mutexes and publishing completion.
Named opens share state and preserve rights ceilings; discovery teardown does not
revoke live peer objects. Independent milestone acceptance remains pending.

M8c extends endpoint messages with copy-style rights-reducing handle attachments.
[Its contracts](M8c-IMPLEMENTATION.md) define send-funded batch ownership, atomic
receiver-table publication, queued RECEIVE grants and binding-free exports.
A preemptible graph transaction rejects queued endpoint retention cycles;
zero-reference endpoints retire through an allocation-free iterative worklist.
No process-table/endpoint lock nesting, new spawn API or tracing collector is added.
Independent review and physical qualification remain separate.

The founder approved splitting M9 into three independently accepted milestones:
M9a supplies the fallible kernel object allocator without VFS dependencies; M9b
supplies the VFS namespace and ramfs tested through production kernel interfaces;
M9c integrates process contexts, handles, syscalls, wrappers and the real userspace
filesystem demonstration. M9a follows accepted M8c. After accepting M9c, the
founder added M9d for slab-backed IPC objects and handles; M10 now follows
accepted M9d. See [ALLOC-001](../qualification/debt/ALLOC-001.md).
The [M9a allocator design](M9a-DESIGN.md), [M9b VFS design](M9b-DESIGN.md)
and [M9c userspace design](M9c-DESIGN.md) record each part's proposed contracts
and validation. Subdivision approval does not itself approve all architectural details
or waive any part's implementation, independent review or physical qualification.

M9a's local [allocator implementation](M9a-IMPLEMENTATION.md) supplies per-class
slabs, private release tokens, fallible typed owners, and explicitly segmented
large buffers. It shares the physical allocator's thread-context restriction,
reclaims empty backing outside bookkeeping locks and introduces no public syscall
changes. Independently accepted under the founder's M9a QEMU-only validation
exception; see [the review](../MILESTONE_REVIEW.md).

M9b's local [VFS/ramfs implementation](M9b-IMPLEMENTATION.md) supplies explicit
namespace/access contexts, slab-backed retained locations and shared memberships,
prepared directory transactions, separate mount topology protection, and sparse
owned file pages. Guest tests use these production interfaces without process
filesystem syscalls. Independently accepted as conformant with observations under
the founder's M9b QEMU-only validation exception; see [the review](../MILESTONE_REVIEW.md).
No physical qualification is claimed.

The founder approved replacing unapproved M11 with M11a (VFS device nodes and
single-argument ioctl), M11b (virtio keyboard source files) and M11c (userspace
line input), and adding M12d seats/init integration on 2026-11-12. M12a follows
accepted M11c; M13a follows accepted M12d. See the [staged design](M11-DESIGN.md)
for staged contracts and mandatory preimplementation review gates. The founder
subsequently approved M11a sections 3.1–3.5, including transaction refinements,
for implementation on 2026-11-12. Later-stage details remain proposals.
The local [M11a implementation](M11a-IMPLEMENTATION.md) uses an explicit ramfs/device
instance backend and common namespace nodes; retained open instances and a shared
device lifecycle condition integrate blocking record streams with VM-guarded
per-record commits. Independent milestone acceptance remains pending; accepted
executable history remains M10.

Initially build one statically linked kernel. Introduce objects, VFS, devices, and services at their first concrete consumers rather than creating empty frameworks.

M12b establishes the [system time policy](TIME-POLICY.md): UTC hardware RTC
interpretation and America/Denver local presentation with DST. It records the
M13a wall-clock, M43c timezone configuration and M61a installer obligations without
adding clock facilities early. Monotonic deadlines remain independent of civil
time and local presentation.

## Requirements review and proposed dependency allocations

The modular monolithic Rust kernel, genuine SMP, conventional filesystem, early userspace graphics, and one designated physical target form a coherent direction. No product goal needs removal. Demonstrations alone are insufficient acceptance tests; each milestone needs negative, teardown, exhaustion, and concurrency cases appropriate to its mechanisms.

The following recommendations do not amend the approved milestones. F5 approves only the M0 checkpoints; other scope or sequencing changes require founder review before the affected milestone:

| Issue | Recommendation and approval timing |
| --- | --- |
| M0 combines boot, memory, isolation, SMP, and preemption | Keep M0's contract, but review boot/memory, isolated execution, and concurrent preemption as separate internal checkpoints. None alone completes M0. Approved under F5. |
| M4 demand faults can exhaust memory before M5 defines recovery | Specify process-local fault failure at M4; M5 adds commitment accounting and stronger demonstrations. Founder approved this clarification on 2026-11-08; see M4-DESIGN.md. |
| M6 demonstrates multiple userspace threads without a thread lifecycle milestone | Add creation, exit, join, stack ownership and shared-address-space teardown to M6 prerequisites. Kernel locks and scheduler waits already belong where first needed in M0. Founder approved the M6 prerequisites on 2026-11-08; see M6-DESIGN.md. |
| M12a init and M13a shell need process creation before pipes arrive | The founder explicitly assigned the native spawn API and selected startup handle grants at equal or reduced rights to M12a; see its milestone contract. M13a reuses that API and supplies the wait, exit-status, argument and standard-stream behavior needed for shell execution, without process environments. M13b introduces process environments through spawn/startup and runtime APIs without shell support; M13c adds shell assignment/export/unset, variable expansion, `printenv`, and `PATH` lookup. The founder approved this subdivision on 2026-11-14; each part is independently accepted before M14. Shared TrueType rendering belongs in M19a, Terminal/PTY behavior in M19b and graphical Terminal ANSI escape support in M19c; M31d adds pipeline composition and redirection. |
| M9c paths precede M31b navigation utilities | Working-directory semantics belong to M9c. The founder approved basic shell `cd`/`pwd` and basic `cp`/`rm`/`mkdir`/`rmdir` for M13a on 2026-11-14. M31b adds `pushd`/`popd`, `mv`, and richer file utilities. |
| Spawn environment snapshot backing | The kernel packs validated entry bytes in a shared segmented buffer per spawn. A radix index resolves each stored offset without walking earlier entries. The temporary linked name index is sorted and released before constructing the child; serialization writes directly from packed segments to child startup storage. |
| M31c job control precedes M31d pipelines | M31a compares extending the C shell, integrating a third-party shell, and rewriting the shell in Rust. M31b delivers navigation and aliases on the chosen shell. The review must account for native process and console authority, compatibility prerequisites and the later pipeline work. The selected job model must extend to pipelines in M31d and to job suspension and resumption in M31g. See [M31c job membership and console routing](M31c-IMPLEMENTATION.md). |
| M31g job suspension uses scheduler quiescence | The active console route can stop its whole job. The original lender observes the stop after admitted threads reach safe boundaries and input has returned. The job retains streams, membership and completion. Foreground resume restores input before admitting execution. See [M31g job suspension](M31g-DESIGN.md). |
| M31d process streams and pipelines | Native spawn can bind independent standard streams to retained file or pipe objects or inherit a parent binding. A private Rust shell invocation supervises ordinary peer stages under the existing console job. Each pipe uses per-object synchronization and closes by directional ownership. [Implementation](M31d-IMPLEMENTATION.md) |
| M48a runtimes and executable dispatch | Signed-in callers can launch signature-matched packages through a native ELF with a private immutable input view. Lua, QuickJS and MicroPython run as ordinary programs. [Implementation](M48a-IMPLEMENTATION.md) |
| M31e scripts and session startup | The Rust shell reads regular files and evaluates each command list using the native process, job and stream contracts. Native spawn handles one shebang hop to a VFS ELF interpreter. Init's one-shot after-startup service provides the single-user login boundary. M32b launches login actions under the session identity established by M32a. [Implementation](M31e-IMPLEMENTATION.md) |
| M31h shell expansion and stderr | Pathname expansion uses ordinary VFS enumeration while preserving quote information. Command substitution executes the same evaluator and captures its standard output into an unnamed ramfs file. Stderr uses the existing independent binding. Native append selects EOF under the backend write gate for each staged chunk. [Implementation](M31h-IMPLEMENTATION.md) |
| M16/M17 require buffers shared safely across processes | Add bounded mappings, ownership, completion and peer-death behavior there; do not assume message IPC alone provides shared memory. |
| M20 needs both built-in physical pointers | The captured target has an I²C HID ELAN trackpad and an i8042 AUX Elan TrackPoint. Qualify the trackpad first, then the TrackPoint, through the common input/seat interfaces. USB mouse support is not a substitute; M27 retains USB mass-storage/root qualification. See [hardware evidence and questions](THINKPAD-HARDWARE.md#m20-graphics-and-built-in-pointers). |
| M24 persistence is a large integration risk | Split qualification into block write/flush, defined filesystem writes, then interrupted-write recovery. Reject unsupported ext4 features explicitly; do not silently write a convenient subset of arbitrary ext4 volumes. Evaluate implementation and license before committing. |
| Read-only root at M28, machine configuration, and user preferences | The [Gultall filesystem layout](fs_layout.md#configuration-and-service-definitions) defines the configuration layers and their writers. |
| M32a local accounts | The first ordinary account is the machine owner. The built-in privileged identity is Administrator, disabled by default. |
| Authentication at M32a precedes general ACL enforcement M33 | Credential store protection and privileged identity transitions must exist in M32a; permissive file access cannot expose credentials. |
| Networking/toolchains have hidden prerequisites | Scope libc/runtime, time, entropy, certificates/TLS, sockets and subprocess support before M46–M52. HTTPS Git requires trustworthy time, trust roots and credential handling. Do not defer all entropy until networking. |
| M58b A/B changes earlier partition layout | Reserve a migration strategy at M28/M30; do not promise that the initial two-partition layout already supports A/B. |
| M44 power reporting is late | Efficient idle and essential interrupt/platform handling start at M0; firmware battery reporting/AML support can arrive later. |

M1–M3, M7–M12, M14–M18 and M21–M23 otherwise have sensible ordering given these prerequisites. M25a needs built-in boot-volume drivers or a defined initial image that can load those drivers before the root volume is available. M25b adds an optional writable virtio-fs host export as a separate VFS mount on QEMU. M26–M30, M33–M45, and M54a–M62 are viable subject to hardware and preceding interface qualification. M45a qualifies USB storage hot-plug across three filesystem families. M45b qualifies USB HID keyboard and mouse hot-plug. M45c adds USB 2.0 and SuperSpeed hubs, and M45d adds USB Attached SCSI. M45e moves firmware handoff and DMA ownership into shared PCI/IOMMU code, M45f adds concurrent NVMe commands and queues, M45g qualifies installation and operation on VMware and VirtualBox, and M45h extends runtime AML firmware operations. The ThinkPad awake-idle power follow-up is unassigned debt in [POWER-003](../qualification/debt/POWER-003.md). M52 now has separate review checkpoints for outbound SSH and file transfer (M52a), Git over SSH (M52b), and inbound SSH login (M52c). M61a covers partitioning, installation and identity provisioning. M61b adds boot chaining when Gultall is installed alongside an existing Linux system. The founder-approved 2026-11-15 reordering and 2026-11-16 M15 subdivision place QEMU init and shell at M12–M13c, ThinkPad shell/clock integration at M14, text-terminal ANSI support at M15a, command definitions/plain manuals at M15b, rich rendering at M15c, paging at M15d and proper console/input handling at M15e, with QEMU-only acceptance permitted for M15b/M15c and QEMU plus ThinkPad approval required for M15d/M15e; M15a retains its physical qualification. M19a adds shared TrueType rendering, M19b adds Terminal, M19c adds ANSI escape support, and M19d improves software-composition responsiveness. M20 integrates the graphical desktop on hardware and requires both built-in pointers. Later milestone numbers remain unchanged. Networking's late position delays daily usefulness but is not a technical contradiction; revisit after the early desktop works.

## Approved foundational decisions

| ID | Accepted choice | Alternative and consequence |
| --- | --- | --- |
| F1 — superseded by M44d | Earlier releases used a pinned Limine loader. M44d uses a native Rust UEFI loader and a versioned handoff. | The native loader lets Gultall build sparse BSP and AP page tables before kernel entry. |
| F2 — approved | Limited NT-inspired typed objects and per-process rights-bearing handles, supporting both anonymous and named objects through scoped object directories | Anonymous-only objects require a separate rendezvous service. Kernel naming adds publication, cleanup and name-squatting concerns, but gives independently launched processes a common discovery mechanism. No universal hierarchy for internal resources is required. |
| F3 — approved | Native, versioned x86-64 syscall ABI; static ELF userspace initially; spawn-based process model | POSIX compatibility remains a library/project later. Adopting Linux ABI/fork now adds unrequested compatibility and VM semantics. No permanent prohibition on fork. |
| F4 — approved | Per-CPU round-robin queues with a generally preemptible kernel and explicit, short non-preemptible regions from M0 | Supersedes the initially non-preemptible kernel proposal. Requires preemption-safe locking, CPU-local access and context switching immediately; avoids dependence on voluntary rescheduling points throughout ordinary kernel code. Does not require reproducing NT IRQLs. |
| F5 — approved for M0 | Review M0 through boot/memory, isolated execution, and SMP/preemption checkpoints without changing its completion contract | Later milestone dependency amendments remain subject to separate review; this approval does not resolve deferred architectural questions or authorize implementation. |

F1–F5 are approved within the scope recorded here. The founder subsequently authorized M0 implementation; this does not approve later milestone amendments. Later milestone dependency proposals remain subject to separate review. Secure Boot support is deferred; initial physical qualification requires a founder-approved firmware setup allowing the image to boot. This is not a claim that the target currently has that configuration.

## Foundational contracts

### Fallibility and ownership

Cross-subsystem interfaces expose failure wherever foreseeable requirements imply it, even when an initial implementation always succeeds. Define ownership and cleanup on failure together with the success contract. Allocation, access, capacity, device, cancellation, and lifecycle errors belong only where relevant; no exhaustive hypothetical error framework is required. Ordinary operations must not acquire hidden infallible dependencies that force extensive replacement at the next milestone.

### Boot and processor ownership

The native boot record carries physical memory extents, owned allocations,
the selected GOP framebuffer, ACPI and SMBIOS references, boot options, and the
EFI boot partition identity. The loader gets the final firmware memory map,
exits boot services using its key, and loads the sparse BSP page tables. The
kernel validates the versioned record and starts APs discovered in MADT through
a low-memory INIT/SIPI trampoline. Each AP installs its own stack and
descriptors and acknowledges the runtime root before the BSP retires its
transition resources. See [M44d](M44d-DESIGN.md) for the address-space
partition, temporary slots, and CPU and device retirement rules.

Discover CPU topology from validated ACPI processor/APIC records. Keep hardware IDs separate from dense kernel CPU indices. Each CPU validates the supported feature baseline and installs its own GDT/TSS, guarded stacks, IDT, syscall state, timer, and scheduler state before publication as online. Use explicit startup states and bounded waits. Report discovered and online counts separately; failure to online a supported CPU fails M0 qualification. Never recycle startup resources while a delayed CPU could still access them. No CPU hotplug is required in M0.

### Physical and virtual memory

Memory uses 4 KiB base pages and four-level paging initially, with explicit physical/virtual address types. Manage usable ranges rather than indexing enormous sparse physical holes. Reserve kernel, boot data, modules, firmware, MMIO and allocator metadata before exposing free pages. Bootstrap metadata comes from checked boot-memory reservations sized from the actual map. Runtime allocation is fallible, including task IDs, queues, page tables and reference-counted objects; ordinary Rust allocation APIs that abort on OOM cannot silently underpin fallible operations.

Track frame ownership separately from mapping references. Zero memory before exposing it to another process. Page-table construction and process construction are transactions: retain ownership of unpublished resources until success; unwind every partial allocation on failure. A short lock protecting allocator metadata is acceptable, but allocation must not require a global execution lock.

The address-space layout defines disjoint user mappings, guarded kernel stacks, the kernel image, and explicit supervisor regions for frame metadata, owned objects, temporary frame access, and devices. Ordinary RAM and MMIO mappings require appropriate, consistent cache attributes; the physical allocator must never treat a framebuffer or device aperture as free RAM. Record reserved virtual regions separately from resident frames so M3–M5 can add reservation, demand population, and commitment without changing address-space ownership.

Each process owns its user address space; each thread owns a kernel stack with guard page and saved execution state. Map user text read/execute and data/stack read/write non-executable; kernel mappings are supervisor-only and never user writable. Kernel text is read/execute, with writable kernel data mapped NX. Validate supported CPU features, including NX, before use. Disable user I/O privileges. Eagerly preserve the supported architectural floating-point/SIMD state on switches; do not leak register state. Unsupported extended state must remain disabled.

### Process and thread lifetimes

M0 may use one initial thread per process. M6 introduces shared-address-space threading, but address-space lifetime must already be distinct from thread lifetime. Exiting threads cease execution before their stacks or page tables are reclaimed. Cross-CPU removal requires acknowledged quiescence. Future unmap/protect operations require TLB invalidation on every relevant CPU before page reuse; no assumption that a local CR3 reload flushes remote state.

Construct processes and threads privately, then publish only fully initialized objects. Runnable queues and executing CPUs hold explicit lifetime references. Thread state progresses through construction, runnable/running, and exiting/dead states; blocking states are introduced when exercised. Queue membership and execution ownership change atomically under the scheduler's protocol. An exiting thread switches to another stack before a reaper releases its stack. A process address space remains alive until threads, active CPUs, and in-flight accesses no longer reference it. Avoid strong process/thread reference cycles.

Removal from the active-address-space CPU set and TLB invalidation must interlock with context switch and migration. A CPU entering an address space must observe the current mapping generation or invalidate before use; removing a CPU from a snapshot alone is not proof of quiescence. Page reuse waits for the necessary acknowledgements. IPI handlers must not acquire a lock held by the initiating CPU while it waits for them. M0 must implement safe address-space teardown; live unmap/protect semantics are required when introduced at M3.

### Userspace entry and syscall boundary

Syscall convention: SYSCALL entry, RAX number, arguments RDI/RSI/RDX/R10/R8/R9; return nonnegative value or documented negative error in RAX, RCX/R11 clobbered. Use fixed-width C-compatible structures with size/version fields when extensibility is needed. Do not expose Rust layouts or kernel pointers. M0 provides console_write and exit; unknown calls return an error. Use a checked IRETQ return path initially. Validate canonical user ranges, overflow and access rights; copy through fault-contained accessors while mappings are stable. No direct formatting of untrusted pointers. Limit each console transfer by a documented per-call bound, returning partial counts, rather than holding locks for arbitrary lengths.

The kernel starts the Rust `/bin/init` through the ordinary ELF loader with the
M28c startup record and grants. Init's main continuation owns service
configuration, the job table, and the desktop lifecycle. A separate worker
handles requests for the existing power-transition syscall.
[Init implementation](M28d-IMPLEMENTATION.md)

The entry path must establish a trusted kernel stack and CPU-local context before enabling interrupts or invoking Rust. Define nested exception/NMI handling for the entry and exit windows, sanitize user return state, and preserve complete interrupted continuations. User-copy helpers must distinguish recoverable access faults from kernel bugs. Mapping stability must use references/pins or suitable thread-context synchronization, never a spinlock held across a potentially faulting access. Kernel use of SIMD must either be prohibited by the build or covered by an explicit state-ownership protocol; saving user state only at ordinary switches is insufficient if kernel code can overwrite it earlier.

M41a adds native FS base to the x86-64 saved continuation. The frame
follows CPU/queue ownership across blocking and migration, including a
kernel continuation nested inside an in-flight syscall. `tcb_set` edits
only the calling thread's outer return frame. It requires a user base
or zero and does not access that memory. Kernel Rust does not use
FS-relative TLS. New threads begin with a clean base. A static ELF's
`PT_TLS` is interpreted by the hosted runtime using its existing load
segments. [M41a hosted C](M41a-IMPLEMENTATION.md)

### Interrupts, scheduling, and idle

Native relative sleeps use the process deadline service. Sleep parks at a
job boundary without VFS or VM guards. Deadline delivery or cancellation
wakes the owning continuation, which removes its timer before returning.
[Sleep ABI](SYSCALLS.md#call-64--nanosleep)

Private futexes use process-local buckets and intrusive task slots. The
waiter takes a resident VM pin before its bucket and registers its park under
the bucket lock. It drops both guards before blocking. Wake detaches selected
waiters under the bucket and publishes runnable continuations after dropping
it. The same completion deadline service wakes timed waits through each
task's inline timer slot. [Futex ABI](SYSCALLS.md#call-65--private-futexes)

Per-CPU run queues own runnable-thread links; a thread can be running on only one CPU. Transfer queue ownership under a documented ordered pair of queue locks. Allocate before acquiring scheduler locks. Reschedule IPIs wake remote CPUs. Atomic idle entry must close the check-for-work/sleep race. Each CPU has its own timer interrupt and accounting. A serial lock protects only the output device, never scheduler or VM execution. Interrupt handlers do not block or allocate; maintain explicit interrupt-safe spinlock guards that restore prior interrupt state. Sleeping wait queues must atomically register a waiter and release the condition lock to avoid lost wakeups. Document ordering, interrupt context and whether each operation can sleep.

Local timer calibration needs a validated platform reference and a bounded failure path; do not assume an invariant, synchronized TSC merely because the processor is x86-64. Timer accounting and deadlines are monotonic and independent of the later wall clock. Specify interrupt vectors, routing/masking, acknowledgement, and exception-stack ownership in the implementation handoff. Enable only interrupt sources with installed handlers; unexpected interrupts produce bounded diagnostics and appropriate containment.

Idle entry must interlock with enqueue and remote wakeup: publish idle intent, recheck runnable work with the required local interrupt exclusion, and use an architecture-correct enable-interrupt-and-halt sequence. Producers publish work before sending a wake IPI. A wake arriving immediately before sleep must not leave the CPU asleep with runnable work. Periodic timers are acceptable initially; persistent idle polling is not.

Ordinary kernel thread execution, including syscall execution, is preemptible from M0. Timer interrupts and reschedule IPIs may cause a context switch on interrupt return when the interrupted context permits it; kernel mode alone never suppresses scheduling. Preserve the full interrupted kernel continuation as well as user state. Scheduler internals, interrupt handling and explicitly guarded atomic regions suppress thread preemption. Track nested suppression and pending rescheduling explicitly; honor a pending request on leaving the outermost protected region when interrupt/context state permits. The context-switch path must transfer this bookkeeping correctly between threads and CPUs.

### Synchronization and execution context

Spinlock acquisition disables local thread preemption before attempting acquisition and restores the prior nesting state only after release. Locks shared with local interrupt handlers also mask the relevant interrupts and restore the prior interrupt state. Disabling preemption alone does not exclude interrupts or other CPUs. Guards must not migrate, escape their scope or survive a context switch; define their Rust ownership properties accordingly. CPU-local references require a migration/preemption guard for their entire use. Non-preemptible regions must be short and bounded, and must not block, access potentially faulting user memory or perform general allocation. Review worst-case lock hold time; full preemption does not make long critical sections acceptable.

Blocking I/O submits an owned request, atomically checks completion/registers its waiter and releases synchronization before sleeping. Interrupt completion records state and wakes waiters; deferred work that may block runs in thread context. Asynchronous submission uses the same request lifetime and completion rules without blocking the submitting thread. Cancellation or process exit cannot release buffers still owned by hardware. No thread may sleep while holding a spinlock, with preemption explicitly disabled, or in interrupt context. The scheduler's internal atomic transition into sleep is the narrow implementation exception, not a caller permission to block in atomic context. Specific device and I/O mechanisms arrive at their first consumer; these constraints apply from their introduction.

### Diagnostics and failure containment

NMI/panic diagnostics cannot wait indefinitely on a lock held by an interrupted CPU. Fatal bootstrap failure prints a diagnostic and halts safely; ordinary runtime allocation failures return errors, and user faults terminate the offending process while survivors continue. On system boots, a bounded fault queue feeds the init-supervised crash daemon and its persistent data-volume history. [Fault ownership, storage and loss reporting](M38b-DESIGN.md)

### Object and hardware evolution constraints

Typed handles contain granted rights and a stable reference; closing drops that reference. Stale IDs must not refer to newly allocated objects (generation exhaustion retires a slot). Avoid reference cycles. Naming never grants authority: lookup checks credentials and the eventual sandbox ceiling; delegation cannot increase rights. Internal pages and scheduler links need not be public objects. M0 need not implement a generic handle manager for its two syscalls.

Later security design remains open: specify owner/tag/world matching, allow/deny precedence, inheritance, deletion/rename rights, administrative bypass and open-handle revocation before M33. Sandbox design must address descendant lifetime, resource charging, inheritance, delegation and revocation before M56a; reserve an authority context in process interfaces without implementing the whole policy now. Ordinary sessions use the full namespace. Ext4 ACL representation requires explicit native metadata and interoperability decisions, not an assumption that POSIX ACLs express Gultall semantics.

Hardware boundary separates discovery, MMIO/PIO, IRQ routing, DMA mappings and device ownership. Start with ACPI topology and local APIC timer/IPI support; verify CPU/APIC IDs without assuming dense numbering. DMA memory must eventually have explicit pinning, addressability and completion ownership. Avoid treating CPU physical addresses as universal device addresses. Preserve firmware tables needed for future ACPI. VM hosting later needs owned guest pages, per-CPU virtualization state and interrupt routing; none requires building a hypervisor in M0.

## Approved F2: anonymous and named kernel objects

Hosted C opts into native open-description cursors when opening files and
directories. A descriptor table slot owns a reference and a close-on-exec
flag. Duplicates and explicit child grants retain the same native cursor,
while independent opens have separate cursors. The runtime snapshots its
table, applies spawn actions to private references, and passes only the
resulting descriptor map to the kernel. The child CRT adopts those handles
before constructors and relinquishes the redundant native standard bindings.
Native programs launched by the same path still get the ordinary startup
record and native standard stream interface.

Both forms use the same typed objects, rights-bearing handles and lifetime rules. Creating an anonymous object returns a handle. Threads share their process handle table; a parent explicitly grants selected handles at process startup, and IPC can transfer handles with equal or reduced rights. Copying a numeric handle value between processes conveys no authority.

Named mutexes, semaphores and IPC endpoints support rendezvous between independently launched processes. Names live in explicit directory objects with system and session scopes, not an unrestricted global name pool. Callers receive authorized directory handles through startup or delegation; opening a name returns an ordinary object handle. No userspace service directory is required solely to discover these objects.

- Creation and lookup provide separate atomic create-exclusive and open-existing operations, with object-type checks. Do not silently open a pre-existing object when exclusive creation was requested.
- Publication requires directory authority. Lookup checks directory traversal, object permissions and the process's sandbox authority once sandboxing is introduced. Knowledge of a name alone never grants access. Protect service publication locations against unauthorized name squatting.
- A published name holds a reference. Explicit unlink removes that discovery path while existing handles remain valid. Reclamation occurs only after all references and in-flight operations are released safely.
- Session teardown removes session-owned names. System services explicitly manage their published names, including failure cleanup and restart. These namespace lifetimes are distinct from the lifetime of existing handles.
- Initially use distinct object-directory APIs. Ordinary files and executable lookup remain in the conventional VFS; no executable-only namespace or special administrative browsing mode is introduced.

Naming adds namespace lifecycle and authorization work, but a userspace registry
would also need rendezvous and cleanup semantics. Implement it at the first
concrete consumer, rather than requiring a comprehensive object manager in M0.
Anonymous synchronization fits M6/M7; named IPC rendezvous is the first naming
consumer at M8a. The founder split M8 into byte queues/directories at M8a, shared
mutexes/semaphores at M8b, and message handle attachments at M8c; see
[the proposed designs](M8-DESIGN.md) and their separate acceptance criteria in
milestones/. The split does not itself approve the proposed implementation
contracts. Internal pages, scheduler links and other private subsystem resources
need not participate.

Before implementing naming, specify exact name syntax, directory-reference cycle prevention, unlink/open concurrency, session teardown and service-restart behavior. These are implementation contracts within the approved model, not reasons to build the entire namespace during M0.

## Additional accepted decisions

The vision supplies the modular monolithic Rust architecture, x86-64 first, SMP immediately, userspace compositor/init, unified VFS, native ACL/sandbox direction, and Apache-2.0 licensing. These are requirements, not new approvals.

| Recorded approval | Accepted scope |
| --- | --- |
| 2026-11-06 — timekeeping | M12b (under the later founder-approved subdivision) establishes UTC RTC interpretation and America/Denver local time; M13a adds wall-clock time and `now`; M43 adds configurable timezone rules; M61a configures these facilities during installation. The authoritative requirements are in milestones/. |
| 2026-11-09 — Phase 4 sequencing (superseded by 2026-11-15 below) | M11–M14 are QEMU-only; M15 retains built-in ThinkPad keyboard support and qualifies the existing init, shell, clock, and command documentation end to end on the physical machine. Earlier physical qualification requirements remain unchanged. |
| 2026-11-07 — tooling | Repository-root `justfile` provides documented build, run, test, formatting, lint, and qualification entry points. Underlying tools may include Cargo. |
| 2026-11-07 — fallible contracts | Incremental implementation must preserve explicit failure contracts required by foreseeable consumers, including initially always-successful operations. |

F1–F5 and their alternatives are recorded once in the approved-decision table above. F2 supersedes the original anonymous-only proposal; F4 supersedes the original non-preemptible-kernel proposal. F5 does not approve later milestone amendments. These architectural approvals were followed by the founder’s explicit M0 implementation assignment.

## Deferred decisions and evidence

Before M1 hardware qualification obtain exact CPU, RAM, firmware version/settings, GPU/display routing, PCI/USB IDs, keyboard/trackpad interfaces, storage controllers, Ethernet adapter and available debug channels. Do not infer these from the laptop model name. Serial may be unavailable on the laptop; framebuffer and retained crash diagnostics need a practical capture procedure. Hardware absence does not block QEMU M0 but blocks claims of physical qualification.

The founder approved the following scope updates on 2026-11-15: M14 is now ThinkPad shell/clock integration after M13c, and M15 is command metadata/`man`; both require physical validation. M19 is subdivided into independently accepted M19a TrueType rendering and M19b Terminal. M20 requires both the I²C HID trackpad and i8042 TrackPoint, trackpad first. This supersedes earlier prospective numbering and the earlier M20 external-mouse alternative, without rewriting historical implementation/review evidence. See [the hardware planning record](THINKPAD-HARDWARE.md) for captured facts and milestone-specific open questions. No Linux observation constitutes Gultall qualification.

On 2026-11-16, the founder added M19c for ANSI escape support in the graphical Terminal, following accepted M19b and preceding M20. This extends the M19 subdivision without renumbering later milestones.

On 2026-11-18, the founder added M19d after accepted M19c and before M20. M19d generalizes the Terminal latency work through compositor wakeups, frame pacing, and damage propagation on the software path. Its focused review will specify the client and display contracts and compare QEMU evidence against M19c. M20 qualifies the resulting path on the ThinkPad. [M19d scope](../milestones/19/19d.md) · [Implementation contracts](M19d-IMPLEMENTATION.md)

M20 uses the existing copied-frame lease on the firmware framebuffer and
evaluates AML at boot to discover the ELAN trackpad’s active resources. The
trackpad’s programmed-I/O worker feeds the common input seat. See the
[M20 implementation contracts and qualification order](M20-IMPLEMENTATION.md).

On 2026-11-16, the founder split M15 into independently accepted M15a text-terminal ANSI support and M15b ELF command metadata/rich `man`. M15a follows accepted M14, M15b follows accepted M15a, and M16 follows accepted M15b. Both parts require QEMU and ThinkPad qualification. M15a establishes an ANSI baseline comparable to M19c; M15b uses it for manual formatting. The agreed manual-format direction is recorded below; exact schema and grammar details remain for focused design.

The founder subsequently added proper console/input handling before M16, then explicitly split the combined documentation milestone into **M15b: Command definitions and plain manuals**, **M15c: Rich manual rendering** and **M15d: Interactive manual paging**, moving **Proper console and input handling to M15e**. M15b through M15e follow in order after accepted M15a; M16 follows accepted M15e. All require independent acceptance; M15b/M15c may be accepted on QEMU only, while M15d/M15e require QEMU qualification and ThinkPad physical validation/approval. This supersedes earlier prospective numbering, not historical acceptance evidence. The founder subsequently explicitly approved the M15b/M15c/M15d focused designs in [the shared design record](M15b-PREIMPLEMENTATION.md) for implementation, but instructed not to begin implementing yet. The founder subsequently released M15b in the 2026-11-16 implementation session; The founder subsequently released M15c in its 2026-11-16 implementation session; M15d was subsequently released by the founder in the 2026-11-16 implementation session. The founder subsequently approved M15e and released implementation; none of these design decisions constitutes milestone acceptance.

M15b supplies the metadata/parser/lookup foundation and initial plain guest manuals without terminal/input extensions; M15c adds semantic Markdown, layout, ANSI output, geometry and checked restoration; M15d adds paging and temporary foreground handoff. M15e replaces call 44's ambient console control with a proper kernel console object and establishes general console/input ownership and routing before keyboard and mouse integration. Its required design evaluates a userspace input manager that can feed into or operate alongside the compositor; this placement is not yet selected. Define foreground transfer, revocation, lifetimes and the relationship of call 0 output to console authority, migrate temporary M15d consumers, and reconcile M17's input-authority gate while preserving its protection goals. The detailed ABI, compatibility policy (including API-001), service boundaries and routing semantics require explicit design approval. See milestones/ for scope and demonstrations; pointer drivers, compositor integration and window focus remain at M16, M17 and M18 respectively.

Deferred: exact third-party revisions and license review before incorporation; stable public ABI promises; ext4 implementation/recovery contract; command-metadata schema (M15b), rich manual format (M15c), pager handoff (M15d), console/input architecture (M15e); graphics buffer protocol; authentication/ACL details; toolchain selection; A/B migration; full ACPI power policy. Each is decided at its first concrete consumer.

## Reference specifications

The native loader follows the firmware ownership and ExitBootServices rules
in [UEFI boot services](https://uefi.org/specs/UEFI/2.10/07_Services_Boot_Services.html).

M8a implementation was requested after the split design. The local
[implementation contracts](M8a-IMPLEMENTATION.md) describe endpoints, startup
capability grants, transactional receive-authority accounting and lock-order
instrumentation. The founder approved publication-aware handle unlink to resolve
the zero-frame unlink contradiction: publish prepares a rightless cleanup handle;
open may request unlink authority using directory PUBLISH; unlink takes that exact
binding handle and allocates nothing. Implementation acceptance and ThinkPad
preservation remain unverified; M8b/M8c proposals are not authorized by this implementation.


M9c's local implementation follows the prepared process/cwd, opened-resource,
user-copy and commit-boundary design; [concrete contracts](M9c-IMPLEMENTATION.md)
record calls 27–36, rights and lifetime behavior. All ordinary lookups share M9b's
namespace; new handles/opened objects use M9a slab backing. Linked-in C/Rust
callers remain bootstrap scaffolding until M10. M9c was independently accepted
and published as `milestone_09c` under the founder's explicit M9c QEMU-only
validation exception. See `milestone_09c:MILESTONE_REVIEW.md`; no physical
ThinkPad preservation is claimed, and that exception does not extend to M9d.


## Founder-approved post-M9c debt schedule

After M9c publication, the founder approved recording FS-001 (segmented-path
traversal, before M13a acceptance), FS-002 (directory lookup/enumeration, before
M23 acceptance), and HANDLE-001 (process handle lookup, before M17 acceptance).
The founder assigned ALLOC-001 (page waste in small IPC objects/handle metadata)
to a new M9d, accepted after M9c and before M10, rather than the proposed M12
deadline. These are new prospective obligations; they do not revise the immutable
M9c review or invalidate its acceptance. Records under qualification/debt/ define
closure evidence and deferral rationale. M9d planning begins from accepted M9c
`e20eb39cd3f4c4c95704138a3c0f29c7be90baba`; implementation remains pending.


## Founder-approved M12 subdivision and earlier startup reporting

M12a delivers independent userspace init, JSONC service selection and native spawn
with explicit rights-reducing startup grants. M12b establishes the UTC RTC and
America/Denver local-time policy; clock implementation/display remain at M13a.
M12c adds real kernel/userspace startup-stage reporting and kernel-rendered OS
version text sourced from one configuration file, replacing the M2 literal.
Every milestone from M12c onward must update that version and verify the packaged
and displayed values. Suffixes identify subdivisions; version text is not acceptance.

M12d adds init-owned keyboard discovery and default-seat creation/binding,
using M11's device-open event streams and explicit startup grants. These stages
require independent review and acceptance after M11c and before M13a. QEMU-only
qualification through M13c and physical integration at M14 apply; M15a retains its physical ANSI qualification; M15b/M15c permit QEMU-only acceptance, and M15d/M15e require physical paging and console/input qualification and ThinkPad approval. M35
extends the same mechanism through graphical login/desktop rather than deferring
initial stage reporting until then. Early framebuffer rendering may remain in the
kernel; a defined boot/build handoff can supply version data before VFS availability.
M35 keeps kernel ownership of the firmware aperture through startup, extends
call 41 with an init-only service-ready transition, and hands the display to
the existing graphics lease. Escape selects the recorded diagnostic console.
[M35 startup and ownership contracts](M35-IMPLEMENTATION.md)
The authoritative scope and demonstrations are in milestones/.

M9d's local [allocation contracts](M9d-IMPLEMENTATION.md) migrate Shared control
nodes, ordinary/prepared handles and queue-slot metadata to the accepted M9a
allocator. Original allocation tokens remain pinned through nested destruction
and deferred endpoint retirement. Send-funded receive, table publication,
rights, graph admission and lock ordering retain their accepted contracts.
Payload/name page chains and near-page graph scratch retain justified page backing.
This supplies ALLOC-001's implementation for independent review, not debt closure
or a ThinkPad qualification exception.

During M9d follow-up, the founder approved recording
[ALLOC-002](../qualification/debt/ALLOC-002.md): small IPC queue payload and send
staging buffers still consume whole frames. Resolve this allocation waste before
M17 acceptance, bringing it forward if M11–M16 workloads expose significant
memory pressure. Use the existing fallible allocator while preserving fully
funded queue capacity, multi-page messages and allocation-free receive/cleanup.
This is a separate prospective obligation; M9d's ALLOC-001 scope is unchanged.

## Native ELF dynamic loading

M46a uses mlibc's `ld.so` for native PIE startup and runtime loading. The
kernel admits images against the ordinary VFS, owns their complete mapping
spans, and enforces W^X and the RELRO ceiling. Rtld owns dependency and
relocation state, symbol scopes, TLS and unload reachability. Shared libc
owns POSIX descriptors. A freestanding PIE can link without libc and use
the native startup record and native standard streams. [Approved design](M46a-DESIGN.md)
· [VM and image admission ABI](SYSCALLS.md#calls-69-and-70--protection-changes-and-dso-admission)

M46b uses the dynamic ABI for the UI library and its applications. M46c
shares aligned, complete, file-backed pages from originally read-only native
ext4 ELF segments. Admissions retain their own permissions. Writable segments,
including RELRO and relocations, and pages with partial file data or zero fill
keep private frames. The clean index coalesces concurrent reads at publication
and retains a frame only while a fill or installed leaf pins it.

On allocation pressure, the pager visits pinned processes and tries the
resident-copy fence and VM lock in order. It skips busy roots and revokes
clean leaves in batches. Each root's shootdown finishes before its mapping
pins are dropped. A particular frame is reusable after the last pin drops,
so a busy root or a concurrent fill can delay reclamation. The page-table
paths and admissions remain available for refaults. PROT_NONE discards clean
bytes after revocation, and unload and process teardown retire the same pins.
[Ext4 image backing](EXT4-IO.md)

M46d delivers the native toolchain. Each milestone has its own demonstration
and acceptance.
[Milestone index](../milestones/README.md#phase-13-local-development)

## Independent M9d disposition

The independent M9d review verified the slab migration and closed ALLOC-001.
The founder explicitly authorized “accept QEMU only validation” for M9d during
review on 2026-11-11. This is a new M9d-only exception, not an extension inferred
from M9c, and claims no physical execution. See MILESTONE_REVIEW.md and
qualification/evidence/m9d-review/README.md for the acceptance evidence.
The earlier planning/submission status above is historical.

## M10 implementation: VFS executable loading

The assigned M10 implementation replaces linked-in raw userspace construction
with ordinary ramfs ELF files and one production path-based loader. The accepted
M9 filesystem namespace, byte naming and retained-location rules also govern
executables; there is no separate executable namespace. A private segmented
snapshot under the inode content lock precedes static ELF validation and private
mapping. The founder-approved snapshot semantics permit observing a committed
prefix of a chunked write; later mutation cannot alter the captured bytes.
The kernel reaper remains a kernel thread. Static-only loading is initial policy,
with dynamic loading at M46a. Concrete ownership, failure, startup, packaging and
validation contracts are in [M10 implementation](M10-IMPLEMENTATION.md).
This records implementation pending independent review, not milestone acceptance.


## M39d executable backing

Ramfs can pin an immutable executable version on the retained VFS inode
after execute admission. ELF validation and demand population use that
same version. A copy-on-write radix preserves bytes across write, append,
truncate and namespace changes. Executable regions share the process VM
lock and private frame ownership used by anonymous demand allocation.
Native ext4 pins tracked inodes and excludes content mutation while mapped.
Rename and unlink retain their normal journaled behavior, with the orphan
registry reclaiming unnamed inodes after the last reference. The disk pager
reads outside the VM lock and publishes the private frame after reacquiring
it. Virtio-fs and the exact broker witness use staged images. [Ownership and failure contracts](M39d-IMPLEMENTATION.md)

## M39e private file-data backing

An admitted mapping retains a VFS location and read authority. The location
pins the inode and its mount attachment, while distinct VM regions and
outstanding fills share a per-admission identity. A split preserves that
identity and its original file-to-virtual offset. Neither file-data residency
nor later page-ins require an executable lease. Each private read-only, NX
page reflects one backend read of the current file bytes.

Disk ELF and file-data fills share per-space admission and release the VM
lock before backing reads. An in-flight file fill holds its own source pin
and checks the current region before installing bytes or returning a backing
failure. Unmap detaches translations under the VM lock and releases source
pins afterward. Acknowledged shootdowns precede frame reuse. The copy/removal
fence is activated with the first backed mapping that needs to drop the VM
lock for a fill. Older transactions finish under the VM lock or acquire the
fence before validating buffers or removing translations. A hardware fill
does not hold the fence. [Design and ordering](M39e-DESIGN.md) · [Native ABI](SYSCALLS.md#calls-60-and-61--private-file-data-mappings)

## Independent M10 disposition

Independent review accepted M10 after one/four-CPU qualification and normal-system
demonstrations. During review on 2026-11-11 the founder explicitly authorized
“accept QEMU only validation” for M10; no physical execution is claimed. The
submission status above is historical. See MILESTONE_REVIEW.md and
qualification/evidence/m10-review/README.md. The reviewed loader preserves the
approved VFS, snapshot and private-mapping contracts. ELF-001 records measured
repeated-header parsing cost, nonblocking for current internal boot workloads
but due before M12a public-spawn acceptance. No implementation correction was
needed for M10 acceptance.


## M11b implementation direction

During M11b implementation the founder approved handling/testing finite queue
exhaustion and documenting silent virtio transport-loss limitations instead of
requiring a proof that all transport loss is detectable. Per-reader overflow
notification and atomic observed-state synchronization remain required. The
founder also directed a clock subsystem with source properties and requirements;
HPET/TSC are source implementations, not input-driver dependencies. Initial
implemented ownership, ABI and source-selection contracts are recorded in
[M11b implementation](M11b-IMPLEMENTATION.md). Independent acceptance is pending.

## M11c consumer implementation

The founder authorized the [consumer proposal](M11c-PREIMPLEMENTATION.md) with
2026-11-13 amendments: normal boot no longer launches A/B/C, and the reader reports
keyboard count, selection and absence. The [implementation contracts](M11c-IMPLEMENTATION.md)
keep source selection, observed-state recovery, US ASCII/lock policy and fallible
line ownership in an ordinary VFS-loaded userspace process. Kernel device/event,
startup-record and syscall contracts remain unchanged. The founder-confirmed
scrolling console replaces circular wrapping with bounded forward scanline copies
and bottom-row clearing; see [M1 console contracts](M1-IMPLEMENTATION.md).
No allocation or lock-order edge is added. There is no init,
spawn, seat aggregation or new input authority mechanism in this stage.
Independent M11c acceptance remains separate.


M12a's startup/spawn/supervision contracts were explicitly approved by the founder
after the [focused review and amendments](M12a-PREIMPLEMENTATION.md). The
[implementation contracts](M12a-IMPLEMENTATION.md) define kernel versus init
ownership, publication/termination arbitration, explicit ordered startup grants,
immutable process completion and timed observation. This records implementation
authority, not independent milestone acceptance.

M12c's [startup contracts](M12c-IMPLEMENTATION.md) keep rendering in the kernel,
with bounded framebuffer critical sections and a preemptible report mutex.
Bootstrap init controls overall completion; its direct service children have
informational report authority only. Console diagnostics remain live beneath the
artwork. `config/version.jsonc` is the sole version source, snapshotted into both
ramfs data and a build-derived early kernel constant. Unknown versions remain
explicitly unknown. Required one-shot startup work uses existing process waits.

M12d's [seat implementation](M12d-IMPLEMENTATION.md) adds managed capability
objects and subscription fanout to input sources. Consumers retain seat owners
and synchronize their own initial boundary. Control and subscription creation,
consumption, delegation and M14 LED output are separate rights; raw-open enforcement and
authorization-domain revocation remain explicitly deferred to M17.

## M13a initial interactive shell

[M13a implementation](M13a-IMPLEMENTATION.md) records the standalone seat-fed
shell, separate commands, structured lexer/parser/expansion, fixed `/bin` lookup,
process status and EOF/respawn policy. Calls 43/44 add UTC time and native console
clear; sleep reuses finite empty-set process wait. FS-001 uses operation-local
segmented cursors without changing filesystem contracts. This implementation
does not introduce M13b process environments or M13c shell variables/PATH.
Independent acceptance remains pending.

## M13b process environment design approval

The founder expressly approved the [M13b focused design](M13b-PREIMPLEMENTATION.md),
including its physical funding/ownership clarification and migration of all
in-tree userspace to updated spawn/startup interfaces while retaining earlier
versions. [API-001](../qualification/debt/API-001.md) schedules general cleanup
of superseded API versions, descriptors and data structures at M46d without
requiring version counters to reset to 1. The subsequent M13b implementation assignment supersedes the initial hold.
[The implementation](M13b-IMPLEMENTATION.md) extends the existing private spawn
transaction with copied environments and versioned startup, and supplies explicit
owned C/Rust runtime objects. Init/service and shell inheritance use those APIs.
No kernel environment dictionary, authority change, shell syntax or PATH policy
is added. Independent milestone acceptance remains separate.


## M13c shell environment integration

[M13c contracts](M13c-IMPLEMENTATION.md) extend the existing structured shell with
local/exported variables, private command-prefix scopes, parameter expansion and
PATH search through ordinary VFS/spawn. Init supplies `PATH=/bin`. Variable
transactions are owned by the shell continuation; the accepted M13b kernel and
C/Rust syscall/runtime contracts do not change. No implicit grants or global
kernel environment are introduced. Independent milestone acceptance is separate.

## M14 physical input and shared platform time

[M14 implementation contracts](M14-IMPLEMENTATION.md) add one ACPI-discovered
legacy controller backend beneath the existing source/seat interfaces, with
IOAPIC-routed bounded IRQ capture and preemptible event delivery. Init, shell,
echo and public input authority remain unchanged. AUX/pointer support remains
M20 work. The ACPI PM counter supplies a platform-wide epoch independently of
TSC synchronization and HPET; periodic APIC sampling maintains its modulo wraps
under the documented S0/no-suspend interval invariant. Physical rate, idle,
keyboard, startup, UTC/local-time and environment qualification remains mandatory
and pending; [the test sheet](M14-HARDWARE-TEST.md) records the required evidence.

M14's founder-approved 2026-11-16 [LED-output extension](M14-LED-PROPOSAL.md)
adds explicit seat OUTPUT authority and raw CONTROL LED submission while keeping
lock policy in userspace. Consume-only grants remain unchanged. M17's domain
revocation must cover this authority, in-flight output and descendant grants;
protected compositor grants must explicitly select any output authority.

## M15a bitmap font decision

On 2026-11-16, the founder approved JetBrains Mono NL Regular and Bold for the interactive text terminal. Generate the two bitmap glyph sets at build time from a pinned font revision, with reproducible rasterization settings, matching cell dimensions and a common baseline. Select the Bold glyph set for SGR bold independently of normal/bright color selection. Runtime TrueType parsing is not required by M15a and remains at M19a.

Retain the upstream license and attribution with the font assets. Choose the cell size and rasterization settings through visual qualification on QEMU and the ThinkPad, checking supported glyph coverage, regular/bold distinction, clipping, punctuation and ambiguous characters (`0O 1Il {} []`). Inconsolata is the comparison candidate if needed. Preserve the early-boot and diagnostic bitmap font. This is a source-font decision, not a claim that generated bitmaps have already been qualified.

## M15b manual format decisions

The founder agreed to the following authoring/rendering direction on 2026-11-16. This records format decisions, not a completed schema or implementation design. The original heading is retained for existing links; after subdivision, schema/embedding/plain manuals belong to M15b, rich semantics/layout/rendering to M15c, and paging/input handoff to M15d. References below to focused design apply to the owning stage. The founder has explicitly approved the M15b–M15d detailed contracts in [the shared design record](M15b-PREIMPLEMENTATION.md) for implementation while withholding permission to start. The founder subsequently released M15b implementation; The founder subsequently released M15c implementation; M15d was subsequently released by the founder in the 2026-11-16 implementation session. That record includes subsequent identity-selection, allocation-failure and checked-restoration requirements.

- Use a structured command definition as the authoritative source for command names, arguments, options, defaults and subcommands. Generate argument parsing and the manual's usage/options sections from that same definition.
- The command schema must express mutually exclusive options and dependencies such as “option A requires option B”. Generated argument parsing enforces these constraints with useful diagnostics, and generated manual documentation describes them from the same definition. Constraints use options explicitly supplied by the caller: a default value neither triggers a mutual-exclusion conflict nor satisfies a required-option dependency. An explicitly supplied option counts as present even when its supplied value equals its default. Exact constraint syntax and option identity/reference rules remain focused-design decisions.
- Keep explanatory descriptions, examples and notes as Markdown prose associated with the structured definition. The structured definition is the primary authoring entry point; a Markdown document with metadata front matter is not the selected arrangement.
- JSONC definitions referencing Markdown files, with short descriptions inline, are the selected concrete authoring arrangement, consistent with Gultall's configuration preference. Exact field names remain to be specified.
- Store one versioned documentation bundle in one ELF section, with ordinary JSON as the embedded payload. Build tooling consumes JSONC, removes comments and incorporates referenced Markdown prose. A bundle contains one or more named command definitions and identifies its default command; standalone executables use the same format with one entry. Commands are data within the bundle, not separate ELF sections.
- Multi-tool executables can include a dispatcher definition and definitions for their enabled applets in that bundle. Keep applet identities distinct from ordinary subcommands and support documentation-only integration with existing upstream dispatchers/parsers. Exact command-selection, alias and lookup rules remain to be specified.
- Manual prose references are source-tree paths, such as `docs/description.md` and `docs/examples.md`, resolved relative to the command-definition file during the build. The build incorporates the referenced prose into the executable's versioned ELF metadata alongside the structured command definition, making the embedded manual self-contained.
- These paths are build inputs, not runtime filesystem lookups. Native embedded manuals do not require an installed `/usr/man/<command>/` directory. External documentation remains an allowed fallback for noncompliant programs, using standalone JSON documentation bundles installed under `/usr/man/<command>/`; exact filenames and lookup precedence remain to be designed.
- Source-ported programs should ship a Gultall-format manual to the extent possible, incorporating as much applicable upstream documentation as practical into the ported executable. Adapt documentation to the port's actual features and behavior and preserve required upstream attribution and licensing. Integration must be possible without replacing the upstream argument parser with Gultall-generated parsing; the focused design must define this documentation-only adoption path.
- Binary-only ports are exempt from embedded-manual integration. External documentation remains a fallback for those programs and material that cannot be integrated; source ports should pursue Gultall-format integration rather than treating fallback as the default.
- The focused schema design must define build-time reference validation and missing/unreadable-file diagnostics, plus the exact JSON schema and runtime validation of the combined command metadata and prose.
- Use Markdown-like prose with headings, paragraphs, bold, lists, inline code, fenced examples, links, tables and attributed spans. Images are deferred. The focused design must define table syntax and readable terminal-width layout, including wide cells/tables.
- Provide built-in paging for long manuals, with Space/Page Down, arrow navigation and `q` to quit, plus a separate plain-output mode. Define terminal-size discovery and restoration of terminal state on exit/errors during focused design.
- Resolve command names through shell-compatible `PATH` lookup, and support explicit executable paths and explicit applet selection. Specify the selection syntax, aliases and ambiguity handling during focused design.
- Preserve readable text when styling is unsupported and diagnose invalid markup during generation. Raw escape sequences in prose must not be executed as terminal controls; the terminal renderer generates control sequences only from supported formatting semantics.
- Support external manuals as standalone instances of the same JSON documentation bundle, installed under `/usr/man/<command>/`. This convention applies to external fallback manuals; native embedded manuals still incorporate source-tree Markdown during the build. Exact bundle filenames, command-name validation, lookup precedence and mismatch handling remain focused-design decisions.
- Use [Pandoc-style bracketed spans](https://pandoc.org/MANUAL.html#extension-bracketed_spans): `[text]{.class key="value"}`. Adopt this syntax without requiring Pandoc at runtime or promising compatibility with all Pandoc extensions.
- Support semantic classes such as `.tip` and `.warning` for consistent, themeable styles, alongside explicit `fg` and `bg` attributes. Prefer semantic styles for standard notices while permitting direct color control.
- Explicit colors use the 16 ANSI names (black, red, green, yellow, blue, magenta, cyan, white and their `bright-` variants), plus `default`, matching M15a. These attribute names and color semantics are Gultall's convention built on the existing attributed-span syntax.
- Scope formatting to the span and restore the enclosing style afterward. Terminal rendering emits ANSI escapes; graphical rendering uses the same semantic content through its own renderer.
- Plain-text rendering preserves text while removing styling. The format does not require HTML or CSS support.

The M40f [graphical Markdown layout](M40f-DESIGN.md) accepts semantic blocks
and spans independently of MD4C and can render structured manual content
for a future graphical viewer. The Editor's Markdown parser handles UTF-8
documents, while ELF manual validation continues to use the defined grammar.

Example authoring syntax:

```markdown
# cowsay

Display a message in a speech bubble.

## Usage

`cowsay MESSAGE`

## Notes

[Tip: quote messages containing spaces.]{.tip}

[Warning: this option overwrites the destination.]{.warning}

[Operation successful]{fg=green}
[Important]{fg=bright-yellow bg=black}
```

The warning above illustrates syntax only; it does not describe a `cowsay` option.

Still to decide in focused design: the concrete command-definition schema and Markdown attachment rules; section ordering and any customization of generated sections; the precise Markdown grammar, table layout and escaping/nesting rules; the semantic-class vocabulary, style precedence and default theme; unsupported/malformed markup handling; terminal-width layout and paging mechanics; and the ELF section name/flags, JSON encoding and validation rules, command selection/aliases, and external-bundle filenames and lookup precedence under `/usr/man/<command>/`. The selected embedded representation is a single versioned JSON bundle containing structured definitions and Markdown prose; ANSI escapes are generated by the terminal renderer.

## M15a terminal integration

The [focused design and implementation contracts](M15a-IMPLEMENTATION.md) keep
terminal-owned ANSI state in the existing framebuffer renderer and isolate the
allocation-free semantic parser in gultall-core for reuse by M19c. Ordinary call-0
output uses the generated font; boot/splash/kernel diagnostics keep the original
font and bypass ANSI parsing. The founder has
[confirmed ThinkPad validation](../qualification/evidence/m15a/physical/founder-confirmation.md).
Independent review remains pending; this entry does not assert acceptance.


## M15e console/input decisions

The founder approved the [console/input architecture](M15e-PREIMPLEMENTATION.md)
and released M15e implementation. Kernel handle-addressed console sessions enforce
revocable foreground leases; init/shell retain selection/launch policy. No separate
userspace input manager is introduced. Background writes remain authorized;
background reads fail EACCES. Root and nested foreground loans, terminal endpoint
lifetimes and fresh OFFER/ACCEPT regrant use the approved state-machine contract.

Calls 0/44 remain adapters to explicit bindings. Raw/seat authorization and scoped
domain revocation are brought forward from M17. A domain's retirement withdraws
its own seat bindings, including through retained controls/readers, while preserving
bindings owned by other domains. M17 retains actual compositor/client isolation
and replacement qualification; text routing is suspended before graphical input
activation. Pointer delivery and focus remain M16/M18 work. Exact implemented
ABI/publication rules and failure/lifetime contracts are recorded in
[M15e implementation](M15e-IMPLEMENTATION.md) and [the syscall reference](SYSCALLS.md#m15e-console-and-input-capability-extensions).
These decisions do not constitute milestone acceptance or physical qualification.

## M16 graphics and relative pointer

The graphical QEMU profile retains a separate VGA boot and text head. A
second, modern virtio-gpu PCI function provides one selected enabled scanout
through an ordinary graphics device open. The guest programs submit private
software-rendered BGRX frames using the device ioctl. One per-adapter worker
owns the fenced 2D control queue and DMA image. Submission admission is
preemptible and local to that adapter. A stable, boot-funded timer record
permits deadline wakes across private worker address spaces and allocation-free
retirement. Completion and retirement use existing task parking and wake
ownership. DMA backing can be scattered and stays pinned through the fence
or a proven device reset.

Modern virtio PCI queue addresses are written as aligned low/high register
pairs before queue enable. Input and GPU share the IDT vector pool. Drivers
hold a private reservation during fallible activation and pin the vector for
the boot when publishing the route. Dropping an unpublished reservation
returns it to the pool without making the worker runnable or enabling DMA.

Input uses the same M15e foreground console loan, with the pointer bound to the
default seat by init. Each relative report samples membership and foreground
routing at its first event. A boundary crossing commits observed button state
and forces readers to resynchronize while suppressing the report's seat
events. Snapshot state carries held buttons but no relative deltas.

See the [M16 approved design](M16-PREIMPLEMENTATION.md) and the
[native syscall reference](SYSCALLS.md#graphics-device-ioctls-m16).

## M17 userspace compositor

Init owns graphical activation, display-stream grants, domain supervision and
namespace cleanup. It suspends the text input route before signaling a fresh
compositor. The compositor publishes the client rendezvous after its first
successful presentation and seat synchronization. Ordinary clients receive
only a directory lookup grant and use private IPC channels for copied surface
updates. They do not acquire the seat, raw input, or the graphics stream.

The native Rust compositor owns the scene and one renderer owns its output
frame. Per-connection workers stage private replacement images. A completed
commit swaps the image under the scene lock, and renderer references keep
retired images backed through presentation. The kernel owns device I/O and
lease cleanup. Window management, focus, chrome and desktop shell policy
remain in their scheduled layers. See the [approved design](M17-PREIMPLEMENTATION.md)
and the [implementation contracts](M17-IMPLEMENTATION.md).

## M18a userspace window management

The compositor's window-management layer owns window geometry, stacking,
focus, grabs and Close requests. Its desktop shell owns the taskbar, Menu
and application registry. Both use the existing scene lock and renderer.
A launcher continuation invokes native spawn with only session lookup
authority for each application. The compositor service uses the existing
private connection to tie a window's surface and event stream to its
endpoints. Client exits remove their windows. Close requests leave process
lifetime under application control. The graphical session continues to use
the M17 seat, display and init-supervision boundaries. The managed desktop
protocol and resource choices are recorded in the [M18a implementation](M18a-IMPLEMENTATION.md).

## M18b window states and task buttons

Window management adds minimization and maximization to the connection-owned
window state. The desktop shell lays out one task button per managed window.
The same scene synchronization covers task selection, geometry and ordered
focus transitions. The renderer samples window state and retains references
to committed images before releasing the scene lock. Clients receive geometry
and focus changes through the existing desktop protocol.
[M18b implementation](M18b-IMPLEMENTATION.md)

## M19b graphical Terminal sessions

The GUI launches one native Terminal process for each Menu selection. A
private hosted backend extends M15e's explicit console session with virtual
keyboard input, an ordered output FIFO and per-session geometry. The existing
foreground-loan launch path runs the shell and its commands. Userspace
owns the grid, text presentation and window lifetime. The compositor retains
authority over physical input and focus.
[Session architecture](M19b-IMPLEMENTATION.md)

## M34a desktop application launcher

The compositor's desktop shell discovers native program registrations through
the signed-in user's normal VFS view. Its launcher worker reads the catalog
and icons, publishes immutable scene snapshots and uses the existing native
spawn and session lookup grant. Renderer snapshots pin catalog storage during
painting. Quick Launch configuration uses the personal settings writer.
[Launcher contracts](M34a-IMPLEMENTATION.md#operating-system-integration)

## M34b window switching

The userspace compositor holds task activation order and the current keyboard
gesture under the scene mutex. The switcher and taskbar use the same managed
windows and ordinary focus and restore path. Switcher previews come from the
clients' committed images and are drawn by the renderer outside the scene lock.
[Switcher ownership and protocol](M34b-IMPLEMENTATION.md)

## M22 kernel block reads and diagnostic replay

A sleepable kernel client looks up a boot-attached PCI disk, checks its logical
geometry and supplies its own destination. Callers release VM guards and spinlocks
before I/O and discard the entire destination after an error. Only the caller
copies completed DMA data into its address space. Each virtio-blk function has
its own split queue, MSI-X route, preallocated worker deadline and cancellation
interlock. The q35 coherent identity mapper owns each mapped frame. Device-visible
addresses program both queue registers and request descriptors. Port retirement
keeps published mappings pinned until reset acknowledgement. M23 ordinary VFS
reads must stage disk data outside the process VM guard. [Approved contract](M22-DESIGN.md)

Public diagnostic producers record bounded printable events from early kernel
entry. Records before the shared clock use timestamp zero in insertion order.
Once the clock is available the IRQ-safe ring uses insertion-time timestamps.
The replay interface accepts explicit public fields. Raw console
traffic, panic register dumps, memory addresses, user input and service-supplied
stage strings keep their existing sinks. Each open of the read-only klog node
records finite sequence bounds and privately stages one line. Reader
faults preserve staged bytes, and eviction is reported explicitly. [Replay ABI](SYSCALLS.md#m22-kernel-log-replay)

## M23 read-only ext4 and directory indexing

An optional boot setting selects one virtio-blk function. Discovery resolves
absence. The selected worker records attachment failure or a stable online
reference under the mount continuation's wait lock. The scheduler runs the
mount continuation separately from the device worker, so it can sleep during
I/O. Init becomes runnable after the optional mount attempt. Other device
workers remain independent.

A validated ext4 instance owns its selected device reference and immutable
volume geometry. Inodes retain the instance through their backing records. The
first access to a disk directory stages a complete index under its sleeping
directory lock and publishes only on success. Parsing and I/O require no
spinlock or process VM guard. The mount transaction prepares the root, cover,
directory links and topology link before acquiring the parent-directory and
topology locks in that order. Once committed, both lookup and enumeration
see the covering root. File reads and executable snapshots use private block
scratch. Syscalls validate resident user destinations only when ready to copy
disk-backed results. [Approved profile and failure contracts](M23-DESIGN.md)

Ramfs, devfs and ext4 share a fallibly allocated AVL name index and cookie
index. Each index operation takes at most logarithmic key comparisons, even
with sorted insertion. Full enumerations take at most O(n log(n + 1))
comparisons. Removals allocate nothing and retained memberships keep their
identities and lifetimes. Each visible member of a directory is owned by two
links. A private unsupported ext4 name owns only a name link and has no public
cookie. Retirement drains both indexes iteratively. Ext4 owns cached names and
inode wrappers for directories it has loaded for the mounted lifetime. Native
system ext4 volumes share a bounded clean block cache across opens.

## M24 journaled ext4 mutation

The optional journaled ext4 mount uses checksummed JBD2 transactions for file
contents, inode and extent changes, allocation, and directory records. The
durability point is a flushed journal commit reachable from the published
journal start. Multi-transaction recovery validates and replays consecutive
committed transactions across ring and sequence wraparound. The write path
releases user-VM guards before acquiring the volume gate or submitting block
I/O. The native ext4 syscall stages positional and append input in private
windows of up to sixteen filesystem blocks, using 512-byte copy units for fault
prefixes. Append selects EOF under the checkpoint writer. Ordinary system
volume writes publish their accepted prefix in a per-volume dirty queue of up
to 32 journal images, including any allocation and inode changes. Readers
consult dirty images, then newest-first committed rolling-journal images, then
cached home blocks. The worker publishes dirty batches after a short coalescing
interval and checkpoints committed rolling transactions oldest-first in the
background (paced below the rolling watermark so active sync writers are not
serialized behind every retired transaction). Synchronous handles (`FS_SYNC`)
and `fsync` return once their ordered rolling-journal transaction is durably
committed; `Volume::power_flush` (manual unmount, shutdown, installer sealing,
and read-only transitions) drains all committed transactions to their home
blocks, clears the recovery flag when orphan rules permit it, and flushes the
device. Namespace mutations, truncation and volume fences order prior accepted
writes before proceeding.

A namespace writer takes the volume's namespace lock, the affected directory
locks, then the checkpoint writer gate. Directory readers take a directory
lock before loading disk records under the checkpoint reader gate. The
checkpoint gate admits concurrent readers and one writer. It does not cover
unrelated volumes or ramfs. Namespace changes preallocate VFS memberships,
index links, and return locations before disk publication. The same directory
locks protect the subsequent in-memory commit. After an indeterminate
checkpoint failure, the gate refuses namespace and content access until boot
recovery. A transient funding failure before any checkpoint write is
submitted preserves the dirty images for a later attempt.

The inode registry counts distinct cached wrappers across hard links. A
last-link removal records persistent orphan ownership before releasing its
name. The permanent boot namespace pins the mounted volume and its per-volume
reaper. Object retirement takes a short registry lock and can wake the reaper
without allocating or doing I/O. Boot and runtime reclamation use the same
transactional extent and inode accounting. A large shrink persists the new
size and orphan intent before reclaiming extents in batches. [M24 profile and implementation](M24-IMPLEMENTATION.md)


## M25b optional virtio-fs export

The system-disk bootstrap attaches one explicitly tagged export through the
existing VFS at `/mnt/host` from M28b onward. The host daemon controls filesystem
authority for the single mapped guest identity. The FUSE client retains
open inode identities, issues fresh lookups and stages remote outputs
before taking the process VM guard. Approved host outcome exceptions cover
lost mutation replies and create error replies that may follow publication
of a file or directory. The transport has per-export sleeping ownership and
deadline-based failure containment.
Since M31b, the ELF loader stages the observed length of a host-backed regular
file through one retained inode and open. Host writes can race collection.
The kernel validates and maps only the collected private bytes. Native
filesystem snapshot guarantees still apply. [Transport and namespace contract](M25b-IMPLEMENTATION.md) · [Spawn contract](SYSCALLS.md#call-38-explicit-process-spawning-m12a)


## Machine power transitions (M26)

The local power broker checks callers and queues requests to the bootstrap
init power worker. The worker checkpoints and flushes native storage, closes
process admission, and retires services before entering firmware. Native
commands and the graphical controls share this path. Recovery permits only
the appropriate native power commands launched directly in the foreground
from the protected recovery console. [Call 54](SYSCALLS.md#call-54-local-power-and-logout-m32a)

On supported firmware profiles, boot retains its ACPICA namespace. A sleeping
owner lock serializes runtime method evaluation, deferred EC notifications,
and committed S5 preparation. SCI wakes a kernel worker and AML runs in
thread context. System reports expose copied readings. The shutdown worker
closes runtime admission and stops SCI delivery before retiring native
storage controllers, then evaluates `_PTS(5)` under the same ownership before
PM1 soft-off. [Runtime firmware and qualification](M44-IMPLEMENTATION.md)

## Production boot volumes (M28b)

The BSP snapshots the validated boot selectors from the native handoff before reclaiming the transition mappings.
Storage reports a terminal outcome for the configured root and any separately
configured data provider. The scheduled boot worker checks GPT identity, entry
checksums, and partition bounds before passing boot-lifetime block spans to
ext4. It publishes one namespace with a read-only system root, devfs, ramfs, and
the data mount when available. Broken data selection sends init down the console
recovery path. See the [production boot contract](fs_layout.md#volumes-and-boot).

The root mount is published read-only, with any pending journal or orphan
recovery completed before publication. A clean root requires no write or
flush. Its checkpoint gate and inode registry exist before the first VFS
inode is built. Remount takes the exclusive root checkpoint, validates the
journal and writable media, and constructs the orphan worker before
publishing immutable journal placement. Existing readers and writers use
the same mount, gate, and orphan pins. Read operations consult current inodes
under that gate once writes are enabled. The worker and placement live for
the mounted volume's lifetime.

Init's checked machine action serializes remount against shutdown and
reboot. The boot namespace pins the native root and data instances. Power
preflight fences the writable instances in root, data order, retaining
each checkpoint through the next flush. An error drops every held gate
before returning to init. Success retains all gates through process
retirement and platform power. Existing ext4 orphan records remain
recoverable if final handle retirement occurs after the gates close.
[Extent and journal recovery contract](M25a-IMPLEMENTATION.md)

### System permissions and account policy

M32a must define and receive
approval for system permissions and account policy, starting with eligibility
for local power requests. The design covers assignment and defaults,
acquisition by programs, identity transitions, and revocation. M32a must
define the pre-login greeter’s power authority, implement the policy for graphical sessions and ship
ordinary `/bin/shutdown` and `/bin/reboot` executables. A program requests narrow
power authority under its trusted identity and session. The grant is bound to
the requesting process, and session authorization is checked when a request
is accepted. The executables and the desktop Menu share the request path to
init. M32a adds Log out to Menu. M40b requalifies the controls alongside Lock.

The M32a design also covers how an application obtains access to its own
graphical session's compositor. This access derives from session membership.
M32a must qualify launching Editor and Terminal from an ordinary shell, with
the same session authorization as a Menu launch. A text-only session without
a compositor receives a clear failure. Compositor access stays within the
originating session and expires at logout.

M56a must let a sandbox independently restrict system permissions and graphical
session access below the authority of its account and session. Acquisition,
use, and descendant authority must respect those restrictions. [M32a](../milestones/32/32a.md) ·
[M56a](../milestones/56/56a.md)

## M36a graphical shell

Init supervises the graphical desktop shell as a process in the authenticated
session. The shell owns desktop, panel, Menu and Security presentation and
the user's launcher preferences. The compositor owns display and seat
leases, damage, focus, stacking, window state and decoration. A private
per-incarnation endpoint pair grants shell access to the compositor.
The public client rendezvous stays available across shell restart. The
M32a session and power authority and M34d lock handoff govern logout,
power requests and lock. [Desktop shell contract](M36a-IMPLEMENTATION.md)

[Task previews and window commands](M47f-IMPLEMENTATION.md) use shared
button geometry. The shell owns the context menu and the compositor
renders the preview from its pinned window image.

## M36b application menus

The compositor routes a fresh Alt+F4 press to the focused ordinary window
using the same ordered Close request as the title-bar button. Shell and
switcher keyboard capture retain priority. The client decides whether to
close, including whether to prompt for unsaved work.
Menu labels, layout, command dispatch and drawing belong to the userspace
client. The compositor arbitrates outside clicks and clears transient menu
capture across focus changes and input resets.
[Application menus and card games](M36b-IMPLEMENTATION.md)

## M36c userspace image decoding

Image Viewer reads ordinary VFS files and decodes them in its own process.
The shared memory-only decoder transfers an owned, bounded pixel canvas
to the caller. GIF playback retains one decoder and source snapshot per
window, advancing from the current frame's deadline on the ordered window
queue. Wallpaper and icon clients can use the same adapter to decode a
single frame. [Decoder and window contracts](M36c-IMPLEMENTATION.md)

## M47b PDF rendering

PDF Viewer owns an open file handle and the displayed viewport. A persistent worker
passes the handle to a private renderer that maps the file on demand,
rasterizes visible tiles and caches up to 16 MiB per document. The worker
checks native file revisions around each request and receives a complete
viewport over a pipe before installing it. The UI scrolls through a rolling
set of frames and prepares adjacent slices while idle. The renderer reuses
validated parser state within a decoded stream budget. A failed Open preserves
the previous document and renderer.
[Process lifetime, limits and testing](M47b-IMPLEMENTATION.md)

## M39a file actions and Properties

The File Manager and Find use a common userspace Open action, launcher
descriptor parser and file context menu. They pass native path arguments
under the requesting session's authority. Each File Manager maintains
its own directory and thumbnail jobs and edits ACLs through ordinary
VFS calls. Folder metadata uses bounded decoding and an atomic no-follow
open of the selected regular child. [File Manager contracts](M39a-IMPLEMENTATION.md)

## M40e file associations

A userspace MIME registry loads separate maps for extension classification
and launcher defaults from system JSONC. File Associations edits a sparse
personal layer, publishing each update atomically. File Manager, Find,
desktop shortcut activation and `open` share descriptor discovery and
default resolution. Legacy extension exceptions remain independently
resettable. The same Open
With control can use an owned dialog or a top-level window in the caller's
session. The authenticated account service admits command launches into
the signed-in desktop without changing terminal job cancellation.
[File association design](M40e-DESIGN.md)

## M39b shared graphical dialogs

The userspace UI library owns picker and message-box state. Applications host
dialogs on their existing compositor connections and perform file operations
with their own VFS permissions. The picker returns a counted pathname and
explicit overwrite intent. M46b provides the same implementation through the
installed `libgultall_ui.so.1` and the static build.
[Dialog behavior](M39b-IMPLEMENTATION.md) · [Dynamic ABI](M46b-IMPLEMENTATION.md)

## M36g desktop appearance

The managed Appearance app publishes personal preferences. The shell reads
the preferences and validates image paths with the signed-in user's file
permissions. It prepares wallpaper through the shared still-image decoder.
The private compositor role accepts one staged viewport-sized wallpaper
plane and publishes it with the shell
frame. The renderer pins it separately from the panel and launcher,
composites it beneath ordinary windows and uses its identity to detect
full-output damage. Settings and decoder ownership remain in userspace.
[Appearance and role contract](M36g-IMPLEMENTATION.md)

## M28e userspace settings

The shared Rust settings library reads system, machine and admitted personal
JSONC values through ordinary VFS handles. The C adapter supplies effective
JSON to the existing shell prompt schema. Editor uses a typed integer lookup
and the personal override writer. The settings library owns each parsed
snapshot and uses a fallible flat arena with iterative parsing, merging,
encoding and reclamation. It has no kernel service or process-global cache.
Personal writes publish a complete file through same-directory rename.
[Layering and file policy](fs_layout.md#configuration-and-service-definitions)

Init uses the same JSONC lexer and object merge with its existing ordered
service discovery and schema validation. It reads service and target
definitions from sibling directories in the system and machine trees.
The main supervisor retains membership and readiness edges and applies
the configured completion policy within each live scope. The kernel
checks protected executable snapshots and granted rights at spawn.
Recovery starts only the shipped console shell.
[Init schema and supervision](service-authority-proposal.md#configuration-model)

M36e's JSON Editor uses the same lexer with original source spans and
selectable comment handling. Its structured edits preserve unrelated source
and publish through ordinary native VFS permissions.
[Document and publication contracts](M36e-IMPLEMENTATION.md)


## Native NVMe and disk administration (M29a)

The supported USB-booted platforms install firmware-described VT-d units
before granting DMA to xHCI or NVMe. Each PCI requester has a separate
second-stage mapping. Native drives expose the common block geometry, I/O
and flush interface and use existing GPT and ext4 code for partition spans,
mounts, journaling and power checkpoints. The per-disk administrative gate
serializes layout changes and mount attachment and detachment. A common
registry publishes drives and verified GPT partitions
as typed devfs nodes, with collision-checked repeatable aliases where NVMe
identity is usable. Control handles pin the disk or partition. A generation
check prevents an operation on an old node from addressing a new partition
with the same name. In M29d the device ioctl handler checks the invoking
handle's rights and pins its open object. Metadata queries need only METADATA.
Mutation requires CONTROL. A cover approval retains the exact directory
location and salvage requires a separate WRITE and TRUNCATE handle to its
destination. The shared block layer still coordinates GPT validation and
publication. VFS owns mount topology and ext4 owns format, audit and recovery.
[Block-device ABI](SYSCALLS.md#native-block-device-ioctls-37-m29d)

M45f negotiates NVMe I/O queue pairs and admits multiple commands per pair.
The synchronous block interface retains its durability and partial-write
contracts. A per-controller gate protects command publication, completions,
DMA buffer ownership and retirement. The submitting threads release the
gate while they wait, so one slow command does not block completion of a
peer. [NVMe queue contracts and qualification](M45f-IMPLEMENTATION.md)

Production namespaces with storage available for manual
mounts use ramfs at /mnt for boot-local names. Before publishing the
namespace, boot attaches either the configured virtio-fs export or an empty
read-only filesystem at /mnt/host. The mount protects the reserved name
from removal. A manual mount can also cover a native directory elsewhere.
Open locations and child mounts pin the
attachment. Live unmount flushes under the ext4 checkpoint, verifies there
are no remaining pins under namespace topology protection, and prevents the
volume's orphan worker from issuing further I/O.
[Implementation and qualification](M29a-IMPLEMENTATION.md)

The M29c GPT editor stages layout and entry metadata changes in the
foreground process and edits them in a full-screen console view.
The kernel owns admission and publication. Under the per-disk gate it
checks the approval revision and freshly verifies both GPT copies against
the published layout. It validates the complete proposed table against the
usable bounds before retiring nodes or writing. Unchanged entries are
retained byte for byte. Partition data is outside the write path. The
alternate copy is flushed first,
and the resulting nodes are published together only after exact readback
of both copies. [Editor behavior and qualification](M29c-IMPLEMENTATION.md)

## Installation reservations (M30a)

The graphical installer reviews GPT edits and filesystem roles in userspace.
Each accepted disk plan belongs to one whole-disk open and its admitting
process. The per-disk sleeping gate checks the media and revision before
admission and orders each later storage stage. Reservations exclude competing
mutations between calls. Metadata queries and other disks remain available.
The owner acquires all target reservations before writing any tables. Since
M38c, reviewed installation operations take the review gate before disk gates.
Closing an installer handle detaches it under the handle-table lock, then
takes the review gate before checking reservation ownership. Admission can
observe the detach or publish ownership for close to invalidate. Closing a
required open or retiring the installer releases the entire reviewed set
after admitted I/O unwinds. Scoped storage fixtures use the per-disk gate
and release their own reservation.

Root and fresh data use private ext4 namespaces with ordinary VFS creation,
write and readback machinery. No application path can address these mounts.
The release archive preserves modes and links, and entry lookup through the
private namespace follows no links. A dedicated EFI transfer writes and
verifies the prepared image in page-sized chunks. Partition handles retain
the committed generation. Installation preserves explicitly retained data.
The release and boot selectors are checked as described in the design.
[M30a design](M30a-PREIMPLEMENTATION.md) · [Device ABI](SYSCALLS.md#native-block-device-ioctls-37-m29d)

## Filesystem inspection and recovery (M29b)

Filesystem reporting takes a retained VFS location. The mount identity and
canonical path come from namespace topology, native capacity comes from the
ext4 checkpoint, and the backing names come from the published disk registry.
The checkpoint is released before acquiring the disk gate. An input device
can provide a location-only METADATA handle without input authority. The
handle owns no stream, queue or input-domain registration.

Offline check and repair operate on the selected unmounted partition under its
disk administration gate. Check shares ext4 and JBD2 validation with the
normal mount path and performs a separate allocation and directory audit.
Repair admits only native interrupted-write recovery. Salvage reads verified
regular inodes directly and writes to another volume through its ordinary
checkpointed file operations. No damaged filesystem is attached to the
namespace during these operations. [Implementation and qualification](M29b-IMPLEMENTATION.md)

### M34c graphical Find

The compositor's Menu launches Find as a managed application under the signed-in
identity. Find uses the M31b pathname matcher and filesystem walker in a native
worker and hands counted results to the dialog in bounded batches. The dialog
retains results and launches Terminal or Editor through literal native arguments.
See [M34c process, cancellation and pathname contracts](M34c-IMPLEMENTATION.md).

### M34d session locking

Init suspends the compositor's seat reader and starts the existing userspace
greeter under a confined principal linked to the active login. The compositor
retains the session's windows during the display and input handoff. Init
verifies the owner's password, waits for helper retirement, and resumes
desktop input at a fresh seat boundary.
[M34d handoff, authentication and failure contracts](M34d-IMPLEMENTATION.md)

### Desktop surfaces and presentation

M36i delivers Paint, software frame pacing and bulk pixel uploads. M36j adds shared surface buffers under the same revision and damage model. The design distinguishes publication, producer reuse and backend output completion. [Desktop surface and presentation design](GRAPHICS-SURFACES.md)


## M40d File Manager transfers and directory watches

The compositor routes a physical drag through the active pointer grab and a
one-use release serial. File Manager interprets its own folder rows, confirms a
destination proposed by another window, and runs the ordinary VFS-authorized
transfer from the source process. Directory notifications extend fs_stat with
an ENUMERATE-authorized generation sample and cancelable wait. Native directory
conditions order generation changes with waiter registration. Each File Manager
window retains its current directory's open description and retires it on
navigation or close. [Design and failure behavior](M40d-DESIGN.md)
