# AMD ThinkPad physical input and USB retest

The founder booted `hardware-input.img` (Ponderosa 0.45.5, commit `5ecfd26d`)
from removable storage and reached the desktop. The built-in keyboard,
touchpad, TrackPoint movement and all three TrackPoint buttons worked.
An external USB keyboard, mouse, and storage also worked in the same session.
The founder reported a successful reboot and an unsuccessful shutdown.

The submitted `dmesg.txt` records that firmware entered ACPI mode before
i8042 initialization. It also shows that the new deadline-driven capture
worker actually recovered output from both i8042 ports on hardware.

```text
[    4.117732] ACPI SCI: firmware ACPI mode enabled
[    4.139169] I8042 initialized default-set2 translation-deferred=1 keylock-ignored=1 AUX-disabled=1
[    4.171451] INPUT registered /dev/relmouse-trackpoint source=2 variant=03 firmware=00
[    4.219874] INPUT registered /dev/keyboard-i8042 source=1 observed-state-only=1
[    6.472753] I8042 periodic capture recovered keyboard output
[    6.929767] STARTUP init pid=18 event=1: Graphical desktop ready
[   16.707281] I8042 periodic capture recovered AUX output
```

`/sys/iommu` reported `mode=amd-vi` and `reason=device-isolation`, with
translated domains for `c1:00.0`, `c4:00.4`, `c6:00.0`, `c6:00.3`, and
`c6:00.4`. The Patriot `13fe:5500` live drive used Bulk-Only at SuperSpeed
on `c6:00.0` port 7. The before/after `lsusb` captures identify the attached
PixArt `093a:2510` mouse and Logitech `046d:c31c` keyboard behind a USB 2 hub,
and the JMicron `152d:a580` storage device at SuperSpeed with UAS behind a
USB 3 hub. The peripherals and live drive used the same xHCI controller.
The submitted results cover usable external storage and UAS enumeration.
The remaining storage steps are cross-controller hot-plug and documented
file readback after eject/reconnect and reboot.

The boot log retains CPU, SMBIOS, and clock information without the verbose
memory map and ACPI table inventory. It reports `S5=false reset=true` and
identifies the unsupported firmware `_PTS` ownership policy. The reboot
result comes from the founder's report. Brightness, lid-driven backlight
behavior, and battery telemetry were outside this run's verified results.
