# M9d: slab-backed IPC objects and handles

Implementation on local `milestone_09d_dev`, from accepted M9c
`e20eb39cd3f4c4c95704138a3c0f29c7be90baba`, with the founder's two subsequent
planning commits preserved. This supplies the ALLOC-001 remedy for independent
review; it does not declare debt closure or hardware qualification.

## Allocation inventory

All `shared::Shared<T>` nodes now acquire their original layout from M9a's
`heap::Allocation`. This includes the process owner, completion/mutex/semaphore
and IPC object wrappers, endpoints, directories, entries and attachment batches.
The temporary M9c split between `Shared::new_small` and frame-backed constructors
is removed. Filesystem objects and IPC objects use the same constructor, as do
ordinary and filesystem handle preparation. No second allocator is introduced.

The following x86-64 qualification layouts are logged by the guest. Shared rows
include the embedded allocation descriptor, count and retirement-hook pointer;
handle/slot rows include their own allocation descriptor. Every alignment is 8.
Normal builds omit ObjectData's eight-byte qualification grant observation, making
the object node 176 rather than 184 bytes; it remains in the same size class.

| Record | Bytes | M9a slot class | Ownership and release |
| --- | ---: | ---: | --- |
| Shared object/control node | 184 | 256 | Handle, name, active operation, completion or thread ownership references; final drop destroys the object before releasing backing. |
| Shared process node | 192 | 256 | Tasks retain their process through quiescence; final process destruction releases cwd, batches and ordinary handles. |
| Ordinary or attachment-prepared handle | 120 | 128 | Private preparation token becomes an installed table entry or send-funded batch entry; detach precedes destruction. |
| Shared attachment batch | 136 | 256 | Slot, receive continuation and receiver table retain independent references; final destruction walks remaining entries. |
| Shared IPC directory | 120 | 128 | Session/object/binding references; teardown detaches entries before releasing membership counts. |
| Shared directory entry | 104 | 128 | Directory membership and publication-aware binding pins; final release destroys the name buffer and object pin. |
| Shared endpoint | 176 | 256 | Object/receive grants and active operations; attachment-capable endpoints transfer final ownership to the existing deferred retirement list. |
| Queue slot metadata | 96 | 128 | Constructor/endpoint exclusively owns the ring; endpoint destruction drops bytes and batch before releasing each slot. |

Retained frame-backed storage is intentional:

- `ipc::Page` is exactly 4096 bytes: an eight-byte link and 4088 payload bytes.
  Queue capacity is preprovisioned with page chains, and send/name snapshots use
  the same segmented byte store. Even short messages/names retain this existing
  page-granularity buffer policy; these are payload buffers, not small control
  records. Changing that policy is unnecessary for this migration.
- Cycle traversal's `VisitPage` is 4088 bytes: an eight-byte link and 510 pointer
  slots. Scratch grows by these near-page chunks without a graph-size ceiling,
  and is released iteratively. It is not a one-frame-per-visited-object index.
- Task records, kernel/user stacks, page tables, VM metadata and ramfs data pages
  retain their existing ownership and backing. Task/VM migration is outside the
  IPC/handle scope; required hardware/VM pages remain actual pages.

M9a's supported contiguous layout limits, per-class synchronization and immediate
empty-slab reclamation are unchanged. No new population limit, index or allocator
cache is added. Endpoint descriptor overflow/representability checks retain their
accepted ABI behavior, including their conservative page-budget calculation.

## Construction, publication and retirement

A shared constructor owns the fallible allocation locally, initializes its node
at the aligned stable address, then moves the token into that node. Its reference
count and raw retained-reference conversion are unchanged. Failed allocation
consumes/drops the supplied value, including any already prepared nested owners.
The existing acquire/release final-reference ordering remains in force.

HandleStorage reserves backing before taking the process lock to reserve its
monotonic ID. Installation obtains any RECEIVE grant before table publication;
all work after grant acquisition is infallible. Attachment export reserves the
same Handle layout before pinning the source and acquiring its additional grant
under the sender table lock. That token travels with the entry into the queued
batch and receiver table. Receive reserves IDs and publishes the prepared entries
without allocating. Pending invisibility, immutable rights, binding stripping,
transactional rollback and nonreused IDs remain unchanged.

Queue construction owns a valid partial ring after each linked slot. A payload
or slot allocation failure destroys private bytes and every already linked slot;
failure allocating the endpoint node destroys the entire ring. No constructor
allocates under an IPC condition or process-table lock. Existing graph admission,
per-object conditions and table/graph field ownership remain unchanged. M9a only
adds its existing short per-class bookkeeping locks; payload destruction and
frame return happen outside these locks.

Every shared/handle/slot destructor takes its embedded token into a local owner
**before** dropping the contained record. The local token pins the reservation
through nested object drops, receive-grant shutdown and retirement hooks. Only
after the record destructor finishes is the slot returned to M9a. The Option is
an internal take-before-drop state, no longer a frame/slab discriminator.
No backing owner is reconstructed from an address or replacement layout.

For an attachment-capable endpoint, final Shared release leaves the token inside
the zero-reference node while the existing retirement hook links its value into
RETIRED. Drain detaches graph membership under GRAPH, then destroys the endpoint
and its ring outside GRAPH. Dropped grants may append more endpoints; iteration
continues without recursion. Close, process death, cancellation, rollback and
retirement allocate nothing. Allocator storage remains pinned until the hook's
last use, even if another CPU frees adjacent slots or refills a class.

## Qualification and ABI maintenance

`ipc_storage_tests.rs` measures the same controlled population before/after the
migration and asserts shared backing pages for each eligible record category,
alignment, frame savings, and exact frame/live-slot recovery. Four guest workers
rendezvous (distinct CPUs required on SMP), then repeatedly construct/use mutexes
and semaphores, endpoints, ordinary handles, batches and prepared grants. They
close/drop/drain through production paths and recover the exact original heap and
frame counts. Workload batch widths bound tests, not production populations.

The inherited allocation sweeps now inject per-continuation failures at logical
heap reservations as well as frame allocation sites, covering nonempty slabs.
Failure in another continuation is not injected. Tests still walk through first
success, checking partial endpoint construction and multi-export rollback, grants,
queue contents and exact recovery. Legacy frame-failure controls remain available
for physical allocator tests. The IPC regression's retained-directory checkpoint
is measured rather than assuming its three owners consume three dedicated pages.
Host evidence validation accepts positive measured site counts while preserving
all cleanup/rights/identity assertions; it additionally requires M9d savings and
concurrency evidence.

`just qualify-m9d` runs one/four CPUs at 128 MiB, including existing heap, VFS,
filesystem, VM, IPC, attachment and synchronization regressions. Existing ring-3
C/Rust callers exercise real send/receive, queued grants, zero-frame receive,
concurrent close, source/receiver death, cancellation, cycle rejection and iterative
cleanup. Host tools only observe and control timing, never implement guest IPC.

No public syscall contract changes: dispatch numbers, descriptor layouts,
registers, clobbers, outputs, rights, error codes and caller safety requirements
in `docs/SYSCALLS.md`, `payloads/lib/gultall.h` and `payloads/lib/gultall.rs` remain
valid. Exhaustion still returns ENOMEM; allocation-free receive/close keep their
existing guarantees. Only the private implementation's backing and exhaustion
thresholds change. Both libraries are rebuilt and exercised by the existing
C/Rust callers; no reference or wrapper edit is necessary under PAYLOAD-001.
There is no new command interface or ELF command metadata (M14).

ALLOC-001 remains open pending independent validation. HANDLE-001 (before M17),
FS-001 (before M13) and FS-002 (before M23) retain their approved deadlines;
these tests establish no new reason to bring those indexes/cursors into M9d.
BOOT-001, VM-001, FB-001, DOC-001 and PAYLOAD-001 retain resolved status.
ThinkPad preservation remains mandatory and unverified without physical evidence;
the M9c exception does not apply. See the handoff/evidence for actual executions.
