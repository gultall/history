# M11b: virtio keyboard sources

Status: submitted for independent review on `milestone_11b_dev`, based on accepted M11a
`f37d3f5eff54b3625fb9984a3d933f8667ca7899`. Independent acceptance is not claimed.
The founder approved the transport-loss amendment and clock subsystem direction
in the implementation discussion; see M11-DESIGN.md's appended amendments.

## Integration and ownership

`pci.rs` discovers modern virtio-input PCI functions using mechanism #1 before
CPU/root publication. It probes/restores the six hardware BARs with decode/DMA
disabled, bounds/cycle-checks capability traversal and validates common, config,
notification and MSI-X table/PBA ranges. Supervisor RW/NX UC mappings reject RAM
aliases; partial mapping failure leaves only owned permanent-root page tables.
Keyboard selection uses EV_KEY capabilities including Escape, Enter, A and Shift;
pointer-only functions are omitted. Missing/unsupported sources are optional and
diagnosed. Other devices and ordinary OS workloads remain usable.

`virtio_input.rs` negotiates VERSION_1, owns four zeroed DMA frames per source
(descriptors, available, used, event buffers), and provisions a 64-element eventq.
The buffering policy bounds transport/report storage, not device/open populations.
PCI discovery uses hardware topology bounds. Distinct MSI-X routes use actual
available vectors 66–254; exceptions, timer, IPI and spurious vectors are reserved.
Exhausting route space omits that optional source explicitly. Queue zero and config
use MSI-X entry zero; other entries stay masked. Status/LED output is not supplied.

Every source gets a permanent preemptible kernel worker and retained device object.
VFS registration and worker funding precede DMA enable/DRIVER_OK. Interrupts mask
the source and wake its one worker using the scheduler's existing parking interlock;
EOI is issued normally. Workers validate used-index deltas, IDs, lengths, duplicate
completions and configuration generation, copy a bounded completion interval,
return descriptors with release ordering and notify. Ring indices wrap explicitly.
Unmask plus a final used-index check avoids a completion/parking lost-wakeup race.

Complete reports enter `input.rs` in worker context. No allocation, user copy or
subscriber traversal occurs in IRQ context. A per-source sleeping lock orders
report state and subscriber membership. List traversal is preemptible. Each
subscription has a short condition protecting a separately funded 64-record FIFO,
loss generation, connectivity and exclusive read/sync reservation. A source holds
subscriber queue owners; a stream owns its source and queue and removes membership
on retirement. Queues have no owning back edge, and source/list retirement is
iterative. In-flight Object pins outlive concurrent handle close.

Terminal transport failure unregisters the node and disconnects subscriptions.
A bounded reset attempt is diagnostic; the permanent boot transport owner retains
DMA and IRQ backing until reboot, even if quiescence is not proved. It never frees
potentially live DMA. Dynamic physical hotplug, source restart and runtime transport
resource reclamation are outside this initial boot-discovered driver. CPU-only open
and queue resources are reclaimed normally, including after failure/removal.

## Event and synchronization contract

The exact native event/descriptor/rights/error contract is in SYSCALLS.md's M11b
section and both language libraries. Records retain source identity, complete
press/release transitions, signed payload, common monotonic timestamp, report
sequence/terminator and source-local observed modifiers. Kernel code performs no
layout, character translation, line editing, toggle policy or seat aggregation.

Read reservations preserve FIFO prefixes while copying with VM ownership. Sync
captures a committed source boundary and reader loss generation, drops source
locks before copying, then checks connectivity/generation before cursor commit.
It discards records through the snapshot boundary, preserving later reports.
New loss returns EAGAIN; removal ENODEV; neither successfully resets the queue.
Per-reader overflow cannot stall another open or source state processing.

Virtio transport exhaustion is permitted and tested. Silent upstream loss can
leave observed keys/modifiers stale; this is not fixed by returning a cached
bitmap or inventing a SYN_DROPPED event. No lossless transport, authoritative
hardware-state query or recovery of missing release/toggle history is claimed.
Initial snapshots likewise describe transitions observed since driver capture,
not host keys held before the source activated. Sources resume ordinary delivery
when buffers become available. Invalid completions and unfinished-report overflow
remain terminal errors rather than silently publishing malformed reports.

## Clock subsystem

`clock.rs` separates source properties and clock requirements from hardware reads.
Callers request monotonicity, stable rate and a shared CPU epoch. Sources report
resolution; raw counter units are converted privately to nanoseconds. HPET's
ACPI-described 64-bit main counter currently satisfies the shared-clock request.
TSC is calibrated against the existing PIT reference and registered as a CPU-local
candidate, with invariant-rate status from CPUID. Calibration does not certify an
SMP epoch; TSC therefore does not yet satisfy shared-clock requests. No driver
references HPET registers or assumes a CPU-local tick count is comparable globally.

The initial shared backend requires an available 64-bit HPET. If no source meets
requirements, keyboard sources are diagnosed/omitted while the OS boots; HPET is
not a permanent architecture requirement. Qualifying a shared TSC or another
source can remove that current platform limitation without changing input APIs.
Clock alarms, wall-time seeding and adjustment are future consumers of this
subsystem, not speculative services implemented in M11b. M12b defines RTC/zone
policy; M13 implements running wall time. M15 must qualify the selected sources
on physical hardware. No physical execution is claimed here.

## Notification and debt

DEVICE-001's device-wide scan no longer occurs with interrupts masked. Notification
snapshots the waiter population and detaches/wakes at most one continuation per
short critical section; new waiters join the tail. Doubly linked intrinsic waiter
membership makes cancellation/removal constant time. Wake publication follows
unlocking with IF still clear. No reader/population cap is used. Mock streams keep
their accepted public contracts; input uses the same bounded notification pattern
per subscription. Closure is for independent review, not self-declaration.

ELF-001, FS-001, FS-002, HANDLE-001 and ALLOC-002 retain their deadlines; this work
does not expose their earlier performance triggers. PAYLOAD-001's living ABI and
both-language maintenance requirement is satisfied by the M11b additions; prior
raw syscall/clobber contracts are unchanged. No command metadata schema exists
before M14, and these qualification probes are not user commands.

## Qualification entry points

`just qualify-m11b` builds a focused opt-in image and runs actual C/Rust VFS-loaded
callers with two real virtio keyboards, routed through separate QEMU displays.
Host tools inject keys only. Guest code owns all records and assertions. Timing
hooks pause the real worker to exhaust the real eventq, pause snapshot transactions
for races, and trigger controlled transport failure through production teardown;
they do not fabricate keyboard events.
Results, artifact hashes, commands and source state are saved under `build/m11b`.
`--no-build` requires an already built keyboard-tests-only image. Normal `just run`
adds one keyboard; inherited qualification harnesses keep their established device
configuration. A userspace text consumer follows in M11c.

Executed checks and source/artifact evidence are recorded in
[the M11b handoff](../qualification/evidence/m11b/README.md). Earlier exploratory
failures included a probe enumeration-layout
mistake and missing freestanding C copy/zero routines; neither is claimed as a
passing test. Implementation-only checks of existing syscall wrappers confirm
that calls 27–37 keep register assignments and existing descriptor layouts.

## R11B-01 corrective implementation

The independent review found that an endpoint receiver retains FIFO admission
across retry-time acquisition of its process VM lock and attachment GRAPH lock.
M11b's shared intrusive membership assertion exposed overlapping use of the same
links, halting ordinary one-CPU IPC workloads. Removing the assertion or detaching
and appending the receiver would respectively corrupt queues or change admission
fairness.

`Task` now owns distinct protocol and internal-lock `WaitLinks`. Default
`WaitQueue` instances use protocol links; only `SleepLock` uses
`WaitQueue<true>`, the internal-lock lane. A continuation may retain endpoint
admission while blocked on one internal lock. It cannot simultaneously execute
two blocking acquisitions, and SleepLock removes its registration before returning
or retrying. Every lane still asserts exclusive membership; registration, unlink
and wake traversal use only that lane under its owning condition. Removal remains
constant time and allocation-free. Both task constructors initialize both lanes;
retirement asserts neither retains membership. Scheduler and WakeBatch links and
the Parking/Blocked/Woken protocol are unchanged. The additional intrinsic links
fit inside the existing task frame; no population bound or allocation is added.

Caller audit: endpoint receive deliberately retains its protocol membership while
acquiring VM/GRAPH, so its FIFO position and cancellation/head-wakeup interlocks
are preserved. Directory open, mock device reads and input subscriptions remove
membership immediately after parking, before retry work can block. Mutex and
semaphore waits remove under their object condition before returning/retrying;
their grant paths detach under the same condition. SleepLock removes its own
internal registration before retry/return, including cancelled cleanup. Holding
an acquired sleeping guard is distinct from retaining a wait-queue registration.
No other retained membership needs another protocol queue in current callers.

Deterministic qualification wakes two real syscall receivers in registration
order and pauses the head before retry-time VM/GRAPH acquisition. The driver
holds the selected lock, observes actual nested SleepLock registration, verifies
unchanged endpoint head/length and absence of a premature reservation, then tests
normal handoff or cancellation of that head while contention remains. Actual
receive/cancellation runs at zero free frames; service order, survivor progress,
empty queues and exact frame/slab recovery are asserted. GRAPH cases carry real
send-funded attachments; C callers receive and close the transferred handles.
The host validator requires all four VM/GRAPH and progress/cancellation results;
its negative tests reject each omitted result. The uncorrected queue panicked in
the VM case with these tests; independent review already captured GRAPH panic.

No syscall numbers, layouts, rights, errors or observable FIFO semantics change.
The living syscall reference and C/Rust wrapper libraries were checked against
these unchanged interfaces and require no edits. The new C coverage uses existing
wrappers. DEVICE-001 remains open for independent disposition. Original review
and qualification evidence are preserved; updated results belong in
`qualification/evidence/m11b-corrections/`.
