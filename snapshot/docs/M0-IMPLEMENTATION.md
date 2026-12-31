# M0 implementation contracts

Implementation authorized by the founder's M0 assignment and foundation-commit
instruction on 2026-11-07. Base: `6c197b3c90524dd9b5160173e07b5f939922a443`.
This authorization supersedes the preparation documents' historical “not authorized”
wording; it does not approve changes to F1–F5 or acceptance criteria.

## Concrete baseline

Rust 1.99.0, `x86_64-unknown-none` (soft-float kernel, no red zone), static kernel,
abort on invariant failure. No external Rust dependencies. Limine v9 binary branch
commit `ee5d29cd0a8034612dcd1df3f00052480db785c5`, paired `limine.h`, base revision 3,
API revision 1 layouts. Vendored EFI binary and header are BSD-0-Clause, as recorded
in their accompanying license. The later standalone protocol revision is not used.
Build tooling: Python 3, clang/LLD, mtools. Local platform: QEMU 11.1.3,
edk2-ovmf 20260812-10.fc45, mtools 4.0.49, xorriso 1.5.8 (not used by image build).
`vendor/limine/SHA256SUMS` records dependency integrity. This is QEMU qualification,
not a statement of physical-machine support.

QEMU baseline: q35, multi-thread TCG, qemu64 with NX/FXSR/SSE/SSE2, 4-level paging,
xAPIC (8-bit hardware ID space), PIT channel 2 calibrates each local APIC timer over
10 ms. PIT access is serialized; calibration has a bounded poll failure. No TSC
frequency, synchronization or invariant-TSC assumption. Unsupported CPUs/platforms
fail boot. APIC MMIO is mapped UC. Legacy PIC is masked; LAPIC timer vector 64,
reschedule IPI 65, spurious 255; exception vectors retain architectural numbers.
NMI, machine check and double fault use a private per-CPU IST with lock-free fatal
containment. Ordinary unexpected exceptions in userspace terminate that process.

## Memory and ownership

4 KiB pages, physical RAM below 64 TiB (direct-map virtual extent). Boot memory map
must be sorted, disjoint and non-overflowing. Only complete usable frames enter the
allocator. Free pages contain the allocator's intrusive link; allocated pages have
a unique non-Clone `Frame` owner. Frame allocation zeroes outside the allocator
lock; Drop returns a frame. Page tables consume leaves only on success. Private
construction rolls back through ownership-based destruction. All allocation paths
return errors; there is no Rust global heap or aborting collection allocator.

Virtual regions: user [0x1000, 0x600000000000), supervisor thread stacks
[0x700000000000, 0x710000000000), direct map [0xffff800000000000,
0xffffc00000000000), permanent CPU stacks from 0xffffc00000000000, MMIO from
0xfffff00000000000, image from 0xffffffff80000000. Thread stack has an unmapped
bottom page and four mapped pages; CPU boot, scheduler, IST and idle stacks have
separate guards. Initial payload text 0x400000 RX, private data 0x600000 RW/NX,
user stack 0x800000 RW/NX. User stack has unmapped neighbors. Kernel mappings are
supervisor only, NX except text; direct-map text/rodata aliases are read-only.

Bootloader-reclaimable storage is deliberately retained, including responses,
bootstrap page tables, and AP entry records, for the lifetime of M0. It never enters
the managed allocator. M5 supersedes this M0 retention policy with the
[all-CPU reclamation barrier](M5-IMPLEMENTATION.md). M0 traded reclaimable RAM
for a simple safe handoff, with
all retained bytes reported reserved. Firmware tables remain retained. CPU objects
and their permanent stacks are allocated according to the discovered population.
Boot-time failures are fatal and never presented as runtime recovery.

Process address spaces own their lower-half tables and frames; upper-half mappings
are shared and permanent. M0 does not mutate published user mappings. One thread
owns each process; the separately owned Space has no back-reference to the thread.
Each process currently uses the same supervisor virtual stack range in its own
root. M6 must allocate distinct thread stack slots when sharing roots.

## Entry, scheduling, synchronization

GDT selectors: kernel code 8/data 16, user data 27/code 35, TSS 40. SYSCALL ABI:
RAX number, RDI/RSI/RDX/R10/R8/R9 arguments; RCX/R11 clobbered. 0=console_write
(pointer, length), 1=exit; unknown=-38, invalid address=-14. Console calls copy at
most 256 bytes and return the actual count. Mapping-checked copies read physical
RAM aliases pinned by process ownership, avoiding raw user-pointer faults. No
mapping can disappear while the process is executing. Zero length still requires
a canonical user pointer. COM1 has bounded polling; failure yields a partial count.

SYSCALL swaps to trusted GS, saves user RSP in a CPU-local slot, establishes the
thread stack, saves all GPRs and FXSAVE state, then enables interrupts. Interrupts
swap GS only for user entry. NMI-class fatal handlers never use GS, including in
swap windows. Return uses IRETQ, never SYSRET. Unsupported extended state and
FSGSBASE/PCID are disabled. Kernel target prohibits SIMD use; assembly preserves
x87/SSE state on every entry and exit. Context is 528 aligned bytes (FXSAVE plus
trap pointer); Trap is 176 bytes (15 GPRs, vector/error, five IRET words).

Construction -> runnable queue -> running CPU -> queue or retirement. Each queue
or CPU has exclusive ownership of its task pointer. Every interrupt pivots to a
permanent CPU scheduler stack before relinquishing the old task. It flushes CR3 to
the permanent kernel root before enqueueing or destroying the task. A task can
therefore migrate only after its old CPU has stopped accessing its address space.
PCID is disabled and every activation reloads CR3, including after migration. There
are no concurrent threads per root in M0; no remote CPU may retain an active root
at retirement. This is the M0 quiescence protocol, not a live unmap implementation.

Per-CPU FIFO queues provide round-robin scheduling. Queue transfers release the old
queue before acquiring another (no nested queue locks). Allocation and copying
precede publication. Allocator, serial and queue locks have disjoint critical
sections; queue locks never cover serial output, allocation or page-table teardown.
IRQ-safe RAII locks mask interrupts locally before acquisition and restore prior
IF only after release; guards are neither Send nor Sync. They suppress local
preemption while allowing other CPUs to run. Ordinary syscall Rust code executes
with IF enabled and can be involuntarily preempted.

Idle checks the queue with IF clear then executes STI;HLT; producers publish before
IPI. A wake in the enable/halt window is therefore not lost. Periodic local timers
remain enabled in idle. No polling loop substitutes for idle sleep.

## Checkpoints and remaining evidence

The first checkpoint built the full image and observed 4/4 CPUs online and A/B/C
output. Host range/identity tests and normal Clippy checks passed. This is a
checkpoint, not full M0 qualification: negative tests, population/reclamation,
explicit preemption guards, migration/state patterns, ACPI reconciliation, startup
deadlines and the qualification harness are still under development.

## Completed engineering handoff

The earlier checkpoint list is historical. The implementation now validates ACPI
RSDP/XSDT/MADT checksums and reconciles every enabled xAPIC CPU against Limine.
Per-CPU timer calibration precedes online publication. The BSP bounds startup
polling at 100 million inventory checks; a timeout reports discovered/online counts
and never recycles a delayed AP's storage. This is a bounded diagnostic poll
budget, not a calibrated wall-clock deadline. Boot-time calibration similarly has
a bounded reference-device poll budget. Failure to online any CPU fails boot.

Physical and virtual addresses have distinct checked types at frame/mapping/root
activation interfaces. Pure memory-map accounting rejects overlaps/overflow,
handles sub-page usable fragments and avoids allocating metadata for sparse holes.
Free-list metadata occupies only free pages; each allocated Frame owns one page.
There is no separately allocated fixed-size allocator bitmap.

Saved contexts also contain DS/ES/FS/GS selectors. FS/user GS bases are zero in the
M0 ABI (no TLS setter; FSGSBASE and userspace WRMSR are unavailable). GS reloads
restore the trusted CPU base before further access; NMI-class handlers avoid GS.
Return checks reject invalid RIP/RSP/selectors locally and strip NT/VM/IOPL from
user flags before IRET. FXSAVE/FXRSTOR preserve x87/MMX/SSE state on every entry.
Unsupported XSAVE/AVX state is disabled. Compile-time assertions check assembly
field offsets. Payload tests verify callee-saved GPRs, user stack content, segment
selectors, x87 and all sixteen XMM registers across twenty requested migrations;
separate tasks check clean initial SIMD state.

Task state assertions implement Ready -> Queued -> Running -> Ready/Retired.
Context pointers and links are UnsafeCells because a suspended syscall can retain
an immutable Task reference; only the current execution owner or queue lock may
mutate those cells. Run queues never contain a currently executing continuation.
CPU-local mutable cells require local exclusion. Nestable non-Send preemption
guards suppress switching while permitting timer/IPI delivery; outer release
honors pending rescheduling. Frame allocation explicitly rejects interrupt/atomic
contexts after startup. Queue/CPU transitions allocate nothing. All interrupt
sources with enabled routing have handlers; unexpected vectors are fatal. EOI
precedes timer/IPI scheduling. IPI register programming masks local interrupts and
bounds delivery-status polling to prevent split destination/command writes.

Retirement in M0 frees a fixed payload layout from the CPU scheduler stack. No
allocation is required to terminate a process. The lower-half table traversal is
bounded by this milestone's text/data/stack layout. General large mappings at M3
must move potentially lengthy reclamation to thread context; interrupt-time
teardown must not become a general address-space destruction service.

`just qualify-m0` builds the opt-in workload and runs the full nine-case matrix;
`--single --cpus N --ram M` selects focused runs. Guest assertions cover every
constructor allocation failure, real exhaustion with a preemptible surviving
thread, invalid pointers/return stack, user privilege and page protections, kernel
preemption, nested guard deferral, migration/register preservation, 100 batches of
17 real scheduled processes, frame baseline recovery, and idle wakeups. Shared
worker mappings are explicit test-only borrowed grants: the driver owns the frame
until both spaces retire, and leaf teardown does not drop that borrowed ownership.
This does not implement a production shared-memory API.

Guest results are structured serial records; the parser only checks observed
records. Host Linux schedstat deltas during the shared-worker phase must exceed
wall time across at least two vCPU threads by 5%, proving actual overlap rather
than inferring parallelism from runnable flags or serial alternation. The manifest
records the measured intervals, actual commands, tool pins, firmware/image/kernel
hashes, Python/Rust versions and CPU affinity. Host timeout (120 s), guest assertion
and missing concurrent-execution evidence are separate failures.

Idle qualification additionally counts interrupt frames whose saved RIP is the
instruction immediately after `HLT`, on each CPU. Passing requires at least three
such observed wakes per CPU; entering the idle polling function alone is not
sufficient evidence. QEMU overlays use the workspace build directory for temporary
files and the base image is never modified by a guest run.

Nonblocking deferrals are proposed in `qualification/debt/BOOT-001.md` (retained
loader RAM, resolve before M5) and `VM-001.md` (bounded M0 interrupt-time teardown,
move to a preemptible reaper before arbitrary M3 mappings). No pre-existing debt or
previous implementation review findings were present in the supplied foundation.
The independent reviewer decides whether these deferrals are acceptable.
