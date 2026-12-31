# M11b: preimplementation review and transport decision

Status: historical review input; the founder authorized implementation with the
transport-loss amendment in M11-DESIGN.md on 2026-11-12. This records the original
proposal,
not milestone acceptance or an amendment to the approved requirements.

Local branch: `milestone_11b_dev`.
Accepted base: `f37d3f5eff54b3625fb9984a3d933f8667ca7899` (`milestone_11a`).
Fetch and remote branch/tag verification on 2026-11-12 confirmed that remote
master and the peeled annotated M11a tag identify this commit.

## Required gate

milestones/ requires focused review **before implementation** of PCI/virtio/DMA/
interrupt ownership, discovery/lifetime, event ABI, state, overflow and subscription
isolation. M11-DESIGN.md approves only M11a sections 3.1–3.5; section 4 remains a
proposal. Its backend-specific initial-state and starvation proofs are explicit
prerequisites. The assignment does not resolve those open technical contracts.

DEVICE-001 is also due before M11b acceptance. It remains open; the following
notification proposal is not a claim of closure.

## Transport issue requiring a decision

The installed binary and repository lock both identify QEMU 11.1.3, Fedora
`qemu-11.1.3-1.fc45`; RPM identifies `qemu-11.1.3-1.fc45.src.rpm` as its source.
The exact Fedora source package has not been inspected. Upstream source inspection
found these relevant behaviors:

- [v11.1.3 ui/input.c](https://raw.githubusercontent.com/qemu/qemu/v11.1.3/ui/input.c),
  `qmp_input_send_event`: sends the supplied event list before one synchronization
  call. This path does not establish a small fixed report bound. In contrast,
  `qemu_input_event_send_key_linux` synchronizes each directly sent key transition.
- [v11.1.3 virtio-input-hid.c](https://raw.githubusercontent.com/qemu/qemu/v11.1.3/hw/input/virtio-input-hid.c),
  `virtio_input_handle_sync`: emits SYN_REPORT. The keyboard handler is activated
  on the device's active transition. Display binding can select separate input
  handlers; qualification must verify the actual routing.
- [Upstream virtio-input.c](https://raw.githubusercontent.com/qemu/qemu/master/hw/input/virtio-input.c),
  `virtio_input_send`: stages a report, tries to obtain all its buffers, and on
  shortage unpops acquired elements and discards the report. This observation is
  from upstream master, not verified Fedora source equivalence.
- [Virtio 1.3 section 5.8.6](https://docs.oasis-open.org/virtio/virtio/v1.3/virtio-v1.3.html):
  insufficient event buffers permit input loss; a native sequence number cannot
  make omitted transport data observable.

Inference: if a report demands more buffers than the entire eventq, it can be
discarded without advancing used.idx. A guest cannot distinguish that case from
an idle source by inspecting completion counts. Merely increasing eventq size or
declaring a maximum guest report length cannot establish continuity. In
particular, do not assume R=2 while accepting unrestricted QMP input batches.

Recommended decision for review: explicitly define the supported QEMU input
frontend and bound its report demand, including every enabled injection path.
For automated input, send at most one transition per QMP input-send-event call;
use distinct display bindings for the two keyboards. Audit the pinned Fedora
source and enabled interactive frontend before assigning R. Document unsupported
host batching as a platform constraint only if the founder approves that boundary.
If that boundary is unacceptable, design a transport with an observable loss
indication or authoritative state recovery before implementing the driver.
Do not weaken the source-trust guarantee to make a typing demonstration pass.

## Proposed implementation boundaries for focused review

These choices still require review together with the transport decision:

- Enumerate PCI configuration space through the x86 platform layer; validate
  capability chains, BAR types/ranges, common/notify/ISR/device regions, MSI-X
  table/PBA bounds and arithmetic. Use modern virtio input and VERSION_1, with
  unsupported mandatory/platform features rejected before DRIVER_OK. Select
  keyboards using event capabilities, rather than PCI class or first-device order.
- Map only validated MMIO apertures, supervisor RW/NX and UC, during BSP setup
  before process roots are copied. Exclude RAM aliases. DMA descriptors, rings and
  event buffers use owned WB frames and guest physical addresses on supported
  QEMU without an IOMMU; publish with release/device ordering and consume with
  acquire/device ordering. Do not use ordinary heap virtual addresses as DMA.
- Allocate MSI-X routes from the actual available architectural vector space,
  reserving exceptions, timer, IPI and spurious vectors. One source owns one route;
  exhausted routes fail that optional source rather than aliasing another route.
  Acknowledge/mask and wake one retained worker in bounded IRQ work. Workers drain
  bounded batches, validate IDs/lengths/index deltas and process reports with
  preemption enabled. No subscriber scan, user copy or allocation in interrupts.
- Fund source, worker, DMA and registration before publication. Enable bus mastering
  only after queue ownership and interrupt handling exist. Use bounded reset waits;
  failure disconnects that source. Reclaim DMA only after proven device quiescence;
  otherwise quarantine it and its route. CPU-only subscriptions retire normally.
  No runtime physical hotplug or reset recovery is claimed.
- Retain section 4's proposed 40-byte little-endian event layout and Linux numeric
  SYN/KEY type/code vocabulary; signed values are up=0, down=1, repeat=2. Reserve
  flags as zero. Physical modifier bits 0–7 represent left/right Shift, Ctrl, Alt,
  Meta respectively. No character, lock-toggle or seat policy belongs here.
- Use one QEMU platform monotonic clock, with source selection evaluated separately (HPET was the
  original proposal, not a hardware requirement), for all sources. Sample at complete-report commit; every record
  in that report shares timestamp and sequence. State precision honestly and use
  checked conversion. Missing/invalid clock disables sources with diagnostics;
  CPU-local scheduler ticks and unverified TSC synchronization are insufficient.
- Start tracking only at a verified fresh-device activation/capture boundary with
  known initial state. A reset or empty queue is not proof. The source maintains
  committed key state even with no subscribers. Unfinished-report overflow,
  malformed transport data or possible starvation makes trust terminally Unknown,
  removes the node and wakes retained readers with ENODEV.
- Fund each independent open's report FIFO at open. Sharing a handle shares its
  subscription. Fanout runs in worker context with bounded lock-held steps and
  retained subscription traversal. Slow readers latch EOVERFLOW independently;
  they cannot block source state updates or another subscriber.
- Extend ioctl with versioned INFO/CAPABILITIES queries and READ-authorized
  SYNC_STATE, using section 4.3's exclusive consumer transaction, validated output,
  report-boundary snapshot, and loss/trust generation rechecks. A failed output,
  EAGAIN or ENODEV must not successfully reset a cursor. Reserve numerical
  operations and exact descriptors in the reviewed ABI before coding; update
  SYSCALLS.md and both language libraries together.
- Resolve DEVICE-001 through per-open waiting and bounded handoff: notify one
  consumer when data becomes available, then let transaction finalization pass
  readiness to the next. Removal wakes one waiter per short critical section.
  Account for cancellation between wake and reservation, and readers waiting on
  a shared open. Never replace the scan with a capped subscriber population.

## Required evidence after design approval

Before driver implementation, finish the pinned-backend report bound,
fresh-device initial-state proof, and used/available low-water proof including
wrap, in-flight report acquisition, refill races and intermediate staging. Review
the exact PCI/MSI-X, clock, ABI and subscription ownership contracts above.

Then qualify real VFS-loaded C/Rust callers with two independently routed virtio
keyboards on one/four CPUs: attribution, complete reports/releases, held modifiers
before open, monotonic timestamps, independent/shared opens, blocking survivor
progress, reader overflow and atomic synchronization, transport starvation,
invalid output, injected allocation rollback, cancellation/removal and exact
cleanup. Include report demand near the available-buffer threshold and a batch
larger than the full ring as a negative platform test. Grow waiter populations
to verify bounded notification and preserve existing device/ramfs/ELF/VM/IPC
behavior. Host tools inject keys only; all records originate in the guest driver.

No OS build, runtime test, formatting or Clippy run is claimed for this
documentation-only checkpoint. No syscall or wrapper has changed. DEVICE-001
remains unresolved; ELF-001, FS-001, FS-002, HANDLE-001 and ALLOC-002 retain their
existing deadlines. No implementation milestone is ready for acceptance, and
no changes have been pushed or tagged. Physical M11b qualification is not required
under the approved QEMU-only M11–M14 schedule.
