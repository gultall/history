# M43d hardware identity

The kernel reads the physical SMBIOS entry points supplied by Limine v9
base revision 3 while the BSP owns the boot page tables. It prefers the
SMBIOS 3 entry and falls back to the 32-bit entry if the first probe cannot
validate a table. It checks anchors, declared entry lengths and checksums,
including the intermediate legacy checksum. The firmware mapping helper
validates the physical range against the retained boot memory map before
reading it. The optional probe bounds mapping and scanning to a 1 MiB
advertised table per entry point. SMBIOS 3 advertises an upper bound and
the scan stops at a validated end record. SMBIOS 2 uses the declared
length and structure count. Tables predating SMBIOS 2.2 can end at the
count without an end record.

A structurally truncated or unterminated table supplies no identity.
The first instance of each identity record supplies its fields when it meets
the base structure length. An absent
field, zero or invalid string reference, empty string, invalid UTF-8 or
control character within a trimmed string leaves that field unavailable.
The kernel retains trimmed strings up to 64 UTF-8 bytes per field. This
fits a complete worst-case escaped report in the short-report buffer.
The capture is allocation-free apart from any page tables needed by the
existing firmware mapping helper. Mapping failures leave boot free to
continue. Only kernel-owned copies of decoded values remain after handoff.

Ordinary users can read version 2 of `/sys/hardware` as one JSON object.
The report reflects boot-time values and every field can be null.

| Fields | SMBIOS source |
| --- | --- |
| `manufacturer`, `product_name`, `product_version`, `product_sku` | Type 1 system information. Product name and version are independent strings. |
| `chassis_type` | Numeric Type 3 enclosure code with the chassis lock bit cleared. A zero code is unavailable. |
| `firmware_vendor`, `firmware_version`, `firmware_date` | Type 0 firmware information. Date retains the firmware's text format. |

System → Computer and `fetch` read this report at launch. They usually
display the product name, falling back to product version when only that
is available. When Lenovo supplies a product version beginning with the
word “ThinkPad”, both show that version as the model. This preserves the
machine-type code in the report while showing the friendly model in the UI.
Both display the firmware version. System also displays the firmware
vendor and date and retains the independent firmware type from
`/sys/summary`. Missing display fields show “Unavailable”.

The Programs submenu excludes Control Panel and every executable
registered in its directory. Both use the same entry list. Menu search,
existing shortcuts and each applet's own entry point continue to use the
full catalog. Settings opens Control Panel and Clipboard. The desktop
context menu still opens Appearance.

The firmware layouts follow the [DMTF SMBIOS specification](https://www.dmtf.org/sites/default/files/standards/documents/DSP0134_3.8.0.pdf)
and the entry point handoff follows the [Limine v9 protocol](https://github.com/limine-bootloader/limine/blob/v9.x/PROTOCOL.md#smbios-feature).
