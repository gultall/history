# AMD ACPI adapter retest

The AMD ThinkPad booted `hardware-dual-thinkpad-ac.img` to the desktop. The
boot log shows data PARTUUID `ARCHIVE-ID-044` and a
successful native adapter evaluation at 4.849 s:

> ACPI AC status: ThinkPad TP-R2X _PSR completed the SMU transition

At 24.763 s, the EC dispatched query `0x27`, logged in hexadecimal as
`last_query=Some(27)`. The captured DSDT's `_Q27` handler calls
`SCMS(0x12)` before notifying the AC adapter and the thermal zone.
`SCMS` begins by filling the Lenovo SMI mailbox in SystemMemory. It is
the likely source of the rejected 8-bit write. The log does not identify
the address. The failure occurred about 230 ms before the dock's USB HID
devices detached, consistent with AC being disconnected at the dock.
SCI service switched to polling and the periodic `_PSR` reader remained
available.

The founder confirmed that Resource Monitor displayed AC on → off → on
→ off and showed the battery level on this image. This verifies the
user-visible AC transitions on the physical AMD ThinkPad. The firmware
notification path remained blocked on this run.
[AMD boot log](amd.boot.txt) · [Captured DSDT](../amd-p16s/firmware/DSDT.dat)

The notes confirm that the AMD brightness keys have no visible effect.
The boot log reports unavailable backlight control. The other notes cover
hiding unavailable brightness settings, Editor save behavior, deletion
confirmation when Trash is unavailable, and a controller-to-hub-to-device
tree in the USB hardware view. [Founder notes](notes.txt)
