# M0 implementation specification

Status: consolidated 2026-11-07. Incorporates approved F1–F5 from [the foundational architecture](ARCHITECTURE.md). M0 implementation was subsequently authorized by the founder on 2026-11-07. This is the canonical qualification specification; [M0-IMPLEMENTATION.md](M0-IMPLEMENTATION.md) resolves the engineering handoff items below.

Read with [VISION.md](../VISION.md) and [Milestone plan](../milestones/README.md). Approval of document consolidation did not itself authorize kernel/build infrastructure work; the founder’s later implementation assignment supplies that authorization. No milestone amendments are implied.

## Delivered behavior

Boot x86-64 QEMU, enumerate usable RAM and CPUs, bring every supported enumerated CPU online, and run separately built A/B/C payloads in isolated ring-3 address spaces with timer-driven preemption and real parallel execution. Ordinary kernel execution is also preemptible, with explicit short non-preemptible regions as specified in the approved F4 contract. Payloads print through a syscall. Dynamic task populations, cleanup and recoverable resource failure are required. There is no VFS, init, persistent storage, desktop or public process-spawn API in this milestone.

Use three linked-in executable payload images with explicit segment/entry descriptors, installed through the same fallible process constructor used by tests. This is disclosed bootstrap scaffolding, replaced by VFS ELF loading at M10; never a permanent three-entry task table. A/B/C workloads include userspace computation between output calls. Test workloads include one that never voluntarily yields or calls the kernel.

## Review checkpoints

1. Boot and memory: validate handoff, establish owned mappings, exceptions and physical allocator; report CPU inventory and memory categories. Bootable diagnostic image, not M0 completion.
2. Isolated execution: run payloads at CPL3; exercise invalid syscall pointers, user protection faults, process exit and resource reclamation. Still not M0 completion.
3. SMP execution: all CPUs own interrupt/timer state; concurrent scheduling, involuntary userspace and kernel preemption, migration and race-free idle entry pass qualification. Only then assess M0 completion.

Each checkpoint leaves a bootable artifact and records limitations. Contracts in [the foundational architecture](ARCHITECTURE.md) apply from the mechanism's first appearance.

## Cross-subsystem interface contracts

Names below identify operations, not frozen Rust signatures or a public ABI. Concrete representations belong in the handoff items at the end of this document. Every implementation documents its errors, caller context, ownership transfer, and synchronization.

| Interface | Success and ownership | Failure and concurrency |
| --- | --- | --- |
| Boot handoff adoption | Produces validated kernel-owned metadata plus tracked reservations for still-live storage. | Reject unsupported or malformed essential input with a boot diagnostic; never reclaim storage referenced by a CPU or firmware facility still in use. |
| Frame allocation/release | Returns exclusive ownership of aligned managed frames; release requires ownership and absence of live mappings/users. | Exhaustion returns an error. Reserved/device frames are excluded. Zero frames before user exposure; callers do not hold scheduler locks. |
| Address-space construction/mapping | Address space owns page tables and mapping references; mapping permissions and virtual reservations are explicit. | Failed construction unwinds without publication. Validate ranges and overlap. Any transferred frame is either retained by a successful mapping or returned/released according to the documented error contract. |
| Address-space activation/retirement | CPU activation and mapping-generation checks interlock with invalidation; retirement prevents new activations and waits for existing users. | Never reuse frames on the strength of local invalidation alone. A failed acknowledgement cannot be treated as permission to free memory. |
| Process/thread construction | Takes payload/entry descriptors, constructs private state, and publishes a runnable thread only after all fallible setup succeeds. | Roll back stacks, frames, tables, identities and references on every failure. The same constructor serves A/B/C and variable test populations. |
| Scheduling and migration | Queue or CPU holds the execution reference; transfer preserves unique membership and full continuation. | No allocation under queue locks. Define lock order and the point at which the old CPU relinquishes execution ownership. |
| Exit/reap | Exit makes a thread unschedulable; a different safe context reclaims its execution resources after quiescence. | User fault termination cannot require an allocation to make progress. Ordinary faults remain process-local; kernel invariant failures are diagnosed separately. |
| User copy | Checks the entire requested range and access rights; holds mapping/frame lifetime stable during the transfer. | Recoverable access failure returns a defined error or partial count. No potentially faulting access under spinlocks; no raw user pointer escapes to formatting/device code. |
| Console write | Consumes a bounded copied kernel buffer and returns the actual byte count. | User copy precedes device locking; bounded polling returns a documented timeout/error or partial count. Serial serialization protects only the device. |

An operation that becomes visible to other CPUs has a documented publication point and memory ordering. Process construction cannot expose a half-initialized thread; rollback cannot destroy an already published object as though it were private. Debug assertions should check these invariants without becoming the only mechanism enforcing them.

## Build and engineering requirements

Implement a Cargo workspace separating kernel, architecture-neutral testable components, ABI declarations, payloads and host tooling only where boundaries are useful. Pin Rust toolchain, bootloader/protocol, dependencies and image tools; commit lockfiles and artifact checksums/provenance. Prefer a stable toolchain; document and isolate any necessary unstable feature. Kernel/payloads use no_std with explicit target/linker settings, no red zone for interruptible kernel code, aborting panic handler, and no unintended host runtime dependencies.

Document exact clean-checkout commands for build, QEMU boot, focused tests and qualification. The approved project tooling interface is `just`, with recipes in a repository-root `justfile`. Provide `just build`, `just run`, `just test`, `just fmt`, `just lint`, and `just qualify-m0`; these recipes do not exist yet. Recipes may invoke Cargo and other underlying tools. Document prerequisites, including `just`, and use these entry points in contributor workflows. Build a UEFI disk image for QEMU/OVMF, retain kernel symbols and enable a GDB stub only in explicit debug runs. Never require an AI tool to build or test. Use synthetic disposable image files; no physical-disk writes.

Record firmware/QEMU versions, machine configuration, CPU model/features, accelerator and CPU count with test results. M0 originally used a pinned TCG configuration. Following M21, functional and concurrency qualification use explicitly configured KVM with the pinned QEMU machine and CPU settings on a host capable of running multiple vCPU threads concurrently. Qualification requires actual parallel guest CPU execution, not merely interleaved serial output. Pin configurations rather than relying on changing host defaults.

Formatting: rustfmt check; Clippy all-target checks for supported targets with warnings denied, including unsafe_op_in_unsafe_fn and undocumented unsafe blocks. Allow exceptions only at narrow documented sites. Public interfaces document ownership, failures and concurrency; unsafe blocks cite specific invariants. Review every allocation path, including collection growth and reference creation, for recoverability. Cross-subsystem contracts must also represent failures implied by known later requirements, even if their initial implementations always succeed. Document failure ownership and cleanup, and review the next foreseeable consumers to avoid interfaces that would need extensive rearchitecture or wholesale replacement. Do not implement unused subsystems merely to satisfy this contract requirement. No blanket assertion that allocator abort is acceptable.

Host tests cover pure range arithmetic, memory-map normalization, allocator ownership and task-state transitions. Guest tests exercise real page tables, privilege transitions, timers, interrupts and cross-CPU reclamation. Test-only fault injection must be separately selectable and absent from the normal demonstration. Structured guest evidence contains CPU/thread IDs, state transitions and counters; a host transcript parser observes it rather than fabricating guest work.

## Acceptance matrix

| Case | Required evidence |
| --- | --- |
| Boot matrix | Boots with 1, 2 and 4 vCPUs and 128 MiB, 512 MiB and 2 GiB RAM. Reports discovered/online CPU counts and usable/free/reserved byte totals; totals reconcile with the supplied memory map rather than the configured RAM label. All advertised supported CPUs online, or explicit failed qualification with diagnostic. |
| Userspace | Debugger or guest exception-frame evidence verifies CPL3 execution and user-owned CR3/mappings. A/B/C run in distinct address spaces. Ring-3 privileged instruction and kernel-memory access fail locally. |
| Preemption | On one vCPU, a no-syscall busy workload cannot starve A/B/C. Guest timer/context-switch records prove involuntary switches and each runnable workload progresses within 100 timer quanta under the test load. Host timeout reports infrastructure failure separately from guest assertion failure. |
| Kernel preemption | On one vCPU, a test-only long-running kernel workload with no blocking or voluntary scheduling calls is involuntarily switched out while a peer progresses. Verify the interrupted kernel continuation resumes correctly. Nested preemption guards suppress switching until the outermost guard is released; a pending reschedule is then honored safely. Exercise timer and reschedule-IPI paths, interrupt-state restoration and CPU-local access during migration. Test-only guards/workloads do not justify long production critical sections. |
| Parallelism | On at least two vCPUs, two ring-3 workers publish progress through explicitly granted test shared pages without voluntary yielding. Record worker-to-vCPU assignments, per-CPU progress, rendezvous completion and guest deadlines, together with the parallel-capable execution configuration and host evidence of concurrent vCPU execution. Overlapping guest active flags or serial alternation alone can result from interleaving and do not prove parallelism. The test mapping is not normal cross-process access. |
| Migration | A test requests migration through the scheduler's internal interface; the same thread resumes on another CPU with registers, stack and architectural extended state intact. No simultaneous ownership or duplicate run-queue membership. |
| Isolation and copying | Process A cannot read/write B's private page or supervisor memory. Noncanonical, wrapping, unmapped and boundary-crossing syscall buffers produce defined errors/partial counts, with no kernel fault. A/B/C survivors continue after a malicious task dies. |
| Population and teardown | Create and reap at least 100 sequential batches of 17 test processes through the ordinary constructor. Reusable resources return to the baseline, excluding explicitly bounded caches. Reuse of an identity cannot target a previous process. Counts are test parameters, not kernel capacities. |
| Exhaustion | Inject failure at each fallible process-construction allocation and exercise a low-memory guest. Partial address spaces, stacks and queue entries are reclaimed; an error reaches the caller and existing tasks progress. A genuinely unbootable memory budget emits a fatal boot diagnostic rather than claiming runtime recovery. |
| Idle | After all workloads exit, every CPU reaches its idle instruction. A timer/IPI wakes idle CPUs and scheduled work resumes. Trace/instrumentation verifies sleep entry and absence of a polling loop; host CPU utilization alone is insufficient evidence. |
| Interrupt/lock stress | Repeated timer interrupts, remote wakeups, migration and process exit preserve invariants. Review lock order, preemption-disabled and interrupt-disabled intervals, idle wake races and lifetime reclamation. Check that blocking in atomic/interrupt context is rejected by debug assertions and that guard nesting and pending rescheduling survive context switches correctly. Include extended-register patterns to detect state leakage. |
| Independent review | Founder or separately assigned reviewer inspects actual code, guest evidence and error paths. Implementation report is not its own qualification approval. |

Normal serial output must stay useful: boot summary, A/B/C output and actionable faults. Qualification counters can be opt-in. Serial writes use bounded polling/timeouts in M0, disclosed as a device-specific diagnostic limitation; they cannot become a permanent busy-waiting system-service strategy. No scheduler lock is held during serial output.

## Handoff gates

F1–F5 and the M0 checkpoints are approved. The following ordinary engineering details are resolved in M0-IMPLEMENTATION.md, which supplements this specification. Resolve them within the accepted architecture; escalate only consequential departures to the founder.

| Open item | Required handoff artifact |
| --- | --- |
| Dependency and platform baseline | Exact Rust, Limine/protocol, QEMU/OVMF and image-tool revisions; license/provenance review; target CPU features, APIC modes and supported timer reference/fallback. Do not infer ThinkPad support from QEMU. |
| Boot ownership | BootInfo field/schema definition, reservation categories, CPU startup states, acknowledgement/reclamation boundary, and timeout behavior matched to the pinned protocol. |
| Memory layout | Exact virtual-region boundaries, physical-address limits, mapping/cache attributes, bootstrap metadata sizing, and allocator ownership/error interfaces. Include address-space activation, invalidation and teardown ordering. |
| Entry and context ABI | Concrete syscall numbers/errors, payload entry/stack convention, trap/context layouts, syscall stack transition, GDT/TSS/IST and interrupt assignments, enabled extended-state set and kernel SIMD policy. |
| Scheduler and synchronization | State/ownership transition table, lock-order table, preemption bookkeeping across switches, queue migration and remote wake protocol, idle handshake, and reclamation procedure. |
| Build and test manifest | Intended exact `just` entry points and arguments, target/linker flags, boot image contents, test configurations, timeout policy, parallelism evidence collection and expected guest result schema. The founder has authorized implementation of these recipes. |

The architecture document contains the governing invariants; the interface table in this specification defines ownership at the boundaries. The open items supply concrete representations and protocols, not an invitation to redesign approved choices.

The founder’s explicit M0 assignment authorizes implementation within the approved F1–F5 contracts. Concrete engineering choices are recorded in M0-IMPLEMENTATION.md; consequential departures still require founder approval. Before calling M0 complete, attach exact build/run commands, test outcomes, artifact hashes, known limitations, independent review findings and their disposition. M1's physical boot remains unqualified until observed on the designated machine. Document consolidation itself runs no guest qualification tests.
