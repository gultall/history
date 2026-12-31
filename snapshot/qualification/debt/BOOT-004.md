# BOOT-004 — Monotonic clock panic before graphical sign-in

**Resolution independently verified at 4b1ec4f5.** Differential sampling reproduced the former permanent clock failure on ordered delayed reads and verified increasing timestamps after correction. Five corrected installed boots and two additional scheduling-delay cases reached sign-in. The original transcript lacks individual port samples. [Independent review and timings](../../MILESTONE_REVIEW.md)

Original finding and closure criteria follow.

In the final M40d KVM boot comparison, candidate attempt 3 reached kernel
entry and started graphical sign-in. It then panicked in
`kernel/src/process.rs:56` with `process monotonic clock unavailable/overflow:
Invalid`. The run never reached the sign-in ready marker. The candidate
completed five of six boots, including the retry, and the M40c reference
completed five of five. The timing medians cover successful boots.
[Timing summary and image identities](../evidence/m40d/boot-summary.json) ·
[Raw serial log and QEMU command](../evidence/m40d/boot-runs.tar.gz)
(`initial-candidate-03/serial.log` and `initial-candidate-03/timing.json`)

The failed boot logged registration of both the 24-bit ACPI PM timer and
HPET. The clock implementation is identical to M40c's. The log identifies
the fatal clock error, and the failing sample, trigger, and relationship to
the milestone changes remain undetermined.
[Process clock caller](../../kernel/src/process.rs#L55) ·
[Clock source selection](../../kernel/src/clock.rs#L143) ·
[ACPI PM timer sampling](../../kernel/src/pm_timer.rs#L46)

[BOOT-005](BOOT-005.md) tracks the kernel panic trace needed to retain the
caller chain in future unattended runs.

## Closure criteria

- Identify the condition that produces the invalid clock result and correct
  the boot failure while preserving the shared monotonic clock contract and
  deadline behavior across CPUs.
- Add focused regression coverage for the identified condition. Exercise the
  corrected path through graphical sign-in in an installed four-vCPU KVM guest.
- Repeat the required boot-time comparison on the corrected candidate. Retain
  each attempt and serial log for independent review. A successful retry
  alone leaves this blocker open.
  [M40d acceptance gate](../../milestones/40/40d.md) ·
  [Boot-time qualification](../../milestones/README.md#boot-time-qualification)
