`lsusb` lists devices the native USB host has identified on its root ports
and through external hubs.
Each row includes the PCI host-controller address, port path, negotiated
link speed, hexadecimal vendor and product IDs, and any usable
manufacturer and product strings. Storage rows show the active UAS or
Bulk-Only transport.
With no names, the command displays a device-class description.

The inventory comes from `/sys/usb`, which also supplies the USB devices
category in System Properties. It can include USB devices awaiting a
driver. A path such as `7.3` identifies downstream port 3 on root port 7.

Exit status is 0 on success, 1 on an inventory or output error and 2 for
invalid usage.
