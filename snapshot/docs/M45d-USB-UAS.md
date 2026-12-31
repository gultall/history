# Native USB Attached SCSI

Gultall selects the SuperSpeed UAS alternate setting when the controller
supports a four-entry primary stream array and the device offers command,
status, data-in and data-out pipes with the required directions and streams.
The xHCI slot is configured before selecting a nonzero alternate setting.
Bulk-Only Transport remains available when the device offers it and UAS
selection is unavailable. The `lsusb` output and System Properties show the
selected transport. The existing `/sys/usb` storage kind includes an optional
`transport` field.

The controller owns the command ring, stream arrays and transfer rings.
Each capable slot reserves five DMA pages in the existing device domain
before activation. Two nonzero stream IDs have independent status rings,
data rings and buffers. The command ring is shared because its endpoint
does not use streams. Page-sized block transfers can submit two disjoint
SCSI commands together. Each transfer event is matched by slot, endpoint
and TRB address, and each status IU is checked against its command tag.
The controller gate serializes batches and flushes. The data pages remain
private to xHCI and never reference caller memory.

A fault leaves the slot's resources pinned. A successful Disable Slot
settles DMA before the rings and stream contexts can be cleared and reused.
An uncertain slot retirement uses the controller's existing halt and
domain-revocation path. A failed published write can have reached the
device. The storage stack does not replay it over Bulk-Only Transport.

The initial SCSI disk profile uses LUN 0, 512-byte logical sectors and
READ CAPACITY(10). Selective root-port suspend is limited to the existing
Bulk-Only path. Firmware and the board-specific native xHCI takeover
determine whether Gultall can use a controller at boot.

## Removable media

The session automounter reads the filesystem label before mounting.
A usable label becomes the name under `/mnt`. A collision adds the partition
device name in parentheses, with the device name and numbered device names
available when those entries already exist. File Manager uses the mounted
name. The desktop background menu can show or hide mounted volume icons
without affecting the mounts. The volume actions re-resolve the attachment
by its devfs identities. Dragged volume positions are remembered for the
attachment during the session, but a remembered or dropped position never
covers a saved icon or another volume: if it would, the volume takes the
first free grid cell and forgets the conflicting spot, and reconnecting
assigns a free cell.

Each online removable whole disk is published under `/sys/disk/usb<port>-<seq>/stats`
alongside its devfs nodes, with `device_name` set to the reusable `usb<port>`
name, and retired when the attachment is removed. Open report handles retain a
reference to their own attachment and never sample a replacement. Reconnecting
on the same port allocates a new sequence ID so Resource Monitor starts a fresh
rate baseline even between samples, while labeling each disk by its
`device_name`.

## Test fixture

The founder authorized using the 465.8 GiB Samsung SSD 860 EVO 500GB behind
the JMicron bridge `152d:a580`. Fedora on the ThinkPad P16s Gen 4 AMD shows
it at Bus 004, Port 002 with `Driver=uas` and `5000M`. Its descriptors
advertise Bulk-Only alternate setting 0 and UAS alternate setting 1.
Linux assigns the disk `sda` with partition `sda1`. Record the physical
connector used on the designated ThinkPad P16 Gen 2 in the physical run.

Use `just test-usb-uas` for descriptor and IU checks alongside the existing
Bulk-Only tests. Build the firmware-desktop image and run the guest checks
against disposable disks:

```sh
python3 tools/gultall.py build --system --firmware-desktop --system-image build/m45d-thinkpad.img
just qualify-m45d-uas --image build/m45d-thinkpad.img --output build/m45d-uas
just qualify-m45d-uas --image build/m45d-thinkpad.img --output build/m45d-labels --mount-labels
python3 tools/qualify_m45d_desktop.py --image build/m45d-thinkpad.img --output build/m45d-desktop
just qualify-m45d-monitor --image build/m45d-thinkpad.img --output build/m45d-monitor
```

The physical qualification uses the JMicron disk as a secondary attachment.
Boot the candidate on the designated ThinkPad and check that `lsusb` shows
`[UAS]`. Exercise the same data through a direct port and the M45c SuperSpeed
hub, including a verified write, safe unmount, reconnect and a disconnect
during a separate I/O operation while the system disk stays attached.
