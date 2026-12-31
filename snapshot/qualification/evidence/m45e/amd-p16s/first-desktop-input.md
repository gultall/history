# AMD ThinkPad live desktop and built-in input

The `hardware-fch.img` live USB reached the desktop on the ThinkPad P16s Gen 4
AMD. The user reported that the ELAN touchpad could click. The built-in
keyboard, TrackPoint movement, and three buttons above the touchpad did not
work. A Logitech USB keyboard provided input for capturing the logs.

The root stick was a Bulk-Only USB device on `c6:00.0`, port 6. The kernel
mounted the system root read-only and the data partition read-write. The
`/sys/iommu` report showed `amd-vi`, `device-isolation`, the internal NVMe at
`c1:00.0`, and all four xHCI functions in translated mode. The run establishes
live desktop boot and the native AMD-Vi handoff. It supplies no physical UAS
hot-plug, reboot persistence, or Intel hardware result.

The submitted Ponderosa boot log records the following input sequence.

```text
[    3.452039] INPUT registered /dev/relmouse-trackpoint source=2 variant=03 firmware=00
[    3.452059] INPUT registered /dev/keyboard-i8042 source=1 observed-state-only=1
[    3.452180] ACPI SCI configured vector=69
[    3.454403] ACPI SCI: requesting firmware ACPI mode
[    3.534350] INPUT /dev/relmouse-elan ready source=3 HID wire bytes=31
[    4.514079] INPUT seat: attached source 1 seat 1 flags=0x3
[    4.514372] INPUT seat: attached source 2 seat 1 flags=0x6
[    4.514456] INPUT seat: attached source 3 seat 1 flags=0xe
[    5.676149] STARTUP init pid=17 event=1: Graphical desktop ready
```

Fedora uses a translated set-2 keyboard and an ELAN TrackPoint with three
buttons on i8042 AUX. Its separate HID-over-I²C touchpad provides the surface
click. Linux uses edge-triggered routes for IRQ1 and IRQ12 and independently
checks AUX IRQ delivery after polling for command responses. The registration
in Ponderosa proves that PS/2 exchanges completed and sources joined the
seat. Physical streaming and interrupt delivery still need to be observed.
[Fedora input and IRQ evidence](platform.txt) · [Linux i8042 setup](https://github.com/torvalds/linux/blob/master/drivers/input/serio/i8042.c)

The revised boot enters ACPI mode after SMP startup and before i8042 writes
its controller configuration. This prevents the ACPI-enable SMI from running
after the keyboard and TrackPoint have started streaming. This Lenovo model
also uses an eight-millisecond, deadline-driven fallback through the same
shared status/data reader as the IRQ path. The fallback logs the first
recovered output for each port without logging its contents. That distinguishes
pending controller output from a device that sends no bytes after activation.
