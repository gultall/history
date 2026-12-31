# M22 QEMU block-device access

**Design approved by the founder on 2026-11-19.** Base c1d076a on master, following accepted M21
at de868bd. The implementation target is the ordinary graphical image with an
optional modern virtio-blk PCI function. Boot and ramfs must work with zero
disks, including on the ThinkPad. [Milestone and demonstration](../milestones/22/22.md) · [Kernel log gate](../qualification/debt/KLOG-001.md)

## Approved decisions

1. Make the raw read interface kernel-internal. The M23 filesystem can hold a
   reference to a discovered device and read logical blocks. A guest kernel
   qualification client exercises that same interface for M22. This keeps raw
   disk authority out of ordinary shell processes.
2. Require a fallible, device-scoped DMA mapping interface. M22 implements and
   qualifies coherent identity mapping on the designated QEMU configuration.
   M27 must establish the physical USB controller's DMA and interrupt requirements
   at firmware handoff. M29a must verify them for NVMe. Those milestones supply
   a translated mapper if their controllers require one. [Hardware inputs](THINKPAD-HARDWARE.md#dma-and-interrupts)
3. Publish a read-only, finite boot-log replay at `/devices/klog`. Ordinary
   shell processes may read it. This makes the **contents** a security boundary.
   Audit kernel messages before enabling replay. Keep addresses, register
   dumps, user-controlled payloads and private diagnostics on the existing
   diagnostic sinks. Normal boot stages, device geometry, driver errors and
   lifecycle events belong in replay. Review additions under the same rule.

## Block contract and driver

A device reference pins its identity and exposes logical block size and count
as well as a blocking read into caller-owned kernel memory. Lookups acquire a
reference under the registry lock and drop that lock before I/O. Discover each
supported function independently. PCI location identifies the device within
this boot. M23 must select its mount source explicitly.

Use a u64 starting logical block and a destination spanning whole blocks.
Check alignment, arithmetic and the complete range before issuing any I/O.
An empty read at or before the end succeeds. A successful read fills the
destination. On failure the caller must discard the destination, including
any prefix copied before a later chunk failed. Report invalid range, capacity
overflow, allocation failure, device loss and I/O failure distinctly inside the
kernel. Document this rule at the interface.

Call the blocking read from sleepable thread context. Release spinlocks and
the process VM guard before entering it. M22 review must trace every block
read caller through submission, waits and return to verify this precondition.

### DMA mapping and attachment

At attachment, the transport and platform establish a DMA context for the
function. Verify its addressing, coherency and ordering guarantees before
enabling the queue or bus mastering. On the designated coherent QEMU platform,
absence of VIRTIO_F_ACCESS_PLATFORM establishes physical addressing under
the virtio transport contract. An offer of that feature alone does not identify
the active mapping. When negotiating platform DMA, require platform evidence
for the selected backend. If no supported context can be established, omit
the disk before queue activation, bus mastering or registry publication.

A mapping owns or pins the backing for a byte extent and exposes the
device-visible address ranges for its use. Map against the device's address
width, alignment and segment constraints. Long-lived queue mappings cover the
descriptor table and both rings. Request mappings specify whether the device
reads or writes the bytes. At ownership transfer, the backend provides the
synchronization its platform requires. Coherent mappings still require the
ring publication and completion barriers. Program queue registers and every
request descriptor from the mapping's device addresses. Keep address
translation and cache maintenance inside the backend.

If mapping a request fails, release its unpublished mappings and return an
error before exposing the chain. Retain published mappings and backing for
as long as the device can access them. A completed request can return its
buffer to the caller after synchronization for CPU access.

M29a installs boot-time legacy VT-d root and context tables on the BSP after
quiescing covered PCI requesters. Firmware endpoint and bridge scopes select a
unit before the segment fallback. Each device has a separate domain ID and
second-stage translations with directional permissions. Unpublished mappings
roll back on failure. After retiring a device, the backend clears its context
and invalidates the context cache and IOTLB. It recycles domain backing only
after controller quiescence, PCI bus-master disable and acknowledged read and
write drains. Backing remains pinned when those conditions cannot be proven.
Unit root/context tables are retained until reset.
[M29a platform contract](M29a-IMPLEMENTATION.md) · [DMA-001](../qualification/debt/DMA-001.md)

### Virtio block queue

Reuse PCI enumeration, modern capability validation, vector reservations,
scheduler waits and the split-ring setup. For vendor 1af4, device 1042,
reset and negotiate VERSION_1 and supported block features. Read capacity
(in 512-byte sectors) and negotiated logical block size under a stable config
generation. Default logical size is 512. Reject invalid size, fractional
logical blocks and unrepresentable geometry. Convert logical block indices
to 512-byte wire sectors with checked arithmetic. Honor negotiated transfer
and segment limits. Once configuration notifications are observable, take a
fresh stable sample before publishing the device. Latch notifications racing
that sample and retry if a recheck is pending at publication. Bound all
activation sampling by one device deadline. Omit the disk if that expires.

For a published disk, a configuration notification suspends new chunk
submissions while the worker resamples geometry under a bounded deadline.
Resume if geometry matches. Retire the device if geometry changed or cannot
be verified. Serialize this admission check with publishing each chunk to
the available ring. Serialize retirement with accepting a final completion.
A read whose final completion won may succeed. An incomplete read on a retired
reference returns device loss, including when an earlier chunk succeeded.
Later reads on that reference also return device loss.

Use one interrupt-driven request queue per device with multiple outstanding
descriptor chains. Size it from supported queue depth, DMA layout and available
memory. Each request owns its header, writable data backing, status byte and
chain until completion. Issue bounded chunks. On success, hand the completed
DMA buffer to the waiting caller, which copies it into its destination in its
own address space before releasing the buffer. Only the caller accesses the
destination. A queue-local lock protects descriptor allocation,
in-flight head IDs and ring indices. Sleep when descriptors are exhausted.
Independent devices have separate locks. Release the queue lock before
parking, copying or allocating. Recheck the condition using the existing
parking interlock to avoid lost wakeups.

Initialize private state, DMA pages, completion handling and worker resources
before publishing the device. Follow PCI/MSI-X ordering from the accepted GPU
driver. Publish descriptors before the available index using the transport
write barrier, then notify. IRQ handling acknowledges and schedules bounded
completion work. Acquire device writes after observing the used index.
Check the wrapping 16-bit used-index advance against the number of outstanding
chains before consuming entries. Match each head to a live request, validate
used length and status, and complete the request once. Heads may complete out
of order. Short data or device I/O error fails the request. An impossible
advance, an out-of-range ID, an ID with no live chain, a malformed length or
an expired deadline stops admission and triggers reset.

A valid completion returns chain ownership to the driver. Reuse assumes the
device has finished accessing that chain and returns it only once. A split-ring
used entry carries a head index and length. After head reuse, a stale entry
with the same index and length can be indistinguishable from the new request's
completion.

Fund one timer record per disk before publication. Its worker tracks a deadline
from publication of each chain. Wake the worker when submission introduces an
earlier deadline or the first outstanding chain. Before parking, the worker
arms its timer for the earliest outstanding deadline and rechecks queue state
and time under the parking interlock. Expiry wakes it even on a silent device.
Caller cancellation detaches the waiter. The driver retains the request, its
DMA backing and its deadline through completion or retirement. If completion
races cancellation, hand off or release the completed buffer exactly once.
If worker dispatch is late, process already-published completions before
enforcing the deadline. Withhold new submissions while an outstanding
deadline is expired so a responsive chain cannot indefinitely delay
retirement of an unresponsive one.
After timeout, geometry retirement or failed activation, mask interrupts,
close admission, synchronize with completion work and establish reset
acknowledgement before reclaiming any published backing. Wake all waiters with
a terminal error. If reset cannot be proven, quarantine the affected mappings,
their device addresses and backing, and the interrupt route for the boot.
A failed disk must leave other devices runnable.
Exercise failure before and after queue activation.

## Kernel log and native command

Reserve 1 MiB at boot for a circular buffer. This bounds diagnostics memory
under pressure. Begin capture on the BSP after a shared monotonic clock is
available and before PCI discovery. Record a boot-stage message there. Earlier
output stays available through existing boot diagnostics. Use a bounded
preformatted record (up to 512 bytes of message, with visible truncation).
Normalize embedded line breaks and control characters so each record occupies
one printable line. Separate kernel event emission from console writes, including
writes from dmesg itself. Preserve the emergency path for panic/NMI.

Format outside the ring lock. Serialize timestamp and sequence assignment,
whole-record eviction and publication at insertion. Clock sampling must be
IRQ-safe, allocation-free and free of logging recursion. Check clock lock
ordering during implementation. Keep hardware output, formatting and user
copy outside this critical section. Store elapsed time at insertion, and render
as bracketed seconds since the kernel boot clock epoch with six fractional
digits. Sequence orders equal timestamps. Use checked sequence arithmetic.

A successful READ open captures oldest sequence and exclusive end sequence.
Independent opens have independent cursors. A shared open serializes its own
reads. Stage one whole record privately before releasing the ring lock, then
serve its formatted bytes across short reads. Advance only by bytes delivered.
The unread staged suffix belongs to the open and survives ring eviction.
A copy fault or cancellation with zero progress leaves that suffix at the
same byte for either reader to retry. After any delivery, return the positive
byte count. Once the staged record is exhausted, if eviction has overtaken
the next sequence, report EOVERFLOW and advance to the oldest surviving
record within the captured interval (or EOF). If that call already delivered
bytes, defer reporting and consuming the gap until the next nonempty read.
Zero-length reads leave replay state intact. At the captured end return EOF
even if producers have appended. This bounds memory per open
and avoids pinning ring space behind a slow reader. Respect existing device
read conventions for offset, zero length, bad mappings, cancellation and rights.
Reject write access. The interface uses existing filesystem calls.
Verify both language wrappers and document the device-specific read behavior
in the living syscall reference.

Package dmesg as a normal VFS executable with command metadata and generated
manual. Open the device, stream bytes to the inherited console, handle short
reads/writes and EOF, close on every path. On overrun, diagnose the lost
records, continue with surviving records and return a failure status so a
caller can detect incomplete replay.

## Evidence required for implementation review

- Package M22 through config/version.jsonc and verify the rendered splash.
  Boot the desktop with and without disks. Exercise Terminal, Editor and ramfs.
- Attach a separate read-only fixture with independently generated sector
  contents. In one- and four-vCPU KVM guests compare bytes from first,
  interior and last blocks, cross a request chunk boundary, and check empty,
  unaligned, overflowing and past-end reads. Include 512- and 4096-byte
  logical geometry. Verify discovery and reads in the guest.
- Exercise the production queue-programming path with test mappings whose
  device addresses differ from the backing frames' physical addresses.
  Inspect all three queue addresses and the header, data and status descriptors
  before notification. Each must contain the supplied device address. Use the
  real coherent identity backend for the guest fixture reads above.
- Deny a disk's DMA context and observe no queue enable, bus-master enable or
  registry publication for it while the desktop and a supported disk remain
  usable. Fail a request mapping partway and verify rollback before the
  available index advances. In the reset-failure check, verify that neither
  the backing nor the published device addresses are recycled.
- Change capacity between the probe sample and device publication. Verify the
  registry exposes only the rechecked geometry. Keep the generation unstable in
  a separate run and observe boot continue without that disk by the activation
  deadline. Resize a published disk with a chunk outstanding in a multi-chunk
  read. Let retirement win before releasing the completion. Verify device loss
  for the incomplete read and subsequent reads on its reference, no later chunk
  in the available ring, and successful reads on a second disk.
- Drive simultaneous readers on one disk and on two disks. Hold one completion
  and prove another request makes progress. Exercise queue saturation,
  allocation denial, bad status, malformed used entries, timeout, reset failure
  and cancellation after publication. Verify distinct payloads through out-of-order
  completion, head reuse and 16-bit ring-index wrap. In separate runs inject a
  duplicate for a still-free head and a used-index advance exceeding outstanding
  work. Each must stop admission, trigger reset and resolve every outstanding
  waiter exactly once. Check wakeups,
  frame/descriptor ownership and continued access to the surviving disk.
  Use qualification-only injection for conditions QEMU cannot produce reliably.
- Read known bytes into a caller-local kernel stack buffer and verify the result.
  On a queue where one chain consumes the available descriptors, suppress its
  completion and IRQ, park a second reader waiting for descriptors, then cancel
  the submitting caller. Observe the worker time out and the queued reader return
  a terminal error within the request and reset deadlines. Exercise acknowledged
  reset and failed reset separately. Verify reclamation after acknowledgement,
  quarantine on failure, and successful reads from a second disk in both cases.
- Run native dmesg from Terminal. Observe timestamped boot and block messages.
  Force whole-record wrap with concurrent numbered writers. Validate ordered,
  intact surviving records, tiny reads, independent opens, explicit overrun,
  EOF under ongoing writes, failure on bad user output and clean reopen.
  Check that shell output and private diagnostics do not enter replay.
- Through one shared open, read one byte of a numbered record. Evict that
  record and its successor while retaining later records in the captured
  interval. Have a peer fault on the staged suffix before delivering a byte
  and observe EFAULT.
  Retry through the same open and verify the exact suffix appears once as a
  positive count. A zero-length read then returns zero, the next nonempty read
  reports EOVERFLOW, and surviving records end at the original EOF. Repeat
  with zero-progress cancellation and observe ECANCELED. Check an independent
  open against its own expected cursor position throughout.
- Run repository formatting, configured Clippy, the normal image build and focused
  PCI/input/graphics and device-read regressions. Record actual outcomes in the
  handoff. M22 qualifies QEMU. Physical storage starts at M27. KLOG-001 closure
  belongs to independent review.

## M23 disk-read integration dependency

M23 acceptance requires integrating the M22 calling contract into ordinary
disk-backed `fs_read`. The current regular-file path holds the resident-output
VM guard through the backend read and copy. For disk reads, stage each chunk
in kernel memory with the guard released across blocking I/O. At copy time,
revalidate that the output is resident and writable and hold the guard through
delivery. Preserve the existing fault and partial-prefix rules and document
the disk-backed path in the [syscall reference](SYSCALLS.md).

In an M23 guest, hold a disk completion during an ordinary file read and
verify a second thread in the same process can change an unrelated mapping
before releasing the completion. Separately unmap the destination while I/O
is pending. Verify EFAULT when zero bytes were delivered, and the exact
positive prefix when an earlier chunk was delivered before the unmap.
