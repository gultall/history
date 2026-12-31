# PCI ID Project database

`pci.ids.gz` contains the unchanged [PCI ID Project](https://pci-ids.ucw.cz/)
database, version 2026.12.03, from Fedora package
`hwdata-0.414-1.fc45.noarch` at `/usr/share/hwdata/pci.ids`. The upstream
file offers GPL version 2 or later or the 3-clause BSD license. Gultall
uses the [BSD option](LICENSE) and installs the notice at
`/usr/share/licenses/pci-ids/LICENSE`.

The uncompressed SHA-256 is
`6537dd81c73e63a39897a50be13ba2b177ba25b3e49c71ac92e667bbda179f39`.
To refresh the snapshot, verify its header and licensing, compress it
with `gzip -n -9 -c pci.ids > vendor/pci-ids/pci.ids.gz`, and update the
version, source and checksum here and in [the generator](../../tools/pci_names.py).

`just build-system` verifies the snapshot offline and installs a single
`/usr/share/hwdata/pci.bin`. System Properties and `lspci` use the
[shared userspace reader](../../payloads/lib/pci_names.rs). Each reader
loads and validates its own immutable snapshot before looking up names.
Missing, unreadable or corrupt data leave the numeric inventory and class
labels available. Subsystem IDs are omitted because the kernel inventory
supplies vendor, device and class. A match identifies the hardware
independently of driver availability.

## Binary format version 1

All integer fields are little-endian unsigned 32-bit values. The header
contains the four bytes `PCID`, version 1, vendor count and device count.
The vendor index and then the device index follow in ascending key order.
Each record gives a key and a byte offset into the following shared pool
of NUL-terminated UTF-8 names. Vendor keys are 16-bit IDs extended with
zeroes. Device keys combine the vendor in the high half and device in
the low half. The last four bytes contain CRC32C over all preceding bytes
with initial state `0xffffffff` and no final inversion.
