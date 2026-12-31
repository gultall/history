# M16 corrective handoff

M16 is **Graphical output and pointer input on QEMU**. The local implementation
branch is `milestone_16_dev`. Accepted M15e, local `master`, and fetched
`origin/master` resolve to `f628ce6f86b66aa9aa29fb40597c02a690f7e2e1`.
The reviewed implementation was `395380431a3e6b9227f7c746565f6c4efe946e73`.
The reviewer recorded the findings at `0400eaa`. The corrected source exercised
by qualification is `ce8d3e4859141da75850044fbab5b022ea4a2548`. The follow-up
commit adds this handoff and its evidence.

| Commit | Change |
| --- | --- |
| `876ad10` | Write split queue addresses using the specified MMIO width |
| `b46f8fc` | Return private input IRQ reservations on activation failure |
| `b3833a4` | Check the specified common-config alignment and document route ownership |
| `07eee3d` | Measure exact graphics funding rollback at controlled checkpoints |
| `ce8d3e4` | Keep input registration rollback explicit in all build profiles |

## R16-01 · Virtio PCI access width

Both input and GPU passed the 64-bit physical addresses directly to a volatile
`u64` store. The shared `virtio_pci::enable_split_queue` now writes the low and
high halves of each address through volatile `u32` stores before enabling the
queue. Common-config discovery accepts the specified four-byte alignment. The
release disassembly checks all six stores and the following queue-enable store.
Normal graphics and keyboard profiles exercise the shared transport. [Virtio 1.2 §4.1.3 and §4.1.4.3](https://docs.oasis-open.org/virtio/virtio/v1.2/virtio-v1.2.html)

## R16-02 · Input vector ownership

Input probe consumed a shared IDT vector before device validation and funding
finished. Activation now checks MSI-X selection before namespace registration.
An exclusive vector reservation returns its slot if worker construction or
registration fails. Registration failure discards the unpublished worker.
Successful input and GPU activation pin the reservation for their boot-owned
routes before setting DRIVER_OK and unmasking interrupts. The short pool lock
protects claims and returns and never spans device I/O, allocation, or a park.

An opt-in four-vector profile rejects an extra keyboard after worker funding and
reservation. The remaining two keyboards, mouse, and GPU complete the desktop
demonstration on both CPU counts. A scratch mutation that suppresses reservation
release reproduces GPU omission with `Exhausted`, and the host regression rejects
the run.

## R16-03 · Exact rollback qualification

The previous lease sweep began sampling global free frames immediately after a
foreground launch, without draining pending cleanup. It combined the frame check
with errno and omitted live slots. The bootstrap probe ran after init services and shell
startup, then sampled global counters in separate calls. Those comparisons could
include activity unrelated to the injected failure.

The lease fixture drains prior I/O recovery and VM reaping. With the host idle,
init supervising, and the shell suspended, the single-threaded foreground probe
captures both counts around each ordinary acquire, before logging or moving on
to the next budget. The bootstrap fixture samples once at init entry after
deferred retirement drains and before input binding or service launch. Each
case is compared to the earliest fault site on the same CPU profile, and a
result is written only after both deltas equal zero and the guest demonstrates
shell fallback with the GPU omitted. The host separately checks that the lease
records cover every funding failure up to the first success, with ENOMEM and
exact deltas for every record. Negative checks reject incomplete records, wrong
errno and frame or slot mismatches.

The paired measurements found no retained frames or slots at the tested
failure boundaries. The historical two-frame/two-slot discrepancy did not
recur within a controlled pair. Inter-budget totals can differ, so an individual
budget is compared to its own pre-acquire sample. The previous runs did not
identify which activity contributed the historical counter shifts.

## Impact and disposition

The transport and activation changes supersede the earlier runtime evidence
for GPU and input bring-up. The new rollback matrices supersede the earlier
global resource measurements. Historical implementation and independent
review evidence remain intact. Graphics and input syscall descriptors, errors,
rights, and both native wrapper layouts are unchanged. The added controls are
private to opt-in diagnostic images. The console foreground, DMA fence/reset,
and per-open lease contracts are unchanged.

No new debt was identified. HANDLE-001, ALLOC-002, and QUAL-001 retain their M17
gates, and VM-002 remains due before M21. This is a QEMU milestone. No physical
hardware was exercised, and native ThinkPad graphics and pointing input remain
M20 work. There are no disputed findings or matters awaiting founder decisions.
The implementation is ready for independent re-review. The reviewer owns the
disposition of each finding and the acceptance decision.

[Corrective qualification and fingerprints](../qualification/evidence/m16-corrections/README.md)
