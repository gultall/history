# DEVICE-002 — Virtio-blk retires the disk after a single request timeout

**Resolved in independent [M45g](../../milestones/45/45g.md) review of 90136696.**

Before M45g, an outstanding virtio-blk request had a 500 ms deadline. The
worker took the device offline if a request expired and the used ring
showed no completion. The driver attempted a reset during retirement and
had no path to reinitialize the disk and resume I/O.
Subsequent filesystem operations can fail with `EIO`, including reads
from a read-only system partition on the same disk as writable data.
[Virtio-blk driver](../../kernel/src/virtio_blk.rs) ·
[Ext4 error mapping](../../kernel/src/ext4.rs)

M45g implements operation-specific deadlines, bounded reset and identity
revalidation, and preserves uncertain write and flush errors. The
[implementation and test procedure](../../docs/M45g-IMPLEMENTATION.md#virtio-blk-timeout-policy)
and the milestone handoff record the behavior and validation evidence.
Independent KVM runs accepted late reads, writes and flushes at 837, 843
and 835 ms. Hard stalls recovered after acknowledged reset and identity
checks. A missing serial caused retirement. Uncertain mutations returned
EIO and stopped further filesystem writes. All four cold boots preserved
the fenced marker and passed offline filesystem checks. Separate VMware
and VirtualBox NVMe write stalls isolated the affected controller, retained
uncertain DMA backing and preserved the other disk. See the
[review](../../MILESTONE_REVIEW.md) and local evidence in
`build/review45g/{recovery,vmware-stall,vbox-stall}`.

## Evidence

During M43a qualification, four concurrent KVM guests logged
`BLOCK PCI 003800 worker stopped: Timeout` within about 1.4 seconds.
The launcher subsequently reported I/O errors. Offline journal replay
and `e2fsck -fn` succeeded on copies of all four data partitions.
The original trigger and request type remain unknown. Matching concurrent
reruns and mixed M42e and M43a pressure tests completed without a timeout.

QEMU blkdebug holds of about 120 ms let reads and flushes complete.
Holds beyond 500 ms retired the disk with a pending request and no used-ring
advance. Separately, a temporary QEMU read-rate cap reproduced an executable
I/O fault on M42d, M42e and instrumented M43a. The instrumented run identified
a pending 32 KiB read in the read-only system partition. Clearing the cap
did not restore service. The reproduced failure therefore predates M42e
and can occur on a read. Local traces and diagnostic sources are under
`build/m43a-io-investigation/`.

## Decisions and closure criteria

- Define and justify deadlines for reads, writes, flushes and device
  configuration. Specify how the driver distinguishes a late completion
  from a stalled device and when it begins recovery. Use measured behavior
  on the supported hypervisors to justify the policy.
- Define bounded recovery and the conditions for declaring the disk lost.
  Specify queue admission during recovery, how reset establishes DMA
  quiescence before buffers and descriptors are reused, and how the driver
  verifies disk identity and geometry before resuming I/O. Preserve the
  distinction between an operation that never reached the device and a
  submitted operation that may have written. Propagate uncertain write and
  flush outcomes through ext4 without weakening durability guarantees.
- Record the failure stage, operation, elapsed time, queue progress and
  recovery outcome so a future timeout can be diagnosed from the guest.
- Qualify transient delays and sustained failures during reads, writes
  and flushes. Verify late-completion handling, continued I/O after a
  recoverable stall, bounded failure if recovery cannot succeed, and
  filesystem consistency and acknowledged-write durability after reboot.
  Use controlled QEMU faults to cover this virtio-blk reproducer. Exercise
  the applicable storage behavior on the VMware and VirtualBox devices
  selected for M45g.

Linux virtio-blk leaves a late request pending through the generic block
timeout path. Windows `viostor` uses a device reset and queue
reinitialization when Storport calls its reset handler. These are
reference behaviors for evaluating the deadline and recovery policies.
[Linux virtio-blk](https://codebrowser.dev/linux/linux/drivers/block/virtio_blk.c.html#1232) ·
[Linux block timeout handling](https://codebrowser.dev/linux/linux/block/blk-mq.c.html) ·
[Windows viostor reset](https://github.com/virtio-win/kvm-guest-drivers-windows/blob/master/viostor/virtio_stor.c#L823-L929)
