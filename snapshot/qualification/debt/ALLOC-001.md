# ALLOC-001: page-backed small IPC objects and handles

Status: resolved by independent M9d review (2026-11-11), implementation through
b256e051bd1da41edccae31ca27126ce6702d8d9; final submitted branch 31e644b.
The founder explicitly authorized QEMU-only validation for M9d during review.
Subsystem: `kernel/src/shared.rs`, `threads.rs`, `ipc.rs` and `attachments.rs`;
legacy shared/control nodes, handle backing and IPC metadata.

M9c moved new filesystem objects and handles to slab backing while legacy small
IPC/synchronization records still consume individual 4 KiB frames. Ordinary and
attachment-prepared handles, batches, directory entries, endpoint/control records
and queue-slot metadata need an allocation inventory. One frame per small record
wastes memory and makes process/IPC populations exhaust available RAM earlier.
The deficiency is allocation granularity, not the mere coexistence of frame and
slab storage. Existing ownership/retirement was independently validated in M9c.

Deferral was acceptable for M9c because its integration preserved correct legacy
hooks and did not need a broad IPC migration. The founder now requires a dedicated
follow-up before executable-loader development rather than deferral to M12.

**Deadline: resolved before M9d (Slab-backed IPC objects and handles) acceptance.**
M9d follows accepted M9c and blocks M10 until independently accepted. See
[Milestone plan](../../milestones/README.md) for the approved milestone contract.

Closure requirements:

- Inventory affected allocations, recording size, alignment, ownership, preparation
  and retirement paths. Migrate eligible small records to the existing M9a fallible
  allocator; justify retained page backing by actual layout or page requirements.
  Page-sized message payload storage, stacks and page tables need not migrate.
- Preserve stable addresses, reference counts, endpoint deferred retirement,
  receive-authority accounting, cycle cleanup, monotonic IDs, rights and prepared
  publication. No infallible allocation, new global serialization or fixed
  population ceiling may be introduced.
- Keep receive allocation-free through send-funded backing, and keep close,
  cancellation cleanup and retirement allocation-free. Verify allocation tokens
  survive until contained values and retirement hooks finish using their storage.
- On one/multiple CPUs, demonstrate packed backing and measured frame savings
  against M9c for controlled populations, concurrent reuse, injected construction/
  export failures, zero-free receive/cleanup, process death and exact recovery.
  Preserve normal filesystem, IPC and synchronization demonstrations and affected
  allocator/attachment regressions. Check the living syscall reference and both
  wrapper libraries, including an explicit rationale if their contracts do not change.

Independent review owns closure. This planning record supplies no implementation,
acceptance, hardware exception or publication claim for M9d. The M9c QEMU-only
exception does not extend to M9d.

## M9d implementation submitted for independent validation

The local M9d implementation migrates Shared control nodes, ordinary/prepared
handles and queue-slot metadata to the existing allocator. The
[allocation inventory and ownership contract](../../docs/M9d-IMPLEMENTATION.md)
records layouts, preparation/publication, deferred retirement and retained buffer
pages. Guest population measurements and inherited failure/race/zero-memory
checks are recorded in [M9d evidence](../evidence/m9d/README.md).
This supplies a proposed remedy; the debt remains **open** until independent
review verifies closure. Physical ThinkPad preservation remains unverified.

## Independent resolution

Reviewed the allocation inventory and production Shared, handle, queue-slot and
retirement paths. Eligible records use M9a allocation tokens, retained until
contained-value destruction and deferred retirement finish. One/four-CPU
independent qualification verifies shared pages, alignment, concurrent reuse,
logical-allocation failure rollback, zero-frame receive/cleanup, death, grants,
cycle rejection and exact frame/live-slot recovery. Independently reconstructed
M9c populations use 416 frames; identical M9d populations use 110 (73.56% fewer).
Normal C/Rust filesystem, IPC and synchronization demonstrations pass. ABI
reference and both wrapper libraries remain consistent without contract changes.

See [independent evidence](../evidence/m9d-review/README.md) and
[MILESTONE_REVIEW.md](../../MILESTONE_REVIEW.md). No ThinkPad execution is claimed;
the explicit M9d exception resolves that acceptance gate. The earlier submission
text above is historical. ALLOC-002 remains separate and due before M17 (or its
earlier pressure trigger); it is not part of this closure.
