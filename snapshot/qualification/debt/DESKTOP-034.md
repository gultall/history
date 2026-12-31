# DESKTOP-034 — Terminal disappears after the live Run As prompt

**Resolved.** The founder discharged the M46b gate. The
[final M47d review](../../MILESTONE_REVIEW.md) verified session
continuity and closed the remaining [DESKTOP-042](DESKTOP-042.md) follow-up.

During M46b physical qualification the founder confirmed the desktop
stayed up. On both virtio and USB QEMU guests the same Terminal, Paint
and background job survived cancellation and authentication. The
physical report did not separately document each process or status.

## Original M45c observation

On the live ThinkPad desktop, `runas Administrator cat /sys/usb-hid-trace-start`
opened the trusted password prompt. After a long wait the desktop
remained visible and the application windows were gone.

On the earlier trace image, the same visible failure occurred in a
live USB KVM guest with `runas Administrator cat /etc/version.jsonc`.
The guest logged the trusted prompt being ready. The Terminal disappeared
and the command's completion witness was absent. The run did not
establish which processes exited or which handoff step failed.
Local evidence is under `build/m45c-live-runas-usb2/`.

## Original closure criteria

- From an ordinary live Terminal, run a command that reads a normal
  file as Administrator with a fresh password prompt. Observe the
  command output and exit status, the same Terminal and other open
  windows, and a running background job across the prompt.
- Check both successful authentication and cancellation on QEMU and
  the ThinkPad firmware-desktop path. If the failure recurs, record
  compositor, login-session, Terminal and job lifetimes and identify
  the stage responsible for the wait or window loss.
