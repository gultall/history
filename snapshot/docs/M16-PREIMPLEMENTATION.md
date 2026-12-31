# M16: graphical output and pointer input on QEMU

Status: **Founder approved the M16 design on 2026-11-17.** Implementation,
qualification and milestone acceptance remain pending.

## Assignment and baseline

The next milestone is M16, **Graphical output and pointer input on QEMU**.
`master`, freshly fetched `origin/master` and annotated `milestone_15e` resolve
to `f628ce6f86b66aa9aa29fb40597c02a690f7e2e1`. Remote branch and peeled tag
were independently checked with `git ls-remote`. The worktree was clean.
Preparation uses local `milestone_16_dev`, based on that commit.

[Milestone plan](../milestones/README.md#architecture-preparation) requires dedicated
design and founder approval of significant decisions before implementing M16.
The founder explicitly approved decisions 1–5 following design review.
The authoritative version remains Milestone 15e until implementation begins.

The deliverable is an ordinary VFS-loaded userspace program that renders a scene
and software pointer, moves the pointer from actual QEMU relative mouse reports,
and changes scene content on button clicks. Launch it from the existing shell;
exiting restores the foreground shell. Window management and client composition
remain M17/M18. Hardware graphics and built-in pointers remain M20.

## Evidence and affected contracts

Read together with [VISION.md](../VISION.md), [Git workflow](../git_for_gultall.md),
[architecture](ARCHITECTURE.md), [M15e design](M15e-PREIMPLEMENTATION.md),
[M15e corrections](M15e-CORRECTIONS.md), [accepted review](../MILESTONE_REVIEW.md)
and [syscall reference](SYSCALLS.md). The existing production paths imply:

- `kernel/src/pci.rs` discovers modern virtio-input PCI devices. Its checked BAR
  mapping is reusable, but GPU discovery and transport are absent.
- `kernel/src/virtio_input.rs` selects keyboards by key capability bits. A single
  permanent worker owns each ring; IRQs mask and wake. Failed reset quarantines
  DMA backing. Extend device classification rather than adding a mouse subsystem.
- `kernel/src/input.rs::Source::report` currently accepts EV_KEY and SYN_REPORT
  only. `kernel/src/seat.rs` preserves source identity and whole reports, and
  stores held keys in a 96-byte bitmap that also accommodates mouse button codes.
- `payloads/init.c` currently requires an exact keyboard type bitmap when binding
  the default seat. It must discover and bind supported pointer sources too.
- `device.rs`, VFS opens and call 37 provide typed device I/O. The current device
  implementation distinguishes input and mock streams; graphics needs an actual
  typed backend, with corresponding lifetime and dispatch handling.
- `console_session.rs` and `authority.rs` supply foreground loans, whole-seat
  withdrawal and domain revocation. Use these production paths for the demo.
  Do not revive ambient input access or replace the shell's foreground protocol.
- `framebuffer.rs` owns the boot framebuffer, terminal state and diagnostics.
  Preserve it; user rendering must not obtain its physical mapping.

The transport reference is [OASIS Virtio 1.2](https://docs.oasis-open.org/virtio/virtio/v1.2/virtio-v1.2.html),
sections 4.1, 5.7 and 5.8. Use modern PCI, unaccelerated 2D resources backed by
guest RAM, and the control queue's completion/fencing rules. No 3D or blob
resources are needed. Implementation must check the chosen wire layouts and
feature negotiation against this reference; this proposal is not a substitute
for those checks.

## Approved design decisions

### 1. Copied frames; no shared userspace/kernel graphics mapping

Userspace renders into its ordinary private anonymous memory. A synchronous
device ioctl copies one complete frame into kernel-owned staging, then submits
it for display. The user allocation is neither pinned for DMA nor retained after
the call. The M16 virtio-gpu backend separately owns zero-initialized DMA backing.

This is a reusable graphics interface: M17 can compose independent clients into
its own private frame and submit through it. Future shared client surfaces need
their own approved ownership/mapping contract. M16 does not implement speculative
cross-process sharing, permission transitions or a second VM allocator.

On virtio-gpu, one fully funded frame of staging and one DMA backing image per
active display lease allow source-copy failure to leave the prior displayed frame untouched.
Copy staging to DMA backing only after validating/copying the entire frame.
Serialize upload and device use until completion; never overwrite memory the
device may still read. The extra copy is an explicit initial performance policy.

### 2. Separate QEMU graphical adapter

Retain QEMU's existing firmware/VGA display for splash, text console and kernel
diagnostics. Add a non-VGA `virtio-gpu-pci` adapter and `virtio-mouse-pci` for the
M16 profile. GPU scanout therefore does not overwrite the firmware terminal.
Select the graphical head explicitly when capturing evidence; the existing head
still shows the shell and its restoration. Serial remains independent.

Give both adapters explicit QEMU IDs. Bind a virtio keyboard to the VGA head
and a second virtio keyboard plus the relative mouse to the graphical head
using `display=`. Init binds all three sources to the default seat. The user
launches the demo on the text head, selects the graphical head for motion,
clicks and keyboard exit, then selects the text head to resume shell editing.

Choose one enabled scanout per GPU for initial presentation, using its reported
dimensions; expose the selected geometry rather than assuming a resolution.
Enumerate devices dynamically. One scanout policy per adapter is a documented
M16 capability limit, not an array limit on devices, processes or allocations.
Runtime mode changes are unsupported: invalidate the lease on configuration
change and report failure; reopening queries current geometry. Do not present
using stale dimensions. Qualify both normal QEMU and the unchanged text-only
profile. Firmware routing and head selection must be verified before relying
on this arrangement; a failure requires revisiting this decision, not quietly
disabling the textual console.

### 3. Device open, lease and submission contract

Register discoverable graphics nodes under `/devices`, with names derived from
the PCI location. Applications enumerate nodes and query capabilities; no numeric
global display syscall or guessed device name is required. Use common close and
existing file-open/ioctl conventions. No new syscall number is needed.

Device operations (check exact constants for collisions during implementation):

| Operation | Required existing file rights | Behavior |
| --- | --- | --- |
| GRAPHICS_INFO | METADATA | Fixed versioned output: geometry, pixel format, stride, frame byte count, connection state and geometry generation |
| GRAPHICS_ACQUIRE | WRITE and CONTROL | Acquire exclusive presentation on the selected scanout, funding staging and backend resources before commit; another open's lease returns EBUSY |
| GRAPHICS_PRESENT | WRITE and CONTROL | Versioned input containing lease geometry generation, pixel address, exact frame byte count and zero reserved flags; synchronous complete-frame presentation |
| GRAPHICS_RELEASE | WRITE and CONTROL | Stop presentation and release backing safely; idempotent on an open without a lease |

INFO has a size/version input header. Remaining INFO bytes are output only and
must be resident/writable; copy them under the existing VM guard. PRESENT has
size/version followed by the four u64 fields listed above. Adopt a single
little-endian 32-bit B,G,R,X byte layout, tightly packed rows, X ignored on input
and initialized in device backing. Dimensions and all size products are checked;
the frame size is geometry-derived, not an arbitrary maximum upload size.
No caller controls GPU resource IDs, physical addresses or queue descriptors.
Nonzero file offsets retain ESPIPE; device read/write operations remain unsupported
for this backend. Metadata-only opens must not allocate frame buffers.

Open descriptions own leases; shared handles refer to the same lease, with
rights checked for every call. Closing a handle does not invalidate an already
pinned operation. Last close/termination starts cleanup after admitted work is
quiescent. Allocate cleanup records with lease creation so cleanup at zero free
frames does not depend on new memory. Process exit cannot leave a permanent busy
lease. Release disables that scanout before detaching/freeing backing.

Track each scanout as `Free`, `Active(lease_id)` or `Retiring(lease_id)`.
Each acquisition gets a distinct lease identity even at the same geometry.
Release, last close or geometry invalidation moves the active lease to
`Retiring` under scanout serialization. Invalidation also advances the
geometry generation and rejects further presents from the stale lease.
Acquisition returns EBUSY throughout retirement. The cleanup owner drains
or safely aborts admitted commands, disables the old scanout where applicable
and releases its resources. Only that owner can return the scanout to `Free`
after cleanup. Failed quiescence takes the backend offline and quarantines DMA
backing as specified below. A later release or close on the retired open issues
no device command for that lease.

For M16, presentation acquisition follows the existing development VFS access
policy: any process able to open the graphics node with the required rights can
attempt acquisition. Lease exclusivity prevents concurrent writers, but is not
an authorization boundary and gives no guarantee against a competing process
acquiring a free display. This temporary access policy is approved for M16.
M17's design must establish protected display ownership before normal graphical
clients start. Do not treat permissive display access as an input-authority grant
or as satisfying compositor isolation.

Error contract: EBADF for stale/wrong handles; EACCES for missing rights;
EINVAL for size, reserved fields or mismatched frame length; EOPNOTSUPP for
unknown versions; ENOTTY for unknown backend operations; EFAULT for failed user
copy; ENOMEM for funding failure; EBUSY for a competing lease; EAGAIN for stale
geometry; ENODEV for disconnected/failed hardware; ECANCELED for cancellation;
ETIMEDOUT for transport deadline expiry; EIO for a malformed/error completion.
Specify precise precedence and any additional existing dispatch errors in the
living reference during implementation. Failed acquire publishes no lease;
failed user copy submits no frame. After submission, device failure/cancellation
can leave a partially updated visible image: no transactional display guarantee
or vertical-refresh/tear-free guarantee is made.

GRAPHICS_PRESENT returns success when the backend has successfully completed
the presentation operation and finished consuming the submitted frame. Staging
can then be reused. Physical refresh timing is outside the ABI. On virtio-gpu,
the worker waits for the required fenced transfer and flush to complete. A
future ThinkPad UEFI framebuffer backend can satisfy the same contract by
completing a CPU copy into the framebuffer using its physical pitch and pixel
format. Applications submit the same tightly packed BGRX rows in either case.

The backend reports geometry and its generation through GRAPHICS_INFO. A
fixed-mode backend can keep that generation stable throughout its connection.
QEMU display-change events, virtqueues, DMA backing and fences are internal to
the virtio-gpu backend.

### 4. Virtio-gpu serialization, DMA and failure

Each device has a preemptible worker and its own funded request state. Bound
outstanding commands per transport as a documented queue/latency policy; block
contenders without holding VM or spin locks. Lease reservations serialize calls
on the same open without serializing unrelated devices or kernel work.

Pin the open, reserve its operation, copy the complete descriptor/frame through
the existing user-copy helpers, then release all VM guards before submitting or
waiting. Recheck lease, connection, cancellation and geometry before the first
device-visible commit. Never acquire VM under a driver/source/seat spinlock.
Close, worker completion and cancellation share an explicit request state machine
with a single cleanup owner. Cancellation after submission abandons only the
caller wait; the worker retains all DMA references through completion or reset.

Publish descriptors before availability, use release/acquire ordering appropriate
to the existing x86 coherent-DMA contract, and validate response lengths, used
indices, IDs, fences and response types before accepting completion. Physical
backing may be scattered; allocate fallibly from existing frame/slab mechanisms.
Check hardware field widths and descriptor-chain limits explicitly, with clean
failure rather than truncated addresses/counts. IRQs only acknowledge/mask/wake.

All command waits have monotonic deadlines. Completion alone must meet the
protocol's resource-use/fence guarantees before backing can be reused. On failure,
disconnect the backend, wake waiters, attempt bounded reset and disable DMA as
appropriate. Free backing only after proven DMA quiescence. If reset cannot
prove it, quarantine the backing and report the retained bytes; do not retry
creation indefinitely and consume unbounded new backing. Independent adapters,
text/serial output and unrelated input continue operating.

### 5. Relative pointer events through the existing seat

Classify virtio devices by advertised capabilities. Support relative X/Y and
advertised mouse buttons; do not infer a keyboard merely from EV_KEY support.
Reuse the existing worker/report queue and source registration. Keep keyboard
behavior, LED handling, raw authority checks and source identities intact.

Extend the existing 40-byte record vocabulary with EV_REL=2 and advertised
relative axis codes. Initially support X=0, Y=1 and ordinary wheel=8 when
advertised; preserve signed i32 values. EV_KEY mouse button codes use the existing
bitmap, accept only up/down and never act as keyboard modifiers or characters.
Validate events against source capabilities before committing any report.
Unsupported/malformed reports cause the established loss/disconnect recovery,
not a partial state update. Relative movement is not accumulated in kernel
snapshots. No acceleration, absolute tablet input or high-resolution scrolling
is required for M16.

Keep INPUT_CAPS and INPUT_SYNC version-1 sizes/layouts, retaining keyboard bits
and held-state semantics. CAPS reports actual supported types and key/button
bits. Add a separately versioned POINTER_CAPS ioctl for the supported relative
axis bitmap; keyboard-only sources reject that operation explicitly. Give seat
SYNC source flags named meanings: existing bit 0 keyboard, bit 1 observed-only;
add bit 2 relative pointer. Keyboard-only entries remain byte-compatible.
Pointer entries include held buttons in their existing 96-byte key bitmap.
Update callers that currently assume exact flags/types to test supported bits
and ignore unsupported event classes. This is an explicit vocabulary extension,
not removal of legacy layouts under API-001.

Init binds both recognized classes to its existing default seat. The graphical
program receives foreground input through the shell's console loan, performs
INFO/SYNC and consumes whole reports through the existing endpoint. It receives
no raw-open, manager or subscription-creation authority. Shell editing ignores
pointer events while preserving report assembly. All source, seat and console
READ/SYNC revocation commit checks remain mandatory for pointer reports too.

When the worker consumes the first event of a pointer report, capture the
source's seat membership and foreground routing generation. Foreground changes
advance the routing generation, and each rebind gets a fresh membership identity.
At SYN_REPORT compare the captured values under the serialization that commits
the report to the seat. If either changed, discard the report's relative deltas
and suppress its seat events. For a valid report crossing that boundary, commit observed button
transitions and signal loss to current seat readers as one operation so that
even an endpoint synchronized during assembly must SYNC again. A subsequent
binding takes its initial held state from the source if it was unbound at commit.

Use checked wide arithmetic for userspace coordinates and clip at display bounds.
A button observed held at SYNC suppresses click/drag activation until release.
Loss, membership changes and foreground transfer discard partial reports and
gestures; synchronize before resuming. Never replay relative movement from a
previous owner or synthesize clicks from snapshot state. The accepted limitation
that virtio may silently lose reports remains: snapshots are observed state,
not a query of current physical button state. Exit uses checked console release
and ordinary shell recovery, including fault/crash cases.

## Implementation and validation

Implement coherent local increments: common input vocabulary/capabilities and
consumer migration; real virtio mouse/seat integration; GPU backend and device
dispatch; userspace rendering/interactive scene; integrated diagnostics and
documentation. Build and run focused tests at each increment, committing locally
without per-commit approval. All ABI changes update docs/SYSCALLS.md and both
payloads/lib/gultall.h and gultall.rs in the same increment. Document descriptor byte
offsets, outputs, errors, clobbers, unsafe obligations and unchanged ABI artifacts.
If the scene is a shell command, define its interface/manual through the existing
command metadata generator. At implementation start set config/version.jsonc to
Milestone 16; verify its packaged splash pixels in the final image.

Required evidence, on one and four QEMU CPUs:

- Host unit coverage for capability parsing, report validation, coordinates,
  held-button suppression and loss; focused real guest C/Rust ABI coverage.
- Normal init/shell launch, scene pixels, actual QEMU mouse motion and clicks,
  pointer clipping, keyboard exit, shell editing and manual paging afterwards.
  Observe both display heads and serial; QMP drives input and captures output,
  never paints the scene or impersonates guest event handling.
- Target each head explicitly in QMP and verify guest source IDs along with scene
  pixels and shell output. In one interactive frontend run, launch from the text
  head, select the graphical head to move, click and exit by keyboard, then
  return to the text head and type a shell command.

- Pointer/keyboard coexistence, source membership, whole-report overflow,
  SYNC copy failure/races, held-button handoff, discarded old motion and
  foreground owner exit/crash. Repeat relevant M15e revocation windows with
  populated pointer reports and verify the next owner gets fresh reports.
- Pause the pointer worker after REL_X and button-down, transfer foreground
  ownership and let the new owner SYNC before delivering SYN_REPORT. Verify
  that another SYNC is required, it reports the button held, and the scene
  neither moves nor clicks. Release the button and verify fresh motion and a
  fresh click work.

- VFS discovery, independent and shared opens, rights denial, competing acquire,
  unmap/copy races, same-open concurrency, unrelated-device progress, bad lengths,
  stale geometry, malformed completion, reset timeout and cancellation in flight.
- Hold a present in flight during a geometry change. Verify a competing acquire
  gets EBUSY until retirement completes. Keep the old open alive, acquire on a
  new open and present a recognizable frame. Release and close the old open,
  confirm the frame stays visible, then present another frame on the new lease.

- Inject every partial-initialization/funding failure; verify no leaked lease,
  resource, frame or slot. Exercise release/exit at zero free frames, successful
  DMA quiescence and explicit quarantine on failed quiescence. Track resources
  separately so intentionally quarantined bytes are not claimed reclaimed.
- Normal full-system build; configured rustfmt/Clippy for affected Rust profiles;
  focused shell, pager, process/grant and keyboard regressions. Preserve text-only
  boots and no-GPU behavior. Record failures/skips rather than inferring passes.

No M16 execution or tests have run at preparation time. Physical M20 features are
unverified; M15e's physical exception does not carry forward as new evidence.

## Debt and handoff

No recorded unconditional debt deadline is reached at M16. HANDLE-001 and
ALLOC-002 remain due before M17 acceptance and must be brought forward if the
actual M16 workload exposes their documented performance/pressure triggers.
The single-process scene adds no long-lived IPC client population.
QUAL-001 remains open: do not cite the incompatible historical M12d harness;
use migrated/equivalent production-path coverage and retain its M17 gate.
VM-002 remains due before M21; avoid copying the physical whole-RAM OOM loop as
an M16 qualification prerequisite. FS-002, ENV-001/002/003 and API-001 retain
their existing later gates. No debt is declared closed here.

The accepted M15e handoff and review record the implementation baseline.
M16 implementation proceeds on `milestone_16_dev` from that base. Integration,
publication and tagging follow the separate milestone review workflow.
