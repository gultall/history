# Physical boot on both ThinkPads

The founder booted `hardware-dual-thinkpad-v3.img` on the Intel P16 Gen 2
and AMD P16s Gen 4 on December 22, 2026. Both reached the graphical
desktop. The built-in keyboard, TrackPoint and touchpad worked on both
machines. Directly attached USB input and removable storage also worked.

| Machine | Native isolation | Live USB | External UAS |
| --- | --- | --- | --- |
| Intel P16 Gen 2 | VT-d | Patriot BOT on `00:14.0`, port `18` | JMicron `152d:a580` at `00:14.0`, path `20.3` |
| AMD P16s Gen 4 | AMD-Vi | Patriot BOT on `c6:00.0`, port `7` | JMicron `152d:a580` at `c6:00.0`, port `6` |

The Intel boot record shows that Ponderosa halted the firmware-active
root xHCI controller before clearing bus mastering. The captures show UAS
enumeration and tagged command activity. They leave persistence after
eject and cross-controller storage readback pending. [Intel boot and UAS log](intel/uas_dmesg.txt) · [AMD boot and UAS log](amd/disk.txt)

## AMD dock and battery

The founder reported that keyboard and mouse through the Anker dock were
unusable. The AMD boot log shows that `c6:00.4` saw the dock-facing USB 2
and SuperSpeed hubs and reached child hubs at `1.2` and `2.2`. Both
children hit `configure_hub: Unsupported`. The v3 xHCI driver handles a
single downstream hub tier. Fedora confirmed the Anker Nano's nested
topology. The wired keyboard and Logitech receiver are behind a second
USB 2 hub at `7-1.3`. Later in the same Ponderosa run a Logitech USB
receiver at `1.3` behind a Genesys hub did enumerate and delivered
keyboard and pointer reports. The logs lack enough port-by-port evidence
to identify which of the founder's physical peripherals used each path.
[Startup and reattachment log](amd/disk.txt) · [USB inventory](amd/disk_usb.txt) · [Fedora dock topology](amd/fedora-dock-tree.txt)

The founder observed a changing battery percentage. The captures contain
no `/sys/power` or `/sys/battery` samples across AC transitions and no
completed `_PSR` SMU transaction marker. Adapter qualification and
charging/discharging rate and time estimates remain open. [AMD boot log](amd/disk.txt)

## Shutdown

On Intel, the photograph shows services retired, native storage flushed,
and both NVMe controllers completing orderly shutdown. Subsequently,
`_PTS(5)` was denied a 32-bit PCI configuration access at `0xc200054c`
and returned ACPICA status `0xf`. That address corresponds to register
`0x54c` on the Maple Ridge upstream bridge at `20:00.0`. The mailbox
write policy already admits this register on the validated bridge when
its bus mastering is clear. M45e started the additional xHCI at `48:00.0`
behind the bridge and then retired the controller without retiring its
upstream forwarding. Physical validation of the corrective shutdown
sequence remains open. [Intel PCI tree](intel/pci.txt)

AMD returned error 95 before leaving the desktop. The boot log reports
`S5=false reset=true` and an available FACS Global Lock. It also reports
PM1 event base `0x400`, TPM SMI selector `0x4`, TPM flags `0x0`, GPPA and
GPPC configuration bases `0xe0041000` and `0xe0043000`, and no optional
methods in the boot probe. The outstanding `_PTS(5)` admission work covers
the dynamically selected firmware operation regions and the Lenovo and
TPM SMI mailboxes. [AMD boot log](amd/disk.txt) · [Firmware analysis](../amd-p16s/firmware/README.md#amd-s5-execution-and-ownership)
