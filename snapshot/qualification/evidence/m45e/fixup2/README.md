# M45e corrective hardware qualification · 2026-12-23

The founder ran the reviewed hardware-fixup2.img on both ThinkPads.
The reviewer checked the mounted stick with lsblk against the image GPT.
Disk ARCHIVE-ID-030, system
ARCHIVE-ID-032 and data
ARCHIVE-ID-033 matched. The evidence came from
the data filesystem ARCHIVE-ID-066. These selected
guest reports omit internal drive serials and aliases. The cumulative
reattachment log includes the initial attachment.

Both boot pairs show firmware xHCI halt, the matching data PARTUUID and
graphical startup. Disk lists place / and /data on usb0p2 and usb0p3.
The Patriot boot stick used Intel VT-d at 00:14.0 port 18 and AMD-Vi at
c6:00.0 port 7. AMD's SanDisk used Bulk-Only on c6:00.0 port 1. The
JMicron used SuperSpeed UAS on c6:00.4 path 2.2.2. Both hosts appear in
[the AMD translation report](amd/iommu.txt). AMD boot battery telemetry
shows 98% discharging at 21.412 W. On AC it shows 97% idle. The power
reports agree on the AC transition.

The founder confirmed the requested checks including persistence after
reboot and power-off, AMD removable-only use, built-in input and USB
coexistence, AC transitions, tray and Battery history, and both drives'
write, safe eject, reconnect and readback with root accessible. These
interactive results rely on founder observation. The attached reports
establish device state and placement. The sole first-try exception was
dock input, recovered on reconnect and tracked in [USB-001](../../../debt/USB-001.md).
