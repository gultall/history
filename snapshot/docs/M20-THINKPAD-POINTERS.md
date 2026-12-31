# M20 ThinkPad pointer driver reference

The designated ThinkPad P16 Gen 2 (21FACTO1WW, BIOS N3TET55W 1.55) has two independent pointer transports. Bring up the ELAN trackpad on Intel Serial IO I²C first, then the Elan TrackPoint on i8042 AUX. Feed both through the existing input/seat interface. The sequences below come from upstream Linux v6.17.8, the base version of the Fedora 43 capture. The sample trackpad report and decoded button events come from the machine. Physical Gultall qualification follows the [M20 demonstration](../milestones/20/20.md).

## Trackpad discovery and initialization

1. Enumerate ACPI device `\_SB.PC00.I2C0.TPD0`. On this unit its identity is `ELAN0685`, compatible ID `PNP0C50`. The DSDT selects the ELAN entry for VID/PID `04f3:320b`, a 7-bit I²C address of `0x15` and a bus speed of 400 kHz. Evaluate the active resources. The firmware can select GPIO or interrupt resources at runtime.
2. Bring up the Intel LPSS/DesignWare I²C controller. Fedora saw PCI `00:15.0`, ID `8086:7a4c`, with a 4 KiB BAR at `0x4100800000`. Its controller interrupt was Linux IRQ 27. The ELAN device signalled report availability on a separate interrupt, Linux IRQ 53. Discover the BAR and interrupt routing at boot. Controller power, clocks/reset, interrupt delivery and any DMA dependencies still need verification under Gultall.
3. Ask the device's ACPI `_DSM` for the HID descriptor register using GUID `3cdff6f7-4267-4555-ad05-b30a3d8938de`, revision 1, function 1. On this unit the firmware returns `0x0001`. In one combined transfer to `0x15`, write selector bytes `01 00`, issue a repeated START, and read 30 bytes. Validate descriptor length and version, then use the returned report-descriptor register and length, maximum input length, and command and data registers. The Fedora bundle lacks this transport reply. Gultall can retrieve it directly during probe. [Linux ACPI probe](https://github.com/gregkh/linux/blob/v6.17.8/drivers/hid/i2c-hid/i2c-hid-acpi.c)
4. Linux's normal HID path powers on the device, sends RESET, and handles reset completion via the device interrupt and a zero input-length word. It then reads and parses the report descriptor. The trackpad's descriptor declares feature report ID `0x03` with a 16-bit Input Mode field. Linux selects touchpad mode (value 3). Feature ID `0x05` contains Surface Switch and Button Switch in bits 0 and 1; Linux requests both for normal operation. These are HID feature settings carried by the transport. Use the descriptor-provided register addresses when issuing commands. [Linux I²C HID transport](https://github.com/gregkh/linux/blob/v6.17.8/drivers/hid/i2c-hid/i2c-hid-core.c) · [Linux multitouch mode setup](https://github.com/gregkh/linux/blob/v6.17.8/drivers/hid/hid-multitouch.c)

## Trackpad report decoding

On a device interrupt Linux issues an I²C receive sized for the advertised input maximum (bounded by its buffer). The first two bytes give the little-endian meaningful length, including the length word. Handle zero separately for reset, validate bounds, then pass the remaining bytes to HID. Fedora's hidraw recording starts at the report ID. Its 572 samples all have report ID `0x54` and 29 HID bytes, corresponding to a meaningful transport length of 31.

| HID offsets, counting the report ID as byte 0 | Meaning for this ELAN descriptor |
|---|---|
| 0 | Report ID `54` hex |
| 1 | Bit 0 is physical click state. Bits 4–7 give contact count. |
| 2–3 | Little-endian scan time |
| 4–28 | Five consecutive 5-byte finger records. Within each record, byte 0 has confidence in bit 0, tip contact in bit 1 and contact ID in bits 4–7. Bytes 1–2 give X and bytes 3–4 give Y, both little-endian. |

The first recorded HID frame begins `54 10 d2 c3 03 97 04 72 05` followed by 20 zero bytes. It decodes to one contact, click released, scan time 0xc3d2, contact ID 0, confidence and tip set, X = 1175 and Y = 1394. Fedora exposes X = 0–3528 and Y = 0–2002, both at 31 units/mm. Its touchpad event stream includes a left-button press and release.

For pointer translation, retain previous positions by contact ID. Establish a fresh baseline on touch-down or finger replacement to avoid a cursor jump. Emit click transitions independently of motion and clear contact state on lift or device loss. Two-finger scrolling, if selected in the M20 design, is derived from contact motion; the report supplies absolute positions. The Linux functions `mt_process_slot`, `mt_touch_report` and `mt_sync_frame` show how contacts become input frames. [Linux multitouch decoding](https://github.com/gregkh/linux/blob/v6.17.8/drivers/hid/hid-multitouch.c)

## TrackPoint discovery and packet decoding

Fedora bound `psmouse` on the i8042 AUX port (IRQ 12) and selected protocol `TPPS/2`. The Linux TrackPoint identification command is `E1`. After the PS/2 ACK, read two response bytes: variant, then firmware revision. The Elan variant constant is `03`; Fedora logged firmware `00`. Linux assumes three buttons for this variant and skips the IBM-specific extended-button query and power-on reset. The event capture independently shows left, middle and right presses and releases on the TrackPoint node. For the full probe and parameter setup see `trackpoint_detect` and `trackpoint_sync`. The byte sequence here describes identification and streaming; the Fedora capture records decoded events rather than AUX command traffic. [TrackPoint probe](https://github.com/gregkh/linux/blob/v6.17.8/drivers/input/mouse/trackpoint.c) · [Command constants](https://github.com/gregkh/linux/blob/v6.17.8/drivers/input/mouse/trackpoint.h)

After enable-reporting command `F4` is acknowledged, motion uses standard three-byte PS/2 packets. In header byte 0, bits 0/1/2 hold left/right/middle button state, bit 4 is X sign, and bit 5 is Y sign. Byte 1 is X magnitude modulo 256 and byte 2 is Y modulo 256. For each nonzero data byte Linux subtracts 256 when its header sign bit is set; a zero byte gives zero on that axis. Negate the resulting Y delta for screen coordinates. Example packets derived from the decoder: `08 01 00` moves one unit right, `09 00 00` presses left at rest, and `08 00 00` releases it. [Linux standard packet decoder](https://github.com/gregkh/linux/blob/v6.17.8/drivers/input/mouse/psmouse-base.c#L126-L148)

Gultall's [i8042 driver](../kernel/src/i8042.rs) quiesces AUX during keyboard setup and probes for the Elan variant in the M20 desktop and diagnostic boot profiles. During AUX commands it stages tagged keyboard bytes for the existing keyboard worker. After probe, IRQ1 and IRQ12 share a serialized status/data reader and feed independent queues. The TrackPoint worker emits complete standard packets as relative motion and three independent buttons. Physical interleaving and release still need qualification on the machine.

## Evidence for replay and physical checks

On USB volume `VOLUME-A`, the directory `m20-fedora-u3YbN7/` contains the following evidence. The sibling archive `gultall-m15-hardware.35ZB5E.tar.gz` contains the DSDT and SSDTs in `acpi-tables.tar`. The repository's [hardware evidence index](../qualification/evidence/thinkpad-hardware/README.md) records the archive hash.

| File in the Fedora capture | Use |
|---|---|
| `elan-report-descriptor.bin` | 679-byte HID report descriptor, SHA-256 `98d71456ef17fa7d91501ef762f4c2e55ddddcc217b8d48740df60db741c56b2` |
| `trackpad-raw.txt`, `trackpad-events.txt` | Report descriptor and raw HID frames for replay; separate evtest run for checking axis ranges, contacts and physical clicks |
| `trackpoint-serio.txt`, `pointer-boot.txt`, `trackpoint-events.txt` | AUX protocol, firmware identification, relative motion and three independent button transitions |
| `i2c-controller.txt`, `i2c-pci-resources.txt`, `pointer-irqs.txt`, `elan-path.txt` | Linux controller configuration, device path and interrupt routing |

At physical bring-up, compare the live report descriptor and input frames with the reference, qualify each pointer independently, then exercise both with the built-in keyboard. The Fedora display log and eDP mode file in this bundle are empty. Record the actual GOP geometry, stride, pixel format and mapping lifetime under Gultall as part of the [M20 hardware checks](THINKPAD-HARDWARE.md#m20-graphics-and-built-in-pointers).
