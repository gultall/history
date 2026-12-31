# M4: Demand paging and overcommit — focused review proposal

Status: founder approved for implementation, 2026-11-08, after discussion of
alternatives and the explicit response “your proposal is correct”. This approves
the dependency clarification and proposed contract below, not implementation
acceptance or qualification. Milestone acceptance criteria are unchanged.

Accepted base: `6d3b78966075336595d11c650b39b4451b165bff`, matching fetched
`origin/master`, including accepted M3 and the approved FB-001 correction.
Local development branch: `milestone_04_dev`.

## Decision requiring approval

Adopt process-local termination when a legitimate demand fault cannot allocate
its page or intermediate page tables. Roll back partial installation, emit a
bounded diagnostic identifying demand-allocation exhaustion, and retire the
faulting process through the existing allocation-free scheduler/reaper path.
Unrelated processes continue. No kernel panic or endless fault retry is permitted.

This is the dependency clarification explicitly requested before M4 in
`ARCHITECTURE.md`: “Specify process-local fault failure at M4; M5 adds commitment
accounting and stronger demonstrations.” M4's first runtime demand population
already makes exhaustion possible. M5 retains its committed-allocation guarantee,
commitment accounting, and comprehensive OOM recovery demonstration. BOOT-001
remains due before M5; VM-001 was resolved by independent M3 review.

## Proposed memory interface

Preserve calls 0–4, including inaccessible `vm_reserve` reservations and eager
`vm_allocate`. Add call 5, `vm_allocate_demand`, with the same arguments as call 3:
RDI=base (zero for fresh automatic placement), RSI=length, RDX=permissions.
Success returns the region base. An explicit base/length must exactly identify an
unpopulated dynamic reservation. Validation, first-fit placement, supported R/RW/RX
permissions, isolation, and negative errno values follow M3. Failed validation or
metadata allocation leaves existing reservations unchanged and fresh allocations
absent. There is no physical backing or commitment promise at success.

Represent each region as reserved, eager, or demand with explicit permissions.
Plain reserved and fixed/guard regions never become fault-populated. Demand
regions can be sparse; present PTEs own resident pages. No per-page metadata array
or allocation proportional to virtual length is needed. Already allocated regions
cannot be allocated again. Whole-region release returns every resident leaf,
empty private table, and metadata before success, including sparse demand regions.
Traverse populated page-table ranges to avoid scanning enormous untouched virtual
extents. All long traversals remain preemptible.

## Fault and copy integration

Capture CR2 before enabling interrupts or allowing migration. Resolve only CPL3
nonpresent faults within a demand region whose permissions allow the attempted
read, write, or instruction fetch. Present/protection faults, reserved-bit faults,
kernel faults, inaccessible reservations, guards, and addresses outside the region
retain their existing failure policy.

Demand resolution runs on the owning task's supervisor stack as preemptible thread
work, outside scheduler interrupt context. The current allocator explicitly
rejects allocation in interrupt/atomic context; the permanent CPU scheduler stack
must never host a suspendable demand continuation. Save/restore all interrupted
registers and SIMD state, preserve the user fault frame, and retry the original
instruction only after successful population. A timer may migrate this continuation
using the existing CR3 flushing ownership-transfer protocol.

Allocate and zero an owned frame, publish it with the region's permissions through
the existing active-root volatile PTE/invalidation helpers, and count successful
fault population. Allocation failure frees the leaf and prunes newly created empty
tables before process retirement. No global VM execution lock is introduced.
M3's sole execution owner per Space remains mandatory; M6 must replace this proof
before adding concurrent threads sharing a Space.

Console copy must recognize readable nonresident demand pages through the same
population mechanism while retaining direct-map copying and range validation.
Copy-time exhaustion returns the existing console error (-14), leaving installed
pages valid and owned; an actual CPL3 demand-fault exhaustion terminates the
process. Invalid user pointers must never trigger kernel-mode demand recovery.

## Implementation and validation plan

1. Add demand region state and sparse release traversal. Exercise validation,
   fresh/existing transitions, metadata failure, huge untouched release, and exact
   frame recovery without changing M3 ABI behavior.
2. Integrate the preemptible CPL3 fault continuation and console-copy population.
   Inject failures at the leaf and every new intermediate-table allocation site;
   check rollback, zeroing, permissions, repeated access without extra allocation,
   and release/reuse. Reject invalid, reserved, RO-write, NX-fetch, and freed-region
   accesses while survivor processes progress.
3. Extend the normal userspace payload to allocate a virtual region larger than
   guest physical RAM, touch pages incrementally, and print actual fault/resident
   progress through the existing mirrored console. Use guest-observed counters,
   not host-simulated memory behavior. Preserve the M3 demonstration and A/B/C.
4. Exercise independent processes faulting and migrating on SMP, partial sparse
   teardown, process retirement, and local fault-exhaustion containment. Run
   focused 1/4-CPU QEMU checks, relevant M3 regressions, full-system build,
   formatting, and configured Clippy checks. Record executed evidence separately
   from this proposed plan.

Physical ThinkPad preservation requires actual founder-operated testing when
hardware is unavailable here; QEMU cannot qualify it. No new hardware driver is
proposed. Independent review owns acceptance, integration, tagging, and publication.
