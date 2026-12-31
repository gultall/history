# M45e dual ThinkPad physical qualification

Both machines booted the same `hardware-dual-thinkpad-final.img` to the
desktop, restarted, powered off, and retained files on the live USB data
partition. The founder also verified USB devices on both machines,
including the Anker dock. Both boot logs identify the data partition as
`ARCHIVE-ID-043`, matching the tested image.

The AMD log shows native ACPI S5 enabled and keyboard and mouse input
enumerated behind downstream hub ports. The USB inventory identifies the
Anker dock on controller `c6:00.4`. The Intel logs capture a USB mass-storage
device and mouse attachment and removal through a hub. [AMD boot log](amd/dmesg_boot.txt) · [AMD USB inventory](amd/usb_boot.txt) · [Intel boot log](intel/boot.txt)

## Adapter observations

| Machine and phase | Adapter status | Battery state | Battery rate |
| --- | --- | --- | --- |
| Intel, plugged in | Connected | Idle | 0 W |
| AMD, plugged in | Unknown | Idle | 0 W |
| AMD, unplugged | Unknown | Discharging | 17.774 W |
| AMD, reconnected | Unknown | Idle | 0 W |

The AMD battery samples follow the physical power changes, but the adapter
reports remain unknown throughout. The AMD boot log also records an open
lid and unavailable panel brightness. Panel dimming and lid blanking were
not demonstrated by these captures. [Intel power](intel/power.txt) · [AMD connected](amd/battery.txt) · [AMD unplugged](amd/discharge_batt.txt) · [AMD reconnected](amd/reconnect_battery.txt)

The captured AMD AML was replayed in ACPICA's userspace simulation.
Strict execution failed with `AE_AML_NO_RETURN_VALUE` in `ALIB(1)`.
`ALIB` stores the result of `A026`, which performs its side effects
and exits without an explicit return. With ACPICA compatibility mode and
the EC region redirected to simulated memory, toggling the firmware's
`HPAC` field produced `1 → 0 → 1` from the same `_PSR`. Physical SMU
mailbox responses remain to be verified on the ThinkPad. [Firmware table analysis](../amd-p16s/firmware/README.md)
