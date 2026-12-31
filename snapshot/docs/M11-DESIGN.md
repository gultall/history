# M11 staged design: VFS devices, keyboard sources and userspace input

Status: **M11a sections 3.1–3.5 approved for implementation by the founder on 2026-11-12; M11b implementation authorized with the transport-loss amendment below; M11c implementation authorized with the founder amendments in M11c-PREIMPLEMENTATION.md on 2026-11-13.**
The founder approved the M11a/M11b/M11c subdivision, the M12d seat follow-up and
single-argument `ioctl(handle, op, arg)` direction on 2026-11-12. The M11a approval
includes the working-tree read/removal/cancellation refinements.
Later-stage contracts still require the preimplementation review specified in
[Milestone plan](../milestones/README.md). No stage is accepted by this document.

The unapproved `milestone_11_dev` branch was dropped without publication at the
founder's request. This design starts from accepted M10,
`e1c8ecac894c093abf0852831b0e5fcd302acb4d`, on `milestone_11a_dev`. Its initial
changes are documentation only. The discarded global scalar keyboard syscall,
implementation contracts and test results are not part of the accepted base.
Follow [git_for_gultall.md](../git_for_gultall.md): each stage follows independent
acceptance of its predecessor; no development branch is pushed or acceptance
tag created by the implementer.

## 1. Capability, stages and boundaries

| Stage | New capability | Deliberately outside that stage |
| --- | --- | --- |
| M11a | Ordinary VFS discovery/open of device nodes under `/devices`; device open instances; blocking stream reads; ioctl; qualification loopback device | Physical keyboard driver, input layout policy, seats |
| M11b | Virtio keyboard registration and event records through device files; independent source streams, capabilities and synchronized state | Character/text translation, seat aggregation, mouse/touch hardware drivers |
| M11c | Ordinary VFS ELF line reader; source discovery, synchronization, userspace layout/modifiers, completed-line framebuffer echo | Init, seats, graphical focus, terminal/PTY system |
| M12d | Init-owned source handles, seat creation/binding/deletion, default-seat event delivery and startup grants | Full login/multiseat policy and new physical hotplug drivers |

M11a starts from M10, then M11b and M11c follow in order. M12a–c retain their
existing work and order, M12d follows M12c, and M13 consumes the seat input path.
M11a–M14 remain QEMU-only; M15 qualifies physical integration. Starting at M12c,
the existing milestone-version maintenance obligation includes M12d.

```mermaid
flowchart LR
    A[Device drivers] --> B[Registered VFS device nodes]
    B --> C[Rights-bearing open instances]
    C --> D[Blocking record reads and ioctl]
    D --> E[M11c console consumer]
    C --> F[M12d seat-owned subscriptions]
    F --> G[Configured console consumer]
    F --> H[Later userspace compositor]
```

The driver owns transport details. The device layer owns device lifetime and
per-open operations. The input core owns source capabilities, physical state and
reports. Consumers own character translation and editing; the later compositor
owns graphical routing. Ordinary applications eventually receive routed input
through the window-system IPC interface, not implicit physical-device access.

The Linux input event/capability/state model is a reference, not a Linux binary
ABI commitment: see [input architecture](https://www.kernel.org/doc/html/latest/input/input.html),
[event codes and synchronization](https://www.kernel.org/doc/html/latest/input/event-codes.html),
and [multitouch](https://www.kernel.org/doc/html/latest/input/multi-touch-protocol.html).
Do not restrict the native public event vocabulary to virtio transport packets or
introduce a syscall for each future input class.

## 2. What exists at the M10 base

The VFS supports only files/directories, ramfs instances and mounted namespaces.
`vfs::Namespace` and locations retain ramfs-specific types; `ramfs::NodeOps`
provides offset-based read/write/truncate. `Object.fs` currently retains a
`Location`, not a generic open-file description. Calls 27–36 implement regular
file/directory operations with explicit I/O offsets. There is no ioctl, device
filesystem, generic device I/O dispatcher, input subsystem, poll/select API or
seat manager.

Existing useful foundations are fallible kernel allocation, stable references,
rights-bearing handles, process/thread cancellation, sleeping synchronization,
wait queues and the scheduler's Parking/Blocked/Woken interlock. They must be
extended through their existing contracts, not bypassed by a special input path.

## 3. M11a: namespace and open-file model

### 3.1 Device namespace

Create an ordinary mountpoint `/devices` and mount a distinct device-filesystem
instance there during bootstrap. Add a device node kind to the VFS/backend model;
`/devices` itself remains a directory. Device nodes are not ramfs files containing
special bytes, and lookup must not recognize `/devices/...` strings outside normal
mount traversal. Refactor the current ramfs-specific boundary enough to represent
both backends while retaining shared path, directory-cookie and mount semantics.
An explicit backend enum is sufficient; a generic framework for every future
filesystem is unnecessary.

Drivers register named device nodes through an internal fallible registry API.
Registration funds the device, name/membership and identities before publication.
Public file creation, truncation and unlink must not manufacture, modify or remove
driver-owned devices; return defined unsupported/access errors. Ordinary metadata
and enumeration show the device kind. The device namespace is discoverable but
is not an executable namespace: ELF snapshots require regular files and reject
device nodes without calling a potentially blocking stream read.

Removal makes a node unavailable for new opens and marks its retained device
object disconnected. An open pins the exact object, never a pathname to resolve
again. Reuse of a discovery name cannot redirect stale handles to a replacement.
Registration counts are bounded by resources and nonreused identity space, not
fixed device slots. Enumeration/open races can return disappearance errors;
partially constructed opens must roll back without publishing a handle.

### 3.2 Open instances and authority

Introduce a retained open-file abstraction that distinguishes regular files,
directories and devices. Keep regular file offsets, metadata and content behavior
unchanged. A device open instance contains driver-specific per-open state and a
retained location/device reference. Two independent opens create distinct open
instances; sharing/granting an existing handle retains the same instance. Rights
are checked from the invoking handle for every read/ioctl, not cached as authority
on a shared open instance. This preserves future reduced-right startup grants.

Use existing READ/WRITE/METADATA rights and propose an additional CONTROL right
for mutating control operations. Opening must validate supported rights against
the device and the current access context. Query ioctls may require READ or
METADATA instead of CONTROL; each operation specifies its exact requirement.
Discovery by name conveys no authority beyond the normal open/access decision.
The current development access context is permissive: M11 does not claim login
ACLs or sandbox confinement. Those later policies must apply to device opens too.
No anonymous global input-read authority is introduced.

An in-flight operation retains the open instance after lookup, so a concurrent
close prevents subsequent lookups without freeing active backing. Closing the
last handle is not cancellation of already pinned operations. Process termination
cancels its blocked calls; they unlink and unwind before reclamation. Device
removal wakes all affected open instances through bounded/deferred work, and
prevents new read reservations. Unreserved records are discarded; a reservation
that precedes removal may finish under the rules below. Later nonempty reads fail
with ENODEV. Regular file close and unlink behavior remains unchanged.

### 3.3 Stream read/write dispatch

Extend calls 29/30 through the open-file abstraction rather than adding another
keyboard-read syscall. Keep existing descriptors and explicit offsets for regular
files. For nonseekable devices require offset zero and return ESPIPE (-29) for a
nonzero offset. Device write support is optional per driver; unsupported writes
fail explicitly. Device truncation is unsupported. Update metadata kind values,
open-right validation and all language definitions in the same implementation.

For record streams, a positive read length must be a multiple of the driver's
record size; otherwise return EINVAL. Successful reads return whole records and
may return fewer bytes than requested. A zero-length read validates the handle,
rights and stream offset and returns zero without waiting or consuming records.
A nonempty read sleeps while there is neither data nor a terminal/loss condition.
The initial design does not add poll/select; consumers may use blocking threads.
Later readiness support must observe the same condition used by blocking reads.

No spinlock or user-memory/VM guard survives a wait for input. On delivery,
serialize consumption within that open instance, reserve a funded queue prefix,
validate/pin resident writable output through the existing VM machinery, and copy
without holding a device/queue spinlock. Commit consumption only for successfully
copied records. Invalid output must not consume its reserved records. An error
after earlier committed records returns the completed byte prefix. A subsequent
read sees the remaining records or a latched loss/terminal condition; a caller's
EFAULT or cancellation is not latched onto the shared stream. Reservation cancellation/rollback must be
allocation-free and preserve FIFO. Input backing is not populated on receive;
missing or read-only destination mappings return EFAULT, as in current resident
filesystem output contracts. A blocking read must release output mapping guards
before sleeping and revalidate after waking.

Each open instance permits exactly one active consumption transaction. Its
exclusive ownership spans reservation, output validation/pinning, copying and
commit or rollback, including intervals when no queue lock is held. The queue
condition protects an explicit active-consumer state; this is not a spinlock held
over user access. A second read or SYNC_STATE on that instance must wait without
holding VM guards or queue locks until the owner finalizes and wakes waiters.
It cannot reserve a later prefix or advance the cursor past the owner's records.
Producers may still append to available unreserved capacity, and removal must
still progress. Independent opens have independent consumption transactions.

Within a transaction, commit only a contiguous prefix of completely copied
records under the queue condition. Check cancellation before each record copy
and at each commit decision. If observed before commit, that record remains
unconsumed even if bytes have already reached userspace. A commit that precedes
observing cancellation remains committed. On cancellation, finalize the already
committed prefix, restore the uncommitted suffix at the head while connected,
clear active-consumer ownership and wake waiters. Do not let process teardown
reclaim the continuation or reservation before this cleanup completes. A returning
call reports its committed byte count, or ECANCELED if zero; process termination
may prevent a userspace return but must perform the same cleanup.

A destination can become invalid between reservation and acquiring VM ownership.
In that case validation fails and the affected records remain unconsumed; release
the reservation using the same prefix/suffix rule and return EFAULT if nothing
committed. Once validated, hold the existing resident VM guard through the whole
record copy and its commit decision. It excludes unmap/protection changes, so the
destination cannot become invalid during that interval. If the guard is released
between records, validate the next complete record again before copying. User
threads can still modify buffer contents themselves; mapping pins do not promise
exclusive ownership of userspace bytes. Never undo bytes already copied on a
failed attempt; only the successfully returned prefix is valid output.

Reservation acquisition and the connected-to-disconnected transition must be
ordered by the same lifecycle synchronization, even when subscriber wakeup and
cleanup are deferred. A reservation acquired first owns an immutable, bounded
prefix and pins its storage until finalization. Removal cannot clear, overwrite,
reuse or free that prefix. It discards only unreserved records and returns without
waiting for user copying or holding a lock needed by a reader. No new reservation
may succeed after the disconnect transition, including on an open whose deferred
wakeup has not yet run.

A pre-removal reservation may copy and commit complete records after disconnect.
The call returns that successfully committed byte prefix, then observes ENODEV
on its next nonempty read; it cannot reserve more records to fill the same call.
If no record commits, a copy/access failure returns EFAULT and cancellation returns
ECANCELED; removal alone does not revoke the reservation. Outputs beyond the
returned byte count are unspecified and must not be interpreted as records.
Validate/pin each complete record's output before copying it. Failed reservations
restore FIFO while connected; after disconnect their unconsumed records are
discarded at finalization, never restored to a readable queue. Both paths are
allocation-free. Zero-length reads retain the validation-and-zero rule above.

The implementation must document the lock order among lifecycle state, open
consumption, queue conditions and VM ownership. Waiting for data must release
consumption serialization so POST, removal and SYNC_STATE can progress; check the
condition and register the waiter under its condition lock using the existing
Parking/Blocked/Woken interlock. Retain exclusive consumption ownership throughout
an active transaction, but release it before waiting for new input. A waiter for
consumption ownership must recheck data, loss and terminal state after waking.

### 3.4 Single-argument ioctl

Propose syscall 37 for `ioctl(handle: u64, op: u64, arg: u64)`; final numeric
assignment is part of ABI review. RAX is the number/result; RDI, RSI and RDX carry
handle, operation and argument. Existing three-argument raw wrappers suffice;
RCX/R11/flags and memory clobbers remain those of the native ABI. There is no R10
argument and no second generic ioctl parameter. The rejected branch's call 37
was never accepted and imposes no compatibility requirement.

`op` determines both argument interpretation and permitted handle/backend:

- No argument: arg must be zero.
- Scalar: arg is a u64 value with operation-specific bounds.
- Structured request: arg is a user address to an operation-specific descriptor,
  starting with `u64 size; u64 version;`. Version 1 requires the exact defined size.
  Larger arrays/buffers are described by explicit fields inside that descriptor.

There is no global inference that an arbitrary arg is a pointer. Copy the fixed
header, validate supported size/version, then copy the operation's known input
layout into private storage. Never allocate an unchecked caller-declared size or
retain a caller pointer. Follow existing filesystem input-copy semantics for
resident/demand input and their EFAULT/ENOMEM failures. Output ranges must be
resident/writable and separately validated. Per-operation definitions specify
all nested extents, aliasing restrictions, rights, result registers, outputs,
cancellation and side-effect commit points. Unknown fields/flags are rejected.

Return nonnegative success or a negative native error. Proposed common errors:
EBADF (-9) for stale/wrong-object handles; EACCES (-13) for insufficient rights;
ENOTTY (-25) for an unsupported operation on a valid open file, including regular
files/directories; EINVAL (-22) for malformed supported requests; EOPNOTSUPP (-95)
for unsupported versions/features; EFAULT (-14) for invalid output/input access;
ENOMEM (-12) for fallible preparation; ENODEV (-19) for removed devices; and
ECANCELED (-125) where cancellation returns. Error precedence for multiple invalid
inputs is not promised. Operation-specific errors must be listed exhaustively.

Read-only queries can copy from a private snapshot. A mutating operation with
outputs must prepare storage and establish writable outputs before committing
irreversible changes, so an output fault does not conceal an already committed
change unless the operation explicitly defines such partial effects. Never hold
a device spinlock across user access. This transaction discipline matters for
mock POST and later input synchronization/seat controls, not only pointer safety.

Update docs/SYSCALLS.md, C/Rust wrappers and focused language probes together.
Raw-address ioctl wrappers are unsafe in Rust; operation-specific wrappers may
provide stronger typed interfaces. This design document is not a substitute for
the living implemented ABI reference.

### 3.5 Qualification mock

Register `/devices/mock-events` only in qualification images. Each open gets a
funded bounded FIFO of records `{u64 sequence; u64 value;}`. Capacity is a declared
buffering policy, not a device/process count ceiling. Ordinary threads sharing
one open handle share that FIFO; independent opens cannot drain each other.

Proposed ioctls are MOCK_POST (scalar value, WRITE|CONTROL), which enqueues one
record or returns EAGAIN without mutation if full, and MOCK_GET_INFO (versioned
output descriptor, METADATA), which reports record size, capacity and connectivity.
POST requires all fallible preparation before enqueue and performs no user copy
because its argument is scalar. A kernel qualification controller may call the
production removal API to exercise disconnect; a host must not emulate records.

Use a real VFS-loaded C/Rust caller: block a reader thread, then POST through the
same open handle from another thread. Cover FIFO, complete records, bad lengths,
stream offsets, EFAULT without dequeue, independent opens, handle rights,
concurrent close, process cancellation, removal, full queues, allocation rollback,
zero-allocation delivery/cleanup and exact resource recovery. Run regular ramfs,
VFS-loader and existing concurrency regressions. No mock device ships by default.

Pause reads after reservation, during record copying and before finalization;
remove the device from another thread and verify the specified successful prefix,
subsequent ENODEV, and pinned backing. Repeat with output faults and cancellation,
including zero free frames. Check that removal completes without waiting for the
paused reader and that deferred wakeup cannot admit a post-disconnect reservation.
Run these races on one and multiple CPUs and verify exact resource recovery.
Also pause reader A after reserving records 1 through 10 and start reader B on
the same open. Verify B cannot reserve records 11 through 20 or synchronize the
cursor while A owns the transaction. Cancel A before any commit and after a
committed prefix; B must receive the first uncommitted record in each case.
Race destination unmap/protection changes before VM acquisition and while its
guard is held: the former must preserve unconsumed records on EFAULT, and the
latter must wait for the guard. Check partial-output counts, waiter cancellation,
producer progress, and allocation-free finalization at zero free frames.

## 4. M11b: common input sources and virtio keyboard transport

### 4.1 Registration and transport ownership

Enumerate supported virtio-input PCI functions, identify keyboards by advertised
capabilities and register each successful source at `/devices/keyboardN`. Do not
bind the first virtio input function blindly: pointers share the input device
class. Allocate identities/name backing fallibly; keep source identity separate
from PCI location and runtime naming. Numbering is nonreused during the boot,
with checked exhaustion, and must not be treated as persistent user configuration.
An absent keyboard is a supported boot configuration. An unusable optional source
is diagnosed and omitted without starting unsafe DMA; independent valid sources
and the kernel remain usable.

Use modern virtio PCI negotiation, owned coherent DMA backing and an installed
interrupt route. The dedicated preimplementation review must finalize BAR mapping,
cache attributes, feature negotiation, MSI-X/vector allocation for multiple
sources, notify-region bounds, reset timeouts, completion validation and teardown.
Do not carry over first-device assumptions or an unexplained hardwired IRQ limit
from the discarded implementation. Guest physical DMA addressing is valid only
under the explicitly supported QEMU platform contract; no general IOMMU support
is implied. Publish funded queues and input-core state before enabling DMA.

Each device owns its DMA buffers until reset/quiescence proves hardware has
stopped accessing them. On a runtime transport fault, mask/quarantine the source,
notify/disconnect its opens and retain DMA backing if quiescence cannot be proved.
Reclaim CPU-only open/queue state in thread context; failure is local to that
source. Physical hotplug/reset recovery drivers are not required by M11b, but
production registration/removal paths must support controlled lifecycle testing.

IRQs perform bounded completion bookkeeping on preallocated transport buffers
and wake device work. If client fanout/report processing is not bounded by the
transport budget, defer it to preemptible worker context. Never iterate an
unbounded subscriber population with interrupts disabled. Provision per-source
and per-open buffers before publication; no allocation or user copy in an IRQ.
No global input execution lock may serialize unrelated sources.

### 4.2 Event record proposal

A candidate native version-1 record is 40 bytes, little endian, aligned to eight:

| Offset | Type | Meaning |
| --- | --- | --- |
| 0 | u64 | monotonic timestamp in nanoseconds |
| 8 | u64 | stable runtime source ID |
| 16 | u64 | report sequence, shared by all records of the report |
| 24 | u16 | event type |
| 26 | u16 | event code within that type |
| 28 | i32 | signed typed payload |
| 32 | u32 | defined flags; unknown bits reserved |
| 36 | u32 | per-source physical modifier snapshot after this transition |

Finalize numerical code/flag assignments and layout before coding. GET_INFO
reports event ABI version/record size; adding incompatible fields requires an
explicit version, not silent reinterpretation. Use hardware-independent key and
axis codes; Linux-style type/code/value semantics are a reference, not arbitrary
raw scancode passthrough. Relative motion needs signed values; absolute/contact
axes, pressure and contact tracking must remain representable. Per-source
capability queries describe supported events, device class, axis limits/units and
contact capabilities as they become implemented. M11b exposes the keyboard subset
and rejects unsupported configuration operations explicitly.

Do not drop report terminators (Linux-style SYN_REPORT). Consumer reads return
whole records but may split a report; consumers accumulate until its terminator.
Ordering is per source and per open. There is no implied global ordering of two
independent source streams. All sources use a common monotonic epoch; define the
clock implementation/resolution in M11b review rather than assuming synchronized
TSCs or treating unrelated per-CPU tick counts as comparable timestamps. Sampling
is at a documented driver/input-core observation boundary, not a promise of
hardware sampling time or nanosecond precision.

The modifier field records physical Shift/Ctrl/Alt/Meta state of this source,
with explicit bit assignments. Caps/Num Lock toggle policy, character layout and
seat-wide aggregation are not this field. Authoritative state is maintained per
source even when an individual reader falls behind. State published for snapshot
queries corresponds to complete committed reports.

### 4.3 Opens, synchronization and loss

Independent keyboard opens own independent subscriptions and queues; sharing an
open handle shares its queue. Buffer capacities are explicit bounded resource
policies, funded at open and sufficient for the supported normal report shape.
Do not impose a fixed subscriber/device population. Bound unfinished report
storage as well: excessive reports trigger explicit source loss/disconnect rather
than unbounded IRQ work or allocation. Client overflow does not stall another
client or the physical source.

Propose read-only GET_INFO/GET_CAPABILITIES and consuming SYNC_STATE ioctls on
an authorized input-open handle. Variable-size query results use versioned
address/capacity/required-length descriptors and permit sizing queries without
partial outputs. SYNC_STATE requires READ authority and serializes with reads on
that open instance. It atomically establishes a committed report boundary,
returns a coherent source-state snapshot and sequence, and positions that reader
after the boundary. Later reports are preserved. Output validation or capacity
failure must not alter the reader's cursor. No separate query-plus-flush race is
permitted. Snapshot copy preparation must remain preemptible and cannot hold a
spinlock over user memory. Record a per-stream loss generation with the snapshot
boundary: an overflow racing the output copy must not be cleared by committing
an older snapshot. A changed generation invalidates that synchronization attempt
with EAGAIN (-11) and no successful cursor reset. Also capture the source trust
generation and recheck it and connectivity at commit: source invalidation or
removal returns ENODEV without a cursor reset. Output bytes from an unsuccessful
attempt are unspecified and must be ignored. Successful synchronization is ordered
before any later invalidation; it cannot promise that hardware state stops changing.

Known queue loss is latched per open. Once any earlier successfully delivered
prefix is returned, reads report EOVERFLOW until a successful SYNC_STATE resets
that stream. Never overwrite an unseen loss indication or let another open
consume it. Unreported relative motion cannot be recovered; absolute/key state
can be reconstructed from the authoritative snapshot if source state remains
valid. Reader overflow does not invalidate source state: the input core must keep
processing all complete reports even if that reader cannot accept them.

Source trust is separate from per-open queue loss. Each source begins
`Uninitialized`, becomes `Tracking` only after establishing a documented initial
state, and becomes terminally `Unknown` if continuity cannot be trusted. Track a
source trust generation separately from report sequence and reader loss generation.
Only `Tracking` permits a successful SYNC_STATE. For M11b, `Unknown` disconnects
the source through the production removal path, wakes readers with ENODEV and
prevents further opens; diagnostics distinguish state loss from physical removal.
For nonempty reads without an existing reservation, terminal ENODEV takes
precedence over a reader's latched EOVERFLOW; SYNC_STATE also returns ENODEV.
Already reserved reads follow section 3.3, but cannot restore trust. Reopening a
path, resetting a reader cursor or clearing modifiers cannot recover that source.
Runtime reset/recovery is outside M11b; a fresh source needs a freshly established
initial state and a new source identity. Source-local failure leaves other sources
usable.

The supported initial-state contract must be established for the selected QEMU
keyboard backend before M11b implementation. Establish a fresh virtual device's
initial key state and the point from which transitions are continuously captured;
do not infer all-keys-up merely from an empty event queue or a device reset.
Publish a usable source only after that boundary. The held-modifier-at-open test
presses a key after tracking begins and before the consumer opens it. It does not
claim recovery of host-held keys predating capture. A backend that cannot establish
its starting state remains unusable and is diagnosed, not published as synchronized.

Virtio permits dropping input when eventq buffers are insufficient and does not
require a loss marker; see [Virtio 1.3, section 5.8.6](https://docs.oasis-open.org/virtio/virtio/v1.3/virtio-v1.3.html).
Guest report sequences detect neither those omitted reports nor missing releases.
The M11b transport review must therefore establish a conservative starvation
detector against the actual supported backend, not rely solely on SYN_DROPPED.
Its proof must account for a report being dropped when some buffers remain but
fewer than the backend needs for that report.

For a backend with a verified maximum report demand R and eventq capacity B,
require B >= R and account for consumed descriptors before replenishing them.
If an observed consumption interval could have left fewer than R device-available
buffers, invalidate trust before publishing that interval's reports or certifying
a new snapshot. Replenishment must not erase evidence of the low-water condition.
Define the used/available index accounting, wrap handling and memory ordering in
the transport design; include any intermediate driver staging overflow in the
same continuity check. Malformed completions, explicit transport loss indications
and unfinished-report overflow also invalidate trust. Conservative false positives
are permitted; silently accepting potentially stale state is not.

This is a requirement for a verified backend-specific detector, not a claim that
generic virtio provides reliable state recovery. Before M11b implementation,
record the backend/version, initial-state evidence, report bound and detector
argument. If those cannot be established, the M11b gate remains blocked until a
sound transport mechanism or founder-approved scope change is designed. Increasing
queue capacity or passing a normal typing demonstration is not that evidence.

Tests must use two real QEMU keyboard sources and prove which source the host
input routing targets. A path listing alone does not prove both work. Qualify
press/release/repeat, source IDs, report ordering, timestamp semantics, initial
held-key synchronization, independent-reader isolation, software overflow and
snapshot recovery, transport starvation with a lost release and with insufficient
buffers for a whole report, source invalidation racing SYNC_STATE output/commit,
reopen rejection after invalidation, malformed transport completion containment,
cancellation, registration/open failure rollback and removal. Synthetic hooks may control
errors/races but cannot replace the real DMA/interrupt input demonstration.

## 5. M11c: ordinary userspace line reader

Founder amendment (2026-11-13): normal boot stops launching A/B/C. The reader
reports how many keyboards it discovered, the selected pathname/source ID, and
an explicit error when no keyboard is found. Regression qualification retains
the old workload executables. See [concrete review](M11c-PREIMPLEMENTATION.md).

Build `/bin/keyboard` as an independently linked ELF, seed it through the existing
VFS inventory and launch it through the M10 loader's bootstrap path. Do not add
init/spawn early. Each reader deliberately opens one source, with the bootstrap
startup argument proposed as its runtime source ID. Enumerate `/devices`, query
capabilities/identity, and open the matching keyboard with READ/METADATA authority.
Do not identify a source permanently by the number in its path. A missing or
removed selected source produces a diagnostic; do not silently switch authority
to another source. Before seats exist, bootstrap can select the normal console
source explicitly and tests can launch separate readers for different keyboards.
This temporary source-local policy is not a replacement for M12d's default seat.

Synchronize the opened source before consuming transitions. Read batches of
whole records and accumulate complete reports. Track that source's held modifiers
and use a documented US-layout policy initially; track Caps/Num lock-toggle policy
explicitly in the consumer. Backspace edits stored text; Enter prints the completed
line through console_write. Modifier presses on a different source do not affect
this direct reader. Combining multiple sources for ordinary session input belongs
to M12d, avoiding an extra userspace seat-like mechanism in M11c. No character
translation or line editing runs in hardware IRQs or the device backend.

Caps Lock and Num Lock are reader-local policy in M11c, initialized off after the
first successful synchronization. They are not inferred from LEDs or physical
held-key snapshots, and independent readers need not share toggle history. Toggle
only on an observed up-to-down transition; release, repeat and duplicate down
events do not toggle. Initialize held-key tracking from SYNC_STATE, including the
lock keys: a lock key held at the snapshot boundary must be released before a new
press can toggle it. Do not replay snapshot-held keys as fresh typing actions.

After reader-queue loss, discard the partial report and line, diagnose the loss
and reset both reader-local toggles off after successful resynchronization. State
the reset in the diagnostic. A missed complete lock-key press/release cannot be
reconstructed from physical state; this deliberate reset avoids claiming to
preserve that history. Install the new held-key snapshot at the same boundary and
resume translation only after synchronization succeeds. Retry EAGAIN without
using failed snapshot outputs; ENODEV is terminal and produces the exit diagnostic.
This policy resets text interpretation only and never asserts that the physical
keys are released. M12d/later session policy must define its own lock ownership.

Use fallible growable line storage without a fixed line-length ceiling. Preserve
owned storage on growth failure, diagnose/discard the partial line and define
subsequent input behavior. On known loss, discard partial report/line state and
resynchronize the source; unknown state must be reported rather than treated as
a proven all-keys-up state. Removal/failure wakes the reader, which releases its
open instance and exits with a diagnostic. Cancellation/process exit releases all
owned storage. There is no persistent device-discovery or input busy polling and
no speculative poll/wait-many syscall needed for this single-stream consumer.

Demonstrate actual framebuffer echo on one/four CPUs, independent reader instances
for different keyboards, held modifiers at open, Shift/Caps/Backspace, empty/newline
boundaries, lines larger than initial backing, allocation failure, loss and source
removal/failure. Include lost complete Caps/Num Lock press/release pairs, a lock
key held across synchronization, repeats/duplicate downs, and independent-reader
toggle histories; verify the reset diagnostic and subsequent text interpretation.
Observe independent workload progress while reads block and preserve existing
VFS/IPC/VM workloads. Respect the existing console's permitted
character interleaving when checking pixels. Do not weaken regressions or infer
framebuffer success from serial alone. Investigate any normal-demo memory-pressure
overlap through ordinary existing interfaces; do not restore discarded fixes
without review.

## 6. M12d follow-up: init and seats

This section sets the M11 growth boundary, not a complete approved M12d ABI.
M12d requires its own focused review before implementation. Init enumerates and
opens all keyboard sources in the development configuration, retains the handles,
creates a default seat and binds them. Init owns assignment policy; it need not
run the keyboard read loop. It grants a seat handle to the configured consumer
through M12a's explicit startup-grant API. Extend that API for device opens in
M12a and seat handles in M12d, preserving reduced rights and shared object identity.
M13 consumes the default seat rather than repeating source discovery policy.

### 6.1 Seat authority and delivery

Seat identity and discovery metadata convey no authority to subscribe. There is
no ambient open-by-seat-ID operation that creates a readable handle. Any named
lookup must enforce the same authorization as explicit capability operations.
The following are distinct authorities; M12d review assigns their ABI bits and
operation names:

- **Management:** create/configure/delete seats and bind/unbind sources. Seat
  creation itself requires bootstrap-delegated management authority; an ordinary
  process cannot create a seat to bypass source access checks.
- **Subscription creation:** create a new independent reader queue on an existing
  seat. Init retains this authority and creates the configured consumer's
  subscription. Consumption alone cannot create another subscription.
- **Consumption:** read and synchronize one subscription, with only the metadata
  queries needed to interpret its events. Init grants this to the compositor or
  pre-compositor console consumer without management/subscription-creation rights.
- **Delegation:** explicitly grant an input capability to another process. Check
  this separately from consumption, and limit all grants to equal or reduced
  authority. A consume-only handle cannot be passed to a child merely because
  the caller can read it.

M12d must define and enforce those distinctions for seat operations and seat
startup grants. Granting an existing subscription shares its queue; it does not
create an independent reader. A grant must retain its authorization/revocation
domain rather than manufacture a new unrestricted subscription. Neither numeric
handle values nor a known seat identity authorize access. Future IPC handle
transfer must apply the same checks as startup grants. Reuse the existing handle
and startup-grant mechanisms with object-specific checks, not a parallel transfer
system. The ordinary application receives no seat capability; the compositor
delivers application input through its userspace protocol as routing is introduced.

### 6.2 Physical-source access and enforcement deadline

Exclusive source membership prevents assignment to two seats; it does not prevent
input observation through independent source opens. Opening `/devices/keyboardN`
or later pointer/touch sources must therefore require explicit raw-input authority
in addition to requested operation rights. Device names, READ rights requested at
open, and membership in the compositor's ordinary user identity are insufficient.
The kernel bootstrap gives init the initial authority; init can grant restricted
authority to an explicitly selected diagnostic/service process. Diagnostic readers
are privileged exceptions, never an ambient application entitlement. Binding must
check both seat management and the source handle's binding authority; a raw read
handle alone does not imply permission to assign sources.

M12d must design the bootstrap authority, device-open checks, grant checks and
revocation ownership together, including all paths through named object lookup,
startup grants and any then-implemented handle transfer. Seat authority checks
ship in M12d. Enforcement of raw-device restrictions and revocation may ship then
or be deferred to M17, but M12d must identify the remaining permissive paths and
provide an explicit implementation plan. Until those are enforced, the system
must not claim input isolation even though seat handles themselves are protected.
This does not require waiting for general filesystem ACLs, authentication or full
multi-user session policy.

By M17 acceptance, init must start the compositor with a consumption-only seat
subscription and launch ordinary clients without seat or raw-input authority.
Enforce the raw-device restrictions for keyboard and pointer sources, and deny
unauthorized seat creation, subscription creation and delegation. Implement these
checks before starting untrusted clients; changing only future opens cannot
neutralize previously issued raw-input handles. Retire or revoke any permissive
development grants before enabling the protected graphical configuration.

### 6.3 Revocation and qualification

Init retains management ownership of consumer authorization domains. M12d must
design an explicit deactivation operation whose state is shared by all retained
and delegated handles in that domain, including shared subscriptions. Revocation
blocks new reads, synchronization, subscriptions and grants authorized by that
domain; wakes blocked calls; discards unread buffered events; and cannot be undone
by reopening a name or copying a handle. A replacement compositor receives a new
domain and synchronized subscription rather than reviving old authority. Source
membership can remain intact while a consumer is replaced.

Define the revocation/read and revocation/grant commit points in the M12d ABI.
Unlike physical removal's permitted completion of preexisting reservations,
revocation must prohibit delivery commits after its authority transition. Pin
in-flight backing until cleanup; bytes copied before revocation cannot be erased
from the recipient, and revocation cannot retract previously delivered input.
Specify errors and prefix reporting consistently with that boundary. Apply the
same retained-domain rule to raw-input grants, so revoked diagnostics cannot
continue via existing opens. Enforcement and race qualification are mandatory
by M17 even if implemented after M12d; full login/session activation policy remains
later work.

M12d qualification must show that an ordinary process knowing the seat identity
cannot acquire a subscription, a consumption-only handle cannot create/delegate
subscriptions or manage a seat, and authorized startup grants preserve rights
and queue identity. Before M17 acceptance, additionally attempt direct opens of
every supported physical input class from an ordinary client, test authorized
diagnostic exceptions, and revoke retained/shared/delegated seat and raw handles
while reads, snapshots and grants are in flight. Verify wakeup, denied future
access, failed-grant rollback, old-compositor exclusion after replacement, and
continued input delivery to the new authorized consumer. Device enumeration and
ordinary non-input filesystem access must remain usable without raw-input rights.

### 6.4 Source binding and seat lifetime

Binding uses authority from an input handle to create a seat-owned subscription;
it does not drain or hijack the caller's queue. Successful binding pins its source
and authority after the caller closes its original handle. Bind/unbind and moves
have defined report boundaries, transactional failure cleanup and source identity.
Physical-source membership is exclusive across seats unless a later separately
authorized mirroring facility is designed. Direct authorized diagnostic readers
may retain independent subscriptions under the established access policy.

Seats retain per-source state, expose source attribution and derive aggregate
modifiers without losing individual typing actions. Removal/unbind withdraws the
source's state; attachment provides a synchronized starting boundary. Initial
seat subscription must return a coherent inventory/state snapshot followed by
ordered membership/input changes. Source enumeration and notification cannot
have a gap that loses attachments. Independent seat opens have independent
subscriber/loss state, with bounded funded buffering and allocation-free delivery.
A seat with zero devices remains an object and blocks rather than busy-polling;
explicit deletion or cancellation wakes consumers.

Creation/modification/deletion require explicit management authority, distinct
from consumption. Closing a management handle alone does not implicitly delete
a seat. Deletion prevents new bindings/subscriptions, invalidates consumer access,
detaches sources to the unassigned inventory, wakes readers and frees backing
only after in-flight references quiesce. Retained/delegated handles must not evade
that terminal state. Device removal must not silently reassign input to another
seat. Full login/session activation policy is deferred; the authorization and
revocation mechanism follows the M12d design/M17 enforcement deadlines above.

M16 adds pointer device nodes and extends this input model and seat path rather
than creating a parallel mouse syscall. Touch/contact identities remain qualified
by source; coordinate ranges/units and report framing preserve a path to touchpad
and touchscreen support. Seat grouping must not flatten contacts into anonymous
keyboard-like integers. Graphical focus, acceleration, gestures and application
routing belong to later userspace input/compositor policy.

## 7. Review gates, validation and debt

This is a proposal, not a record that the following gates have passed:

1. **Before M11a:** approve the backend/open-instance boundary, device namespace
   rules, stream offset/read semantics, ioctl number/descriptor/rights/error
   contracts, user-copy transactions, reservation/removal linearization, lock order,
   cancellation and the paused-read/removal mock tests.
2. **Before M11b:** approve concrete transport/DMA/interrupt lifetime for multiple
   devices, event layout/code assignments, common monotonic clock, per-open
   queues, physical modifier semantics, synchronization transactions and honest
   loss/fault recovery guarantees. Require backend-specific initial-state evidence,
   a conservative starvation detector with a justified report bound, and terminal
   handling of unknown state; software-overflow recovery alone cannot pass this gate.
3. **Before M11c:** approve discovery and multiple-source source-selection policy, source
   synchronization, reader-local lock initialization/reset, held-key/repeat handling,
   loss diagnostics and program resource cleanup.
4. **Before M12d:** finalize seat operations/rights, stream binding ownership,
   membership sequencing, aggregate snapshots, deletion and init/startup grants.
   Review separate consumption/subscription/delegation/management authority,
   raw-device access, revocation domains and any explicitly deferred enforcement.
5. **Before M17 acceptance:** enforce and qualify the complete input authority
   boundary, including raw-device bypass prevention, existing-handle revocation
   and compositor replacement. Permissive development access cannot pass this gate.

At each stage update the living syscall reference and both language libraries
for every implemented ABI change, including existing filesystem metadata/read
contracts. Execute focused unit/subsystem/error tests while implementing; before
handoff build the system, run rustfmt/configured Clippy and demonstrate the real
new capability in QEMU. Hardware-specific acceptance remains at its designated
milestone. Do not claim old unapproved evidence qualifies a new implementation.

The existing debt schedule is unchanged: ELF-001 before M12a, FS-001 before M13,
HANDLE-001 and ALLOC-002 before M17, FS-002 before M23. Check actual applicability
at every stage; do not declare findings closed in this design. PAYLOAD-001's
ongoing syscall-reference and C/Rust-wrapper maintenance obligation applies to
ioctl and device-I/O extensions immediately.


## M11b transport-loss amendment (founder approved 2026-11-12)

The founder approved proceeding with correct finite buffering, queue-exhaustion
and recovery testing, and an explicitly documented transport-loss limitation.
This supersedes section 4.3's mandatory backend report bound, starvation detector
and proof of uninterrupted source state. Do not restrict supported host input to
one transition per QMP call to claim losslessness. Virtio may silently omit reports;
the kernel's tracked key/modifier snapshot can consequently become stale. A native
state ioctl cannot recover transitions the transport never delivered. No guaranteed
physical-state reconstruction or complete transport-loss detection is claimed.

Retain independent funded subscriptions, report framing, release delivery when
received, explicit per-reader EOVERFLOW and atomic SYNC_STATE recovery from guest
subscription overflow. The source continues tracking received reports regardless
of a slow subscriber. SYNC_STATE returns the kernel's observed committed state,
not a certified hardware snapshot. Test transport exhaustion and subsequent
progress separately from exact per-reader state recovery. Explicit malformed
completions/device failure remain terminal; exhaustion alone does not require
permanent source removal. No character or seat policy is introduced.

The implementation follows the ownership, PCI/MSI-X, worker, clock and event-model
boundaries proposed in M11b-PREIMPLEMENTATION.md, with exact implemented ABI and
buffering policies recorded in M11b-IMPLEMENTATION.md. M11b implementation was
explicitly resumed by the founder after this discussion. Independent acceptance
and DEVICE-001 closure remain required.


### Monotonic clock clarification

HPET is an option, not a required dependency. M11b exposes an internal common
monotonic nanosecond clock, independent of keyboard transport and civil time.
Evaluate calibrated TSC on the pinned QEMU platform; ordered reads, rate and SMP
comparability must be validated. A non-decreasing clamp is an ordering mechanism,
not proof of accurate elapsed time. Hardware qualification at M15 must revisit
TSC stability/synchronization and the need for an alternate clock source.
M12b sets RTC/local-time policy; M13 seeds UTC wall time and advances it using
this monotonic foundation. Input timestamps never use local time or RTC updates.
