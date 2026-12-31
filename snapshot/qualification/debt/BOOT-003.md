# BOOT-003 — Overlap the splash Escape window with init startup

**Open for independent and ThinkPad verification. Assigned to M58a.**
The M42b follow-up starts the one-second interval after the Escape hint
is visible. Installed init runs during the interval. The graphics worker
waits for any remaining time before acquiring either scanout.
[Installed boot path](../../kernel/src/task.rs) ·
[Presentation timer](../../kernel/src/framebuffer.rs)

In three M39b KVM boots with the loader countdown disabled for measurement,
the median interval from the splash input marker to service startup was
1.01 seconds. Service startup then took 0.42 seconds to reach greeter launch.
These measurements established the opportunity for overlap.
[M42b installed QEMU comparison](../../docs/M42b-REASSESSMENT.md#boot-overlap-and-first-provisioning-follow-up).

## Correction and verification

Start the deadline once the Escape hint is visible and keyboard input can
reveal diagnostics. Let init and services run during the window. On an
unattended graphical boot, wait at display takeover only for any time still
owed. Preserve the existing text and recovery paths, including boot progress
when a timer cannot be allocated. [Splash and input contract](../../docs/M35-IMPLEMENTATION.md#escape-and-diagnostic-ownership)

On installed QEMU and ThinkPad systems, compare repeated unattended boots
before and after the change with the same one-second Limine countdown in
both runs. Record median time to graphical sign-in and show that init starts
during the splash window. On a separate boot for each platform, press Escape
near the end of the full second and verify that the boot transcript appears
and startup continues to sign-in. The loader countdown has its own
[installer debt record](BITBLAST-004.md).
