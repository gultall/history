# POWER-002 · Allow explicit power-off after a storage failure

**Resolved during [M45a](../../milestones/45/45a.md) review on 2026-12-20.**
The founder explicitly accepted the existing injected-failure QEMU evidence
as sufficient, superseding the physical power-off requirement below.
The independent KVM run of [the power qualification](../../tools/qualify_m45a_power.py)
verified unauthorized denial, ordinary failure with a usable session,
and forced shutdown and restart despite persistent flush errors. Both
normal transitions also passed. Physical failure-path power-off remains
untested. This disposition applies only to POWER-002.

## Original issue and qualification criteria

On the ThinkPad P16 Gen 2, a USB write to the Kingston DT 101 G2 timed
out after `/data` mounted read-write. The USB driver retired the
transport. The shell lost access to its working directory and the
desktop remained responsive. Both power menu actions returned to the
desktop, and the log recorded `power: native data checkpoint or flush
failed: Io`. The power broker returns that error before retiring
services or calling firmware, so repeating the ordinary request cannot
power off a machine whose storage remains unavailable.
[Power transition](../../kernel/src/power.rs) ·
[Filesystem checkpoint](../../kernel/src/filesystem.rs) ·
[USB error handling](../../kernel/src/usb/storage.rs)

Consider an explicit local `shutdown --force` for this state, with
`reboot --force` as a companion. It should attempt ordinary writeback,
report any failed volumes and warn that recent data may be lost. Where
possible, finish and fence healthy volumes and quiesce devices before
entering firmware. Keep the normal command's error behavior and the
existing local power authorization checks. A forced action must require
an explicit choice and must never imply that failed writes reached disk.

Qualify with an injected persistent write or checkpoint failure. Verify
that ordinary shutdown reports failure and leaves the session usable, an
authorized forced request reaches firmware without waiting indefinitely
on the failed device, and unauthorized requests are denied. Exercise
normal shutdown and restart and verify the physical ThinkPad power-off.
This item is separate from [POWER-001](POWER-001.md), which covered an
unmountable data volume at boot.
