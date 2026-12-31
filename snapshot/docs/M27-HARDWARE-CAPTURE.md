# M27 ThinkPad hardware capture

Use the designated ThinkPad P16 Gen 2 and a separate disposable USB boot drive.
Keep the transfer drive labeled `VOLUME-A` available for returning evidence.
Use a built-in USB port for the candidate and record its location. Keep the same
port for the Linux capture and the Gultall handoff probe.

## Capture the boot candidate from Linux

Open a terminal in the `m27-capture` folder on the transfer drive. Attach the
candidate and identify its whole-disk path using `lsblk -o NAME,TYPE,TRAN,MODEL,SIZE,MOUNTPOINTS`.
The collector uses `lsblk`, `lsusb`, `lspci` and `journalctl`. Fedora provides
`lsusb` and `lspci` in the `usbutils` and `pciutils` packages.

```sh
sudo bash ./collect_m27_thinkpad.sh /dev/sdX
```

Substitute the candidate path. The collector reads its USB descriptors, Linux
block-queue properties, controller details and selected ACPI tables and boot
messages. It saves them in a new `m27-thinkpad-*` directory. Add `notes.txt` with
the port location and whether that drive can be erased for testing.

## Measure Gultall's firmware handoff

From the same folder, verify the diagnostic image with `sha256sum -c SHA256SUMS`.
Writing the image erases the chosen target, so select only the separate
disposable candidate. On Linux with a Gultall checkout, use the existing
confirmation and readback tool from the checkout root.

```sh
just flash-image /dev/sdX /absolute/path/to/m27-capture/m27-handoff.img
```

On Fedora without a checkout, the Disks application's **Restore Disk Image**
operation can write the raw image to that same disposable candidate. Check the
model and capacity of the destination on the confirmation screen.

Safely eject the drives, connect the diagnostic drive to the recorded port,
and select it from the ThinkPad's one-time UEFI boot menu. Leave the target's
firmware settings as used for prior Gultall testing. Photograph all lines from
`M27 HANDOFF BEGIN` through `M27 HANDOFF END`. If the probe stops earlier,
photograph the last screen. After the probe stops, power off with the physical
button. Boot Linux and save the photograph beside `notes.txt` on the transfer
drive.

The diagnostic image stops before driver discovery and reads the PCI command
and BAR values for the chipset xHCI function and the VT-d Global Status Register
for each firmware-listed remapping unit. It never requests xHCI ownership,
enables bus mastering or submits storage I/O. PCI configuration reads use
the standard selector/data ports. `GSTS` records firmware translation and
interrupt-remapping state at Gultall entry. The Linux capture describes Linux's
later configuration. [Intel VT-d architecture specification](https://cdrdv2-public.intel.com/831418/vt-directed-io-spec.pdf)

The writable-root, Editor, shell, reboot and power-off checks require a later
M27 candidate image with native USB storage support.
