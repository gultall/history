# R7 physical follow-up — founder report (2026-11-16)

Following the R7 LED handoff, the founder reported:

> caps locks, commands, shell works - the framebuffer is still at 3840x2400

Record Caps Lock and interactive command/shell behavior as physically reported
working. This short report does not separately establish Num Lock indicators,
rapid/held toggles, LED reset after respawn, clock/rate/idle/SMP qualification,
startup failure display or completion of the full hardware checklist. No new
photo or firmware graphics-mode inventory accompanied this report.

The agent reread `/limine.conf` from the prepared R7 shell FAT volume using
`mtype`; it contains `resolution: 1920x1200x32`. That exact candidate previously
booted at 1920x1200 in QEMU. The production kernel adopts the supplied framebuffer
and does not perform a subsequent resolution switch.

[Limine v9 configuration documentation](https://raw.githubusercontent.com/Limine-Bootloader/Limine/v9.x/CONFIG.md)
states that unavailable requested resolutions fall back automatically. Firmware
mode availability/selection is therefore a likely explanation for the reported
3840x2400, not a confirmed diagnosis. The report does not prove that 1920x1200 is
absent from firmware modes. No replacement image or renderer change was made.
The lower-resolution request remains physically unsuccessful; identify the
firmware-exposed modes before claiming that a different request will work.
