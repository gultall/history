# M27 ThinkPad USB and firmware handoff

The founder collected the Linux observations and photographed Ponderosa's
pre-driver handoff screen on the ThinkPad P16 Gen 2, type `21FACTO1WW`,
with firmware `N3TET55W` version 1.55. The Linux captures are on the
transfer drive under `m27-capture/`. The photograph was supplied in the
implementation session. Its SHA-256 is
`f25844f3e73374a70f8f1ed3b8621dff46235e012feed1aea0c9265449305d72`.

## Linux candidate media

| Capture | Port | Device | Geometry |
| --- | --- | --- | --- |
| `m27-thinkpad-AQo3tM` | Preferred right USB-A, SuperSpeed root port `2-2` | Patriot Memory `13fe:5500` | 31,675,383,808 bytes, 512-byte logical and physical sectors |
| `m27-thinkpad-skvGwk` | Secondary left USB-A, SuperSpeed root port `2-1` | Transcend reader `8564:4000` | 31,914,983,424 bytes, 512-byte logical and physical sectors |

Both are directly attached to Intel chipset xHCI `0000:00:14.0`
(`8086:7a60`) at 5 Gbit/s. Both expose a SCSI Bulk-Only Transport
interface at configuration 1, interface 0, alternate 0. Bulk endpoints
are `0x81` IN and `0x02` OUT with 1024-byte maximum packets.
The preferred device reports `bMaxBurst=3`. Linux reports write-through
and no FUA for both devices. That is Linux's current block-queue policy.
Ponderosa's claimed durability still requires its own flush handling and
physical persistence across the required transitions.

## Firmware handoff photograph

The screenshot shows `OS VERSION: Milestone 27`, xHCI PCI command
`0x0006`, and BAR0 encoding `0x00000041:51620004`. This puts the
controller's MMIO aperture above 4 GiB. Memory decoding and bus mastering
were enabled by firmware.

The DMAR table has a 39-bit host address width and flags `0x05`. Its
include-all segment-zero unit is at `0xfed91000`. Linux lists xHCI in
that unit's scope and finds no RMRR. The pre-driver probe read VT-d
version `0x00000050` and `GSTS=0x40000000`. The root-table pointer
status bit is set. Translation and interrupt remapping are off at this
point in this boot. The platform opts in to DMA protection. Linux
subsequently enables translation and interrupt remapping. The controlled
handoff checks ended at the expected halt.
[Intel VT-d architecture specification](https://cdrdv2-public.intel.com/671081/vt-directed-io-spec.pdf)

This evidence establishes the transport and initial hardware state.
The probe's UEFI boot establishes that firmware can load the kernel from
the medium. Native USB I/O, writable-root boot, and orderly power
transitions are separate M27 acceptance checks.

## Follow-up requester capture

The second pre-driver photograph, SHA-256
`69748884d4b41eb4c1d91f9128d2a2554720d59a324b0b79d444b7d64b2d1ef8`,
confirms the same DMAR base and status. It shows bus mastering enabled on
the host bridge, xHCI, PCIe bridges `00:01.0`, `00:06.0`, `00:1d.4`,
`01:00.0`, and `02:01.0`, LPC/eSPI `00:1f.0`, audio `00:1f.3`,
graphics `03:00.0`, and NVMe at `06:00.0` and `07:00.0`. Every function
with a readable PCIe Transactions Pending bit reported it clear.

The xHCI command was zero and status was `0x00000019`. Of 26 root ports,
the probe showed connections on ports 3, 4, 9, 14, and 18. Port 18 was
the sole SuperSpeed connection with `PORTSC=0x00001203` and speed ID 4,
corresponding to the Patriot on the right USB-A connector.

## Common-image boot identity experiment

The optional probe was extended to read the pinned Limine executable-file
response. Under KVM the exact same MBR image booted once through virtio-blk
and once through USB mass storage at the emulated xHCI controller. Both
responses reported partition 1 and generic disk media. Both returned zero
for the MBR disk ID even though the raw sector contained `0xda970523`.
The first test expecting the on-disk ID failed. The raw follow-up produced
the same zero on both transports. The common-image root selector needs an
explicit image identity that the native candidate devices can be checked
against before any recovery or write. [Limine file response](https://github.com/Twopic2/limine/blob/v9.x/PROTOCOL.md)
