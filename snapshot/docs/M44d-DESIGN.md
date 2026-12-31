# M44d physical RAM direct-map removal

**Approved for implementation.** M44d replaces the initial Limine boot
handoff and the fixed-offset physical mapping described in the architecture.
[Milestone contract](../milestones/44/44d.md) · [Existing architecture](ARCHITECTURE.md)

## Address-space contract

The first Gultall kernel instruction on the BSP and on each AP runs under
a root with no blanket RAM mapping. This applies to transition, scheduler,
and process roots. No kernel operation may turn a physical address into a
pointer by offset arithmetic or depend on a persistent alias of ordinary
RAM. A supervisor mapping must be traceable to an owned allocation, an
explicit boot or device resource, a page-table view, or a live temporary
mapping. A temporary identity mapping may cover the exact AP trampoline
pages it needs and must be retired at the end of the handoff. Firmware's
pre-handoff translation regime is outside Gultall's control.

Keep four-level paging and 4 KiB leaves. Preserve the current physical
address admission limits for this milestone and document them independently
of virtual placement. Preserve address-space privacy, guard pages, W^X,
zero-on-exposure, and the native VM ABI. Huge pages and additional restricted
execution roots can be designed against this contract in later milestones.

Today the fixed-offset alias serves frame allocation, page-table access,
heap backing, user-memory copies, CPU startup, and several device paths.
Treat the removal of `DIRECT`, `direct()` and the unrestricted
`Frame::ptr()` as source-level consequences of replacing those dependencies.
Keep per-thread guarded supervisor kernel stacks in the lower-half supervisor
range (`0x7000_0000_0000..0x7100_0000_0000`, `USER=0`).
[Memory manager](../kernel/src/memory.rs) · [Heap](../kernel/src/heap.rs)

### Upper-half virtual address layout

Every kernel and process root uses the following disjoint upper-half PML4
partition. Shared kernel PML4 entries are pre-populated before publishing
process roots; the recursive slot is initialized per root; the former direct
map range remains unmapped so sampled direct-alias addresses fault.

| PML4 slots | Virtual range | Ownership / sharing | Purpose |
| --- | --- | --- | --- |
| `256..384` | `0xffff_8000_0000_0000..0xffff_c000_0000_0000` | Unmapped | Retired direct-map range (must fault) |
| `384` | `0xffff_c000_0000_0000..0xffff_c080_0000_0000` | Shared | Per-CPU objects and guarded CPU stacks (boot, scheduler, IST, idle) |
| `385` | `0xffff_c080_0000_0000..0xffff_c100_0000_0000` | Shared | Physical frame metadata and extent tables |
| `386..418` | `0xffff_c100_0000_0000..0xffff_d100_0000_0000` | Shared | Kernel VA allocator (heap slabs, page allocations, IPC, DMA, scratch) |
| `418` | `0xffff_d100_0000_0000..0xffff_d180_0000_0000` | Shared PTEs, CPU-local use | Per-CPU temporary mapping slots, indexed strictly by CPU index |
| `480..484` | `0xffff_f000_0000_0000..0xffff_f200_0000_0000` | Shared | Explicit firmware, framebuffer, and MMIO device apertures (LAPIC at `0xffff_f000_0000_0000`) |
| `510` | `0xffff_ff00_0000_0000..0xffff_ff80_0000_0000` | Per-root (not shared) | Recursive page-table self-map (supervisor-only, NX) |
| `511` | `0xffff_ff80_0000_0000..0xffff_ffff_ffff_ffff` | Shared | Kernel ELF image (`0xffff_ffff_8000_0000`) and boot-record mappings |

## Frames and kernel virtual allocations

Normalize the physical memory inventory into disjoint extents. Record frame
state and batch bookkeeping in explicitly mapped metadata indexed by those
extents. Size this storage from the usable ranges and reservations so that
gaps in the physical address space consume no per-frame storage. Reserve
the bootstrap tables and metadata before publishing free frames. Remove
the intrusive links stored inside free frames and in pending commit batches.
Allocation hands out an owned frame handle containing a physical address.
Mapping borrows or consumes that handle according to the lifetime of the
mapping. Zero every fresh frame before exposing it to a new userspace owner
and supply initialized storage to existing kernel callers that rely on
zeroed allocation. Zero and copy frames outside the allocator lock using
bounded batches. Retain exact accounting through allocation failures,
partially funded commits, cancellation, and reclamation.

Use a fallible kernel VA allocator for stable lifetimes. Heap slabs, IPC
storage, CPU objects and stacks, and CPU-visible DMA buffers get explicit
mappings backed by owned or pinned frames. Store the VA alongside its backing
owner. A kernel VA allocation holds ownership until its users and
translations have retired. Leave physical frames and VA reservations private
until mapping can be published. Unwind both on failure. During bootstrap,
reserve the allocator's first metadata and page-table pages directly from
validated extents, so growing the kernel VA allocator cannot recurse through
the heap it backs.

Reserve the top-level entries for shared kernel VA ranges before publishing
process roots. Share their subordinate structures so a later mapping becomes
visible in every root without rewriting each process's top-level table.
Serialize shared kernel table mutation. On shared removal, invalidate on
every online CPU that could retain the translation, including CPUs currently
in process roots. Keep the retired backing and VA out of reuse until
acknowledgement. Because `sync::Lock` masks interrupts, synchronous broadcast
TLB shootdowns are permitted only in preemptible, interrupts-enabled (`IF=1`)
context (enforced by runtime assertion). Use deferred batched retirement for
shared kernel VA frees: `Drop` / unmap detaches the mapping and queues the
retired VA range and backing frames onto a retirement list without issuing an
immediate IPI; a preemptible `IF=1` drain flushes queued retirements in
batches with one broadcast shootdown when a batch threshold is reached, under
VA or frame pressure, or at an explicit retirement barrier (such as DMA
retirement or qualification accounting checks). Retain a small per-class
empty-slab cache (e.g., one slab per class) so routine slab hysteresis does
not churn shared kernel VA mappings. For process-private removal, retain the
existing active-root membership and acknowledgement protocol, including CPUs
switching roots. Published lifecycle metadata must cover both the mapping and
its backing.
[Kernel-half sharing](../kernel/src/memory.rs#L292) · [Current shootdown](../kernel/src/memory.rs#L1641)

## Page-table views and temporary frame access

Reserve one supervisor-only recursive top-level slot (`PML4[510]`) per root,
with NX on the recursive path. Initialize its entry to the physical address of
its own root. Build it independently when cloning the shared kernel top-level
entries. The recursive view reaches the active root's paging structures.
Partition page-table operations explicitly by root ownership:
- **Active-root recursive path** (`commit`, `unmap`, `protect`,
  `demand_page_locked`, `Resident::page`, `thread_stack`): pin execution to
  the active root with `PreemptGuard` only around non-allocating PTE reads and
  writes, and assert `read_cr3() == self.cr3()`. Because `Frame::alloc()`
  requires `preempt == 0` (`assert_allocation_context()`), never allocate a
  table frame or issue a shootdown while holding a recursive borrow; either
  pre-fund intermediate table frames (e.g., via `FrameChain`) before entering
  the recursive borrow or drop `PreemptGuard` before allocating and re-verify
  the walk on re-entry.
- **Inactive-root temporary-slot path** (`Space::new`, `map`,
  `private_region`, `private_write`, `remove_thread_stack`, `Space::drop`,
  `kernel_map`): walk and mutate page tables exclusively through per-CPU
  temporary slots, never through the recursive slot.

Stop before descending through an absent entry or a large-page leaf. When
detaching a table, retire translations for the affected mapping and recursive
table views before reusing the table frame. A root-wide invalidation with
acknowledgement is the initial policy for live table removal.

Reserve bounded per-CPU temporary slots at boot. Permanently map the small
set of PTE pages controlling them as explicit kernel objects so slot
operations can proceed without allocating, taking a sleeping lock, or
creating another temporary mapping. Use slots for building and reaping
inactive address spaces, initializing page tables before they are linked,
zeroing data frames, and copying pinned data. Temporary mappings are
supervisor-only, NX and non-global. Choose read-only access where sufficient.
The slot guard holds the backing pin, prevents migration and root changes,
and cannot escape into a blocking call. Check CPU and root ownership at
slot access and release.
Keep interrupt and NMI paths on their stable mappings or allocate a separate
context-specific slot when justified by the caller inventory. Establish
the maximum nesting from the call graph and fund any slots required for
forward progress before enabling users of them.

On release, clear the slot and invalidate its local translation before
dropping the backing pin or reusing the VA. Local invalidation suffices only
for a slot whose accesses are confined to the assigned CPU. Any mapping
accessible by other CPUs uses the shared or root-scoped invalidation rules.
Temporary-slot acquisition and release must be non-allocating and safe with
interrupts disabled (`IF=0`). Assert zero held temporary slots on `schedule()`
and `park()` entry.

Idle CPUs may replenish a shared reserve of 512 zeroed free frames, at most
eight per idle entry. The refill detaches frames under the allocator lock,
clears them through local slots outside that lock, and returns them to the
zeroed list only after the slots are cleared. The reserve is immediately
available to allocation and refill stops at low free memory. It schedules
no timers or extra wakeups.

Bulk leaf edits share a recursive borrow or one temporary table mapping per
short run. Release retires up to one leaf table plus empty ancestors with
one root-scoped shootdown. Only after acknowledgement does it return
frames in allocator-lock batches.

Perform VM lookup, demand population and any disk I/O before borrowing a
slot. Refactor VFS, ext4, and block I/O page-in paths (`memory/file.rs`,
`executable.rs`) to target physical `Frame`s directly rather than passing
persistent kernel pointers across blocking reads; block/DMA transfers write
into the target frame (or copy into it through a short-lived, non-blocking
temporary slot after completion) without holding a temporary slot across
blocking I/O. Replace `ramfs::page_bytes() -> &[u8]` with scoped slot-backed
`read`, `write`, and `digest` helpers that map one frame at a time. Reuse the
existing resident and removal guards to pin user mappings across copy
operations. For futexes, keep the existing serialization between the atomic
user-word load and waiter admission: `Resident::futex_word()` returns a pinned
`PhysAddr` tied to the `Resident` guard, and the temporary mapping is acquired
and released strictly inside the `bucket.lock()` (`IF=0`) critical section
(`bucket.lock()` -> `TempSlot::map_ro` -> atomic `u32` load ->
`drop(TempSlot)` -> `drop(bucket)`). During task construction, write initial
contexts into the lower-half supervisor stack (`STACK`) by mapping its backing
frames through temporary slots for the duration of the write. Running tasks
and CPUs use their actual guarded stack mappings.
[Resident memory and futexes](../kernel/src/memory.rs#L509) · [Task construction](../kernel/src/task.rs#L2322)

## Firmware, devices, and DMA

Copy validated ACPI and SMBIOS tables into owned storage where their consumers
need a stable view. Give live firmware operation regions explicit resource
mappings for the required lifetime, deduplicating and caching mappings by
physical extent so repeated runtime AML accesses (such as ACPI NVS polling in
`aml.rs`, which has no unmap callback) reuse the existing mapping without
leaking kernel VA space. Preserve the existing admission checks for ranges,
rights and cache types, including AML access to NVS and device regions.
Allocate kernel VAs for framebuffer and device apertures by resource identity.
Preserve write combining for the framebuffer (`PAT[5] = WC`, PTE bits `0x88`)
and the established MMIO cache attributes (`PAT[3] = UC`). Because hardware
reset initializes `IA32_PAT` (`0x277`) with `PAT[5] = WT` rather than `WC`,
explicitly program `IA32_PAT` to the canonical Gultall layout (`PAT[0]=WB`,
`PAT[3]=UC`, `PAT[5]=WC`, i.e., `0x0007010600070406`) after verifying CPUID
PAT support and following the Intel SDM Vol. 3A §11.12.4 cache-coherency
sequence: on the BSP in the UEFI loader before mapping or writing the WC
framebuffer, and on every AP in the trampoline/early `cpu_main` before
adopting `ROOT` or touching WC mappings. Retain `validate_device_cache()` on
every CPU as a mandatory invariant check. Track physical reservations and
overlaps independently of VA placement. Use that inventory for PCI BAR
allocation and to prevent conflicting aliases. The framebuffer console
receives the kernel VA at the handoff (pre-mapped by the loader in the
`PML4[480..484]` aperture with `IA32_PAT` configured so early splash and
`boot-panic-test` remain functional before `memory::kernel_map()`), with its
physical address and geometry validated independently.

Carry CPU VA, physical frame address, and device address as distinct values
for DMA. Give descriptors and buffers that must survive interrupts or
completion stable CPU mappings. Edit private IOMMU tables through explicit
or scoped mappings and preserve required cache maintenance before publishing
them. On retirement, quiesce the device, acknowledge IOMMU invalidation where
applicable, then retire CPU mappings and release frames when both lifetimes
have ended. Retain current device authority and isolation boundaries.
[Firmware and device mappings](../kernel/src/memory.rs#L849) · [DMA types](../kernel/src/dma.rs) · [VT-d implementation](../kernel/src/dma/vtd.rs)

## UEFI and multiprocessor handoff

Use a Gultall-owned UEFI loader for the shipped path. It loads and validates
the kernel ELF, collects the command line, memory map, ACPI and SMBIOS entry
points, framebuffer geometry and physical address, and boot-volume identity,
and supplies a versioned, owned boot record. Include exact physical extents
and release conditions for the image, stacks, boot record, paging structures,
and trampoline. Treat boot pointers as untrusted input until bounds,
alignment, range overlap, and provenance have been checked. Translate loader
data into physical descriptors or owned mappings. Fetch the final UEFI map
and complete `ExitBootServices` with the matching map key before transferring
control. Start the BSP on the sparse root with an owned stack, mapped entry
code, and the page-table and allocator bootstrap storage it needs.

Discover APIC topology from validated platform data (MADT). Because the UEFI
loader does not supply a Limine SMP list, parse MADT before rendering the
CPU-count inventory in `startup::inventory()`, or update the splash inventory
immediately after `acpi::validate()` so early-boot reporting remains accurate.
Start APs via a bounded startup trampoline and an owned handoff record. Map
only the required low transition pages and any entry objects needed until the
AP loads its final root. Enter the kernel with the expected cache (`IA32_PAT`)
and CPU control state and install the CPU's own stack, descriptor tables and
interrupt state before publishing it online. A delayed AP keeps its transition
resources pinned. On failed startup, report the failure and retain any
resources the CPU may still reference. Reclaim transition pages only after the
last dependent CPU has acknowledged the handoff and the mappings have been
invalidated.

Use a JSONC boot configuration file on the ESP (matching `VISION.md`) for the
Gultall UEFI loader, specifying default entry, menu timeout, kernel path,
command-line options, GOP mode preference, and recovery/diagnostic entries
(such as `m44-no-sci`, `m44-no-panel`, and `boot-details`). Preserve boot
selection, serial diagnostics, splash/version reporting, boot options, and
installed and recovery workflows. Update host image packaging, qualification
scripts, and Bitblast together so supported media carry the same loader,
JSONC boot configuration, and boot-contract version. Keep transition builds
using Limine available only during Step 1 runtime migration as intermediate
qualification builds; once the UEFI loader path is validated in Step 2, remove
the Limine boot adapter and `vendor/limine/` completely so no unused Limine
path remains in the repository. Stock Limine supplies a RAM direct map at
entry even if the kernel discards it immediately.
[UEFI boot services](https://uefi.org/specs/UEFI/2.10/07_Services_Boot_Services.html) · [Limine entry layout](https://github.com/limine-bootloader/limine-protocol/blob/trunk/PROTOCOL.md#memory-layout-at-entry) · [Current AP handoff](../kernel/src/arch.rs#L623) · [Bitblast boot configuration](../payloads/bitblast/execute.rs#L838)

## What the ASI proposals contribute

The Linux ASI proposal runs kernel code in a root that omits sensitive data
until it needs that data. M44d uses explicit mappings in every Gultall root
and makes no ASI security claim. The July 2026 `ALLOC_UNMAPPED` proposal is
directly relevant to allocation and zeroing. It supplies already-unmapped
frames and uses transient mappings scoped by address space and CPU. Its
deferred TLB invalidation depends on ownership and context rules. Adopt
preallocated slots and batched work. Start with eager local invalidation
before releasing the backing pin. Revisit deferred invalidation only if
measured costs justify it and ownership across frame reuse can be proven.
Recursive page-table access follows the Windows precedent and complements
scoped access to data and inactive roots.
[ASI overview](https://linuxasi.dev/) · [Unmapped allocator series](https://lwn.net/Articles/1085568/) · [Temporary mapping patch](https://lists.openwall.net/linux-kernel/2026/07/26/818) · [Microsoft on recursive paging](https://devblogs.microsoft.com/oldnewthing/20260422-00/?p=112255%2F)

## Implementation order and evidence

1. Add frame metadata, temporary mappings, recursive access, and the kernel
   VA allocator. Move VM, heap, scheduler, and device callers to them under
   the existing boot adapter. Cut over to a runtime root with no blanket RAM
   map and remove the fixed-offset runtime interfaces.
2. Bring up the UEFI loader, JSONC boot configuration, `IA32_PAT` setup, and
   sparse BSP/AP paths. Replace stock Limine in the shipped and qualification
   media, remove the unused Limine boot adapter and `vendor/limine/`, then
   validate the full boot contract on QEMU and the designated ThinkPad.
3. Record mapping inventories from the initial BSP and AP roots and from the
   running kernel and representative process roots. Walk actual page tables
   independently of the mapping constructors. Verify every upper-half PML4
   slot against the documented layout table, handle the recursive slot
   separately and verify that it refers only to paging structures. Compare
   ordinary leaf mappings with live ownership and reservation records.
   Include permissions, cache type (`PAT[5]=WC` for framebuffer, `PAT[3]=UC`
   for MMIO), covered physical ranges, and temporary slot occupancy. Check
   that no free managed frame has a CPU translation and that addresses
   formerly used as direct aliases for sampled ordinary RAM fault. Show the
   final AP transition root and its reclaimed ranges.
4. Exercise construction and allocation failures after each mapping stage,
   temporary slot reuse, exhaustion, `IF=0` acquisition (futexes), and zero-held
   assertions across `schedule()`/`park()`, active-root changes and recursive
   `CR3`/`preempt` checks, deferred batched kernel VA retirement under SMP
   spinlock contention, concurrent unmap and process exit, repeated runtime
   AML NVS polling without VA growth, and delayed AP handoff. Verify exact
   frame and VA recovery after draining deferred retirements. Cover demand and
   committed VM, frame-targeted file and executable paging, `ramfs` scoped
   access, futexes, IPC, shared surfaces, and DMA retirement. Boot QEMU with
   one and multiple CPUs and with low RAM and RAM above 4 GiB. On the
   ThinkPad, exercise installed boot and recovery, persistence, normal
   shutdown, input, display, and M44–M44c power behavior.
5. Compare matched page-fault, bulk commit/release, and user-copy workloads
   against the accepted base. Report slot maps, local invalidations, remote
   shootdowns, and bytes zeroed where instrumentation permits. Leave routine
   boot metrics to the milestone review procedure. Record the packaged
   version and retain the raw qualification evidence for independent review.
   [Milestone metrics](../milestones/README.md#boot-time-qualification)
