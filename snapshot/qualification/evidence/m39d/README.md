# M39d qualification evidence

The installed native controller ran under an ordinary signed-in account on
QEMU with KVM, four vCPUs, and 1 GiB RAM. Two children reported readiness
through native semaphores. The controller truncated and wrote the original
ramfs inode, unlinked it, and created the replacement before it released
either child. The surviving child returned 17 and a fresh child returned 23.
The deliberate write to the old read-only segment produced a crash record
with the original ELF's SHA-256. A write to the new read-only segment and an
instruction fetch from it produced vector 14 with the replacement digest.
The native program also checked untouched BSS and launched successfully
from the real virtio-fs export.

- [Production native result](installed-native.txt) and [crash records](installed-crashes.jsonl)
- [Injected native result](injected-native.txt), [kernel pager trace](injected-pager.log),
  and [crash records](injected-crashes.jsonl)

The injected run recorded the late read fault, an intermediate table allocation
failure for a separate segment, empty table rollback, demand-exhaustion
termination and retirement of the address space. The native wait caller
observed kind 3 with zero status and detail. It then completed the ordinary
virtio-fs launch. The maintained fixture is [qualify_m39d.py](../../../tools/qualify_m39d.py).

Both guest runs verified the rendered [splash](splash.png). The production
guest also saved [fetch](fetch.txt) and [/sys/summary](sys-summary.json) with
release 0.39.4. The packaged /etc/version.jsonc from the final production
image matched the source byte for byte.

The disk-fixture run at 512 MiB and four vCPUs reached M0_GUEST_PASS,
including the M39d COW test, M10 exact reclamation and failed-load rollback,
M12a native spawn, and M31e shebang checks. The 128 MiB run reached firmware
boot selection and remained before kernel entry until stopped.
[512 MiB configuration and result](regression-512.json) ·
[512 MiB serial log](regression-512.log.gz) ·
[128 MiB configuration and result](regression-128.json) ·
[128 MiB serial log](regression-128.log.gz)

The boot-time comparison used the accepted M39c runtime image. Its SHA-256
matches the independently reviewed runtime at `301f3c2f` accepted in the
M39c tag. The M39d measurement used the
normal release build. The installed images used byte-identical enrolled
data and normal graphical sign-in without automatic login.
[Boot summary](boot-summary.json) · [Per-boot commands, timings and logs](boot-runs.tar.gz)
