# KLOG-003 — Follow live kernel log output with dmesg

**Resolved in independent review of M30a implementation 8f66278.**

`dmesg` reads a finite snapshot of `/dev/klog` and exits at the end. Add an
explicit `dmesg -w` mode that can be started before reproducing an issue and
continues to show new records in the same session. This would help capture
failures that disable the keyboard before another command can be entered.
Preserve ordinary snapshot behavior for `dmesg` and `cat /dev/klog`.
[Reported keyboard failure](KEYBOARD-002.md) · [Current log ABI](../../docs/SYSCALLS.md#m22-kernel-log-replay)

For M30a, boot the installed system after removing the installer medium.
Start `dmesg -w` and verify that it displays kernel records emitted after
it starts. [M30a debt gate](../../milestones/30/30a.md)

Verify ordered delivery across the snapshot-to-live boundary, explicit
reporting when unread records are evicted, and prompt termination when the
reader exits or is cancelled. An idle follower should wait for new records
without busy polling.

## Independent closure

On the installed same-disk system with the live medium detached, a graphical
Terminal following the log displayed the root remount issued from a second
Terminal. Closing the follower returned control to the desktop. A separate
installed guest returned the same 77 ordered records through both finite
snapshot interfaces.

The four-vCPU KVM log fixture passed its native payload. It compared the
snapshot and streaming prefix, observed a reader parked on the kernel wait
queue, checked ordered delivery after publication, forced eviction and
observed EOVERFLOW, then cancelled a parked reader and verified the queue was
empty. The production reader checks sequence and registers for wakeup under
the ring lock. Each open owns its cursor. This disposition covers KLOG-003.
[Independent M30a validation](../../MILESTONE_REVIEW.md#2-independent-validation)
