# M9a: fallible kernel object storage

Implementation submitted on `milestone_09a_dev`, based on accepted M8c
`8d520a5bf8f3003d1e549f52dc1b0dd20be8dc85`. The preparation history is
carried as documentation commits, not treated as accepted implementation.
Independent acceptance and ThinkPad qualification remain separate.

## Interfaces and limits

`kernel/src/heap.rs` supplies three subsystem-independent owners:

- `Allocation::new(size, align)` validates a Rust `Layout`, returning `Invalid`
  for invalid alignment or size/rounding overflow. `with_layout` accepts an
  already validated layout. Nonzero layouts exceeding 4096 bytes or alignment
  4096 return `Unsupported`: the current direct-map frame primitive cannot
  supply arbitrary contiguous extents. This is a representation restriction,
  not an object population ceiling. Supported requests return exactly the
  requested accessible byte range, aligned and initialized to zero. There is
  no physical-contiguity API. Zero-sized allocations acquire no backing and
  return an aligned non-dereferenceable sentinel, including alignments above
  4096. Byte slices borrow their owner; mutable access requires exclusive borrow.
- `Owned<T>::new` and `try_init` construct typed exclusive owners. Backing is
  acquired before invoking the fallible initializer. Failure drops the backing;
  a successfully initialized T is destroyed exactly once before backing release.
  A value passed to `new` is consumed and destroyed even when allocation fails.
  T's Send/Sync requirements propagate through `PhantomData<T>`. Types larger
  than a page or with unsupported alignment fail explicitly.
- `Segmented::new(len)` supports large logically ordered byte buffers. Each
  owned frame embeds a next link, initialized byte count, and up to 4080 bytes
  of zero-initialized payload. `read`/`write` check offset addition and the entire
  range before copying, returning `Invalid` without partial writes on a bounds
  error. `segments()` lends individual contiguous slices; there is no pointer
  or slice covering the whole noncontiguous chain. There is no physical or
  cross-segment virtual contiguity guarantee. Lengths above `isize::MAX` return
  `Invalid`; other resource limits are actual available frames. Empty buffers
  own no frames. Construction failure and destruction walk the chain iteratively,
  saving each link before returning its frame.

Class controls are static and require no separate bootstrap allocation. Call these
interfaces after physical-memory initialization and kernel mapping setup.
All backing allocation failures return `Exhausted`. No Rust global allocator,
abort-on-OOM growth, arbitrary population ceiling, recursive metadata allocation,
or safe raw-pointer ownership reconstruction is introduced. Allocation checks
preemptible thread context even when an existing slab can satisfy the request;
this shares `Frame::alloc`'s existing assertion. Allocation in interrupt/atomic
context is a programming error. Destruction allocates nothing and remains usable
at zero free frames; object destructors must obey their own subsystem contracts.

The opaque `Allocation` contains private original layout and backing token:
zero, exact slab/header/class/slot, or owned `Frame`. It is neither Copy nor Clone.
Layout access is read-only. Moving transfers the sole release obligation. A raw
pointer provides access under the ordinary borrow/lifetime rules and never
permits reconstructing or changing the release token. Typed owners retain this
same descriptor. Segmented ownership is private and exclusive as well.

## Slab lifetime and synchronization

Sizes 16, 32, 64, 128, 256, 512 and 1024 are both slot sizes and alignments.
Choose the first class covering max(size, alignment); larger supported layouts
use a single owned frame. A slab embeds its header and a free-slot linked list;
slot storage begins at the first class-aligned offset after the header. Header
space, slot count and the u16 free index follow directly from the physical page
size. No external allocation is required to bootstrap allocator metadata.

A permanent IRQ-safe acquire/release lock per class protects its selection list,
header links, free indices and outstanding reservation counts. Only nonfull
slabs are listed; full slabs remain owned by their outstanding reservations.
Allocation selection removes a free slot and increments its count in one locked
operation. The count pins the header through initialization, publication, payload
use and destruction. No unreserved header pointer survives unlocking.

Refill allocates and initializes a private frame outside the lock, then rechecks
selection under the lock. If another refill already provided capacity, reserve
from it and drop the unused private frame after unlocking. Allocation and free
perform constant-sized list operations; payload zeroing, copying, destruction,
frame allocation and frame freeing occur outside class locks. No global heap
execution lock serializes unrelated classes.

Free uses the original token after all payload accesses/destruction end. Under
the class lock it returns the slot and decrements reservations. A zero count
immediately detaches the slab from selection and transfers exclusive backing
into a local Frame retirement token. Frame drop happens after unlocking. A
nonfinal free performs no subsequent header access. Reservation rollback uses
this same free path. This prevents selection between an empty observation and
reclamation and prevents frame reuse from invalidating stale selection cursors.
Completely empty slabs are never retained as a high-water cache.

## Integration and qualification

The M9a observable capability is kernel guest testing of the production API.
The module intentionally permits unused public entry points in normal images
until M9b adoption; it is compiled and linted in all kernel configurations.
Existing consumers in `shared.rs`, tasks, process handle tables, IPC queues,
VM region records, stacks and page tables remain page-backed. No existing
syscall allocation path or error contract changes. The syscall reference and
C/Rust libraries therefore need no contract edits; qualification's private
0x148 hook is timing/test scaffolding, not a public syscall.

`heap_tests.rs` runs layouts, slab packing, token moves, typed destruction,
segmented boundaries, refill and partial-chain failure injection, controlled
reservation/final-free/nonfinal-free races, simultaneous refill, real exhaustion,
zero-frame cancellation/cleanup, iterative destruction and concurrent growth/
shrink through task syscall continuations. Concurrent workers rendezvous before
starting, with distinct CPU observations required on SMP guests. The tiny `heap_probe.c` enters these
kernel tests using the existing C raw wrapper; the host never supplies allocation
behavior. Barriers occur only outside class locks. A frame reclaimed beneath a
paused nonfinal free is immediately reused and overwritten. All phases verify
exact frame and live-slot recovery. Reservation/initialization rollback and
detached-slab refill also run under injected frame-allocation failure. Fixed test batch widths bound test workload,
not production resource populations.

Run `just qualify-m9a` for one/four CPUs at 128 MiB. The existing qualification
runner also requires inherited VM, ownership, reaper, IPC and synchronization
evidence. Normal build/demonstration preserves userspace workloads. See the M9a
handoff and evidence for executed commands and results. No physical test is
claimed. BOOT-001, VM-001, FB-001, DOC-001 and PAYLOAD-001 retain their independently
resolved status; the standing syscall maintenance obligation remains in force.
