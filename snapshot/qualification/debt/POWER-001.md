# POWER-001 · Allow orderly shutdown from the boot recovery console

**Resolved during independent M44 review of b8f314b5.**

The founder confirmed that the USB-booted P16 rebooted into recovery
with an unmountable data partition and powered off from that prompt.
KVM also verified denial for unrelated, nested and background requests
and normal desktop and greeter power actions. See the [review](../../MILESTONE_REVIEW.md).

Original failure when booting USB with an unmountable data partition. At the
recovery prompt, `shutdown` reports error 13 and leaves the system running.
The USB system partition's `/bin/shutdown` and the local build have the
same SHA-256, `1c1cd3d0e375d4ce0242f9e2d226f71f943d1aff406804c76726b2ad08810ff7`.

Recovery init starts the console shell with PATH=/bin and legacy login policy.
The shutdown executable calls the local power broker. At revision `ecf6a264`,
the request requires a login session, and the shutdown image is eligible only
in a signed-in session. Recovery supplies no such login. The broker returns
EACCES before queueing the transition or reaching filesystem flush and ACPI
power-off. Reboot uses the same check.
[Recovery startup](../../payloads/init.rs) · [Login policy](../../payloads/init/login.rs) ·
[Command](../../payloads/commands/local_power.c) · [Broker](../../kernel/src/power.rs)

Provide narrowly scoped authority for the init-started local recovery console.
Qualify shutdown and reboot with /data unavailable. Verify that each reaches
the orderly transition, that shutdown physically powers off the USB-booted
machine, and that unrelated processes still receive EACCES. Exercise normal
signed-in and greeter power actions as regressions.
