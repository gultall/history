# KLOG-002 — `cat /devices/klog` fails with ESPIPE

**Resolved in independent review of M27 submission `3c12f4f`.**

The founder reports that `cat /devices/klog` fails with a line reporting
error `-29` (`ESPIPE`). Run the command from the guest shell after boot, when
multiple kernel log records are available. The command should print the
available records in order and exit successfully when it reaches the current
end of the log.

Source inspection shows that `cat` advances the offset after each successful
read. The kernel log device maintains a cursor per open and requires offset
zero on every read. This explains how the first read can succeed and the
next read can fail. `dmesg` already reads with offset zero. [cat](../../payloads/commands/cat.c) · [dmesg](../../payloads/commands/dmesg.c) · [Kernel log ABI](../../docs/SYSCALLS.md#m22-kernel-log-replay)

For closure, run `cat /devices/klog` with enough retained data to require
multiple reads. Verify ordered output through the current end and exit
status zero. Preserve `cat` on ordinary files and the existing `dmesg`
behavior. Verify the command on QEMU and during M27 ThinkPad USB boot.

## Independent disposition

On the submitted USB-root image, the KVM shell printed the same ordered
snapshot through both commands, reached EOF and returned zero from
`cat /devices/klog`. It also read regular files across reboot and power-off.
The founder reported successful completion of the final two-port ThinkPad
procedure, which included reading the boot log in Terminal and returning to
the prompt. The numeric exit status was measured independently in QEMU.
This closes the ESPIPE defect. The review records a separate USB flush blocker.
[Physical procedure](../../docs/M27-USB-PORT-TEST.md) · [Independent review](../../MILESTONE_REVIEW.md)
