# M5: Committed memory and OOM recovery

## Focused design review

M5 reuses the approved M3 eager-allocation contract and M4 fault-exhaustion policy.
Call 3 is the fully committed mode: success owns zeroed physical data pages and
all intermediate page tables for the complete interval, installed with the requested
permissions. Subsequent permitted access needs no allocator operation. Demand
allocation (call 5) promises neither backing nor commitment. No lazy commitment,
backing-store reservation, quota, victim selection or new ABI is introduced.
These choices preserve accepted observable behavior and failure policy.

Admission is transactional acquisition of actual frames, including metadata and
tables. There is no estimated RAM budget that can overpromise table overhead.
Concurrent callers compete through the existing per-frame allocator lock; they
can fail with -12 and roll back while another allocation succeeds. A failed
fresh allocation is absent; a failed reservation conversion remains reserved.
Already successful commitments cannot be consumed by demand allocation. Whole
release or process retirement ends the guarantee. Permission violations still
fault, and a process can still be terminated for its own demand exhaustion.
This is eager commitment rather than conventional lazy reserved backing, with
higher up-front zeroing/mapping cost and immediate residency.

## Loader ownership (BOOT-001)

After the initial usable-RAM allocator is initialized, the BSP fallibly copies
the validated memory inventory into a linked sequence of kernel-owned pages.
Page capacity follows the page size; map population has no fixed ceiling. A
private builder returns every page on failure before publication. The snapshot
and ACPI-root scalar persist; CPU IDs/BSP ID and framebuffer layout are copied
into their existing owned records. Firmware tables remain reserved.

Every CPU's release publication of `online` occurs only after the nonreturning
assembly pivot to owned stack/root, global-TLB flush, and installation of its
own GDT/IDT/TSS/syscall/timer state. The BSP acquire-observes every acknowledgement
before invalidating loader request access and transferring complete kind-5 pages
to the allocator. Delayed APs retain all loader storage until they acknowledge.
ACPI, firmware, device, kernel and partial boundary pages are never reclaimed.
Reclamation is boot-only before task publication; there are no allocator clients
running concurrently. Frame allocation zeroes reused loader pages as usual.

Qualification injects every snapshot allocation failure, delays AP entry until
the BSP observes incomplete startup, poisons returned loader pages, checks the
exact free-frame increase, and tracks reclaimed frames in the existing ownership
checker. The original BOOT-001 obligation remains subject to independent review.

## Commitment accounting and concurrency

Dynamic region state distinguishes Reserved, Committed and Demand. A committed
region records permissions and full residency. The global atomic committed-page
count increases only after the whole population transaction succeeds; failed
construction never charges it. Whole-region release discharges after unmapping;
retirement discharges when its logical region is destroyed, with the physical
hierarchy then reclaimed by the preemptible reaper. The count measures outstanding
dynamic data-page promises, excluding boot image/stack pages, tables and in-flight
transactions. Those frames remain accounted by actual allocator ownership.
It is a relaxed diagnostic statistic, not a free-frame snapshot, admission quota,
ordering barrier or userspace statistics ABI. Tests read it at quiescent barriers.
Its maximum follows actual managed backing within the existing physical envelope.

M3's sole continuation per Space, active-root invalidation and flush-before-transfer
rules remain in force. Atomic accounting adds no global VM execution lock and no
long interrupt-disabled operation. Concurrent commits can make independent progress;
partial transactions may transiently hold resources but cannot steal existing
backing. Allocation failure rolls back preemptibly; release/retirement allocate
nothing and work at zero free frames. M6 must still replace single-owner VM/TLB
assumptions before introducing shared-Space threads.

## Observable behavior and qualification

Normal A commits 16 pages through call 3, verifies zeros and writes, requests a
1 TiB committed interval that fits virtual space but exceeds qualified guest RAM,
and checks -12 and intact prior contents. It then touches previously untouched
committed pages, verifies writes, releases, and reports `COMMIT: ... PASS` through
the mirrored console. The prior VM report, 1 TiB sparse-demand demonstration and
continuing A/B/C workloads remain. The 1 TiB request is a demonstration size,
not an allocation limit; on an exceptionally large machine with sufficient backing
the demonstration would need a larger request. No ELF command interface exists yet.

`just qualify-m5` boots real one- and four-CPU guests with 128 MiB. In addition to
the inherited isolation, rollback, preemption, migration, ownership and reaper
regressions, an independent userspace survivor commits 257 untouched pages. The
guest driver consumes remaining free frames using owned pressure storage, checks
fresh and reserved commit failures, and releases the survivor to verify/read/write
all committed pages with **zero** free frames and zero demand populations. Only
then does a separate userspace victim execute a missing-page write and terminate
under the accepted demand-exhaustion policy. The survivor observes termination
and exits normally. Reaping returns both processes' resources, pressure storage
is released, and the same failed reservation conversion succeeds again. Exact
commitment/frame baselines and concurrent-worker accounting are asserted.

Qualification-only syscall barriers control timing; memory operations and the
victim's fault use production mechanisms. The host only observes evidence. No
new IPC, spawn, heap, OOM victim policy or resource quota is implied. Real hardware
preservation requires an actual ThinkPad test and remains unverified here. The
M4 physical-testing exception does not apply automatically to M5.
