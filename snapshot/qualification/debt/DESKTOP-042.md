# DESKTOP-042 — Run As takes a long time and the desktop stops responding

**Resolved in [M47d](../../milestones/47/47d.md).** Follow-up
to [DESKTOP-034](DESKTOP-034.md) from physical M46b qualification.

## Founder update after corrective review

The founder reported that Run As works on the ThinkPad and explicitly
waived further hardware qualification for M47d, requesting VM requalification.
No physical timing series was supplied. The criteria below preserve the
original investigation. The [final review](../../MILESTONE_REVIEW.md)
verified cold command completion in 0.823 s versus 5.072 s on M47c
and confirmed both success and cancellation on live USB KVM.

## Observation

On the live ThinkPad desktop, invoke `runas` from Terminal. The founder
reported that the desktop now stays up, but the command takes a long time
and the desktop does not respond during the wait. The duration, the phase
of the delay and whether cancellation has the same symptom are unknown.
M46b QEMU checks established continuity and command outcomes. They did
not measure responsiveness during the handoff.

The founder accepted M46b with this issue outstanding. M47d covers session
controls and authentication, making it the checkpoint for correcting
the stall while preserving the trusted prompt's input isolation.

## Closure criteria

- Reproduce with a fresh prompt on the live ThinkPad firmware desktop
  and compare with a live USB QEMU guest. Keep another window with visible
  activity and a background job running. Use a short command such as
  `runas Administrator /bin/cat /etc/version.jsonc`.
- Measure submission to prompt, authentication submission or cancellation
  to desktop input recovery, and command completion. Exclude time the user
  spends deciding or entering a password. Record the longest interval
  without visible feedback and identify which stage accounts for it.
- Correct the delay. Report repeated before and after timings for success
  and cancellation. Verify prompt feedback remains responsive, control
  returns promptly, and ordinary desktop input and repaint resume without
  an unexplained pause. Keep input exclusive to the trusted prompt while
  it owns the seat. Do not weaken authentication or log credentials.
- Check that the same Terminal, other window and job survive both paths.
  Verify the authorized command's output and zero status. Cancellation
  must return failure without running the command.
