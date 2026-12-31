# M4: Demand paging and overcommit

The founder approved the [focused design](M4-DESIGN.md), including process-local
termination on demand-fault exhaustion. This is local implementation work, not
independent milestone acceptance. M5 retains committed memory and its qualification.

## Observable capability and ABI

Normal program A preserves its M3 eager-memory demonstration, then allocates a
1 TiB virtual region with call 5. It touches 256 pages spaced 4 GiB apart, checks
initial zero contents, writes and verifies both ends of each touched page, and
releases the complete region. It continues its original workload alongside B/C.
Qualification checks exact hardware-fault and resident-page counts separately.
Console copy population increases residency without counting as a CPL3 hardware
fault. The userspace demonstration reports its own sparse-page verification and
release. Successful demand faults produce no console output.

Calls 0–4 keep their M3 behavior. In particular, call 2 reserves inaccessible
address space; call 3 eagerly populates a fresh allocation or whole reservation.
Only explicit call 5 enables demand population:

| Call | Arguments | Result |
| --- | --- | --- |
| 5: vm_allocate_demand | RDI=base (0 for automatic placement), RSI=length, RDX=permissions | Region base or negative errno |

An explicit interval must exactly identify a whole unallocated dynamic
reservation. Length is a positive multiple of 4096; explicit bases are page
aligned and the whole interval must fit `[4096, USER_END)`. First-fit placement
excludes existing regions and guards. Permissions accept only R=1, RW=3 or RX=5;
write/execute without read and writable executable mappings are rejected.
Allocating an eager/demand region again, changing permissions, and partial
release remain unsupported. All anonymous backing is private and zero-initialized.

Return -22 for invalid arguments, permissions or region state, and -12 for
metadata/virtual-space exhaustion. Success reserves virtual space and authority
to populate pages, with **no physical backing or commitment guarantee**. A fresh
call needs one fallibly allocated metadata frame; transitioning an existing
reservation requires no allocation. Failure leaves existing reservations intact
and fresh allocations absent. Call 4 synchronously returns resident leaves,
newly empty tables and metadata before success; validation failure changes nothing.
Release and destruction need no allocation, including at zero free frames.

## Fault entry and execution ownership

`entry.S` distinguishes CPL3 #PF after saving every GPR, SIMD/x87 state and segment
selector. It captures CR2 into the second dispatcher argument while IF is clear,
before enabling interrupts or permitting migration. The saved context and the Rust
call remain on the task's private supervisor stack. The fault handler is ordinary
preemptible task work, not scheduler interrupt work. Other exceptions, timers and
scheduling IPIs retain the permanent CPU scheduler-stack path.

`page_fault_dispatch` validates the return frame and accepts only supported user
nonpresent read/write/fetch error codes (4/6/20). It checks membership in an explicit
demand region and permission for that particular access before allocating. Missing
plain reservations, guards, out-of-range addresses, protection/reserved-bit faults,
and forbidden accesses are never populated. Kernel faults remain fatal kernel
diagnostics; user-pointer copying never dereferences a faultable user address.

On success, the complete saved context is restored and IRET retries the original
instruction. On failure, a bounded diagnostic distinguishes demand exhaustion
from invalid access. The handler requests nonreturning termination through the
existing scheduler/reaper path, so no abandoned fault continuation can be requeued.
There is no attempt to continue a failed memory instruction or choose another
process as an OOM victim.

One execution continuation owns each Space, including its metadata and any
suspended syscall/fault. A timer may suspend or migrate this continuation; it does
not create another accessor. Existing scheduler publication still occurs only
after leaving the old private stack/root and flushing CR3. Every reactivation
reloads that Space's root before resuming either user or kernel instructions.
No CPU-local reference crosses a preemptible region in the production fault path.

## Mapping, rollback and sparse lifetime

Regions have explicit reserved/eager/demand states and demand permissions/counters.
Metadata remains a fallible, Space-owned sorted list; there is no fixed region or
page population limit and no array proportional to virtual size. Present PTEs own
resident pages. Dynamic leaves are USER and NX unless execute was requested.

The same allocator and live page-table publication helpers serve eager allocation,
demand faults and copy population. Initialization precedes publication. Aligned
volatile u64 entry access tolerates hardware A/D updates without Rust references
to page-table storage. Existing present parents are not rewritten. Each live
store/invalidation section excludes interrupts/migration and verifies the active
root matches the Space; leaf changes execute INVLPG and table detachment flushes
that root before frame reuse. Leaf/table ownership is retained through invalidation.

On failure, the temporary leaf owner drops and newly created empty intermediate
tables are detached/invalidate-flushed/freed. Existing mappings are preserved.
No reservation or resident accounting is committed for a failed population.
Sparse release skips complete absent subtrees rather than iterating an enormous
virtual interval. It preserves tables shared with adjacent live regions and stays
preemptible. Process destruction uses the existing preemptible reaper traversal
after whole-root/stack quiescence; it naturally handles sparse page tables.

Console copy validates readable demand regions and uses this same population
mechanism for absent pages before reading through checked supervisor RAM aliases.
Copy exhaustion or invalid input returns the existing console -14, with no output
from that call. Earlier pages populated during a failed copy remain valid,
Space-owned and reclaimable. This is distinct from an actual CPL3 fault, whose
allocation failure terminates the process.

Only actual allocator, device and queue state have their existing narrow locks.
There is no global VM execution lock. The M3 single-owner TLB proof remains in
force: no shared Space threads, PCID/no-flush activation, global user pages,
external mapping editor, DMA pins or independent user-copy borrower. M6 must
establish synchronization and acknowledged remote invalidation before sharing
address spaces. See [M3 design](M3-DESIGN.md) for the full handoff protocol.

## Validation and debt

`just qualify-m4` runs 1-CPU and 4-CPU 128 MiB guests, including the inherited M0/M3
qualification because the new path changes common exception entry. Checks include
metadata exhaustion, exact fresh/existing transitions, no-allocation transition,
untouched 1 TiB reservations, PML4-boundary population, all four backing-allocation
failure sites, neighbor preservation, zero reuse, synchronous release, sparse
retirement, RO/NX/RX faults, invalid boundaries and released-address faults.

Real CPL3 workers preserve DF/CF, SIMD and data canaries while faulting sparse
regions on independent CPUs. A qualification-only IF-enabled rendezvous inside
population checks independent progress; timer observation and forced migration
exercise a suspended demand continuation. None of these hooks exist in production.
The guest checks exact fault counts, teardown/reuse and frame recovery. Console
tests cover cross-page population and five failure sites including partial-copy
population. Four injected fault failures and real zero-free-frame pressure verify
process-local death, reaping and a separate surviving userspace process.

Executed results, artifact provenance and limitations are in
[the evidence record](../qualification/evidence/m4/README.md). There is no physical
ThinkPad attached: continued physical boot and the new demonstration are
unverified. The installed host build tools advanced to Clang/LLD 23.1.5 and mtools
4.0.50; pins and README reflect the actual tested versions. QEMU and firmware
remain unchanged. No third-party runtime dependency was added.

VM-001 remains independently resolved by M3. FB-001's approved checker is reused;
SMP framebuffer glyph interleaving is still permitted. BOOT-001 remains accepted
nonblocking debt due before M5, and has not been declared resolved. No new
nonblocking correctness debt or unresolved M4 software blocker was identified.
