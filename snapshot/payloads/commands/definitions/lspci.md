Use `lspci`, `lspci -n` or `lspci -nn`. Each line starts with the hexadecimal bus, slot and function address on PCI segment zero.

The default shows a class description and known vendor and device names. Numeric mode shows the class and subclass followed by the vendor and device IDs. Combined mode adds the numeric IDs in brackets to the names.

The inventory comes from the kernel's boot snapshot in `/sys/pci`. Names come from `/usr/share/hwdata/pci.bin`. Unknown devices and unavailable name data fall back to numeric IDs. A listed device may have no driver.

Exit status is 0 on success, 1 on an inventory or output error and 2 for invalid usage.
