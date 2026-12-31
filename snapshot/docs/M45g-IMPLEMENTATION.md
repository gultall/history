# M45g virtual-machine installation

## Test configurations

Both guests use x86-64 UEFI, two vCPUs, 1 GiB of RAM, a firmware
framebuffer, an i8042 keyboard and a relative PS/2 mouse. Create a fresh VM
with the release image converted to a fixed virtual hard disk and a second,
empty virtual disk on its own NVMe controller. Each controller has one
namespace. Boot the release disk, install with Bitblast, shut down, detach
the release disk and boot the target. A 1.5 GiB target leaves space for the
36 MiB EFI template and separate 160 MiB root and 64 MiB data volumes used
in qualification.

- VMware Workstation 26.0.1 (25688693), hardware version 21, EFI 2.7
  ROM `VMW201.00V.25600138.B64.2607151225`, SVGA with 3D disabled, NVMe
  devices on separate PCIe root ports. USB, audio and networking disabled.
- Oracle VirtualBox 7.2.22 RPM Fusion (r175245), ICH9, EFI, VMSVGA
  without 3D acceleration, IOAPIC, Minimal paravirtualization and no
  guest IOMMU. Both NVMe controllers used host I/O caching in the
  completed qualification run. The disposable VDI backing files were
  on host tmpfs. The marker was tested across guest power cycles.

Use a copy of the raw release image when converting it for a VM. The second
disk is the only target authorized for partition replacement. Follow the
normal [Bitblast review steps](M30a-INSTALLER-TEST.md) and verify the
confirmed disk and partition assignments before accepting writes.

## Target discovery and boot identities

Bitblast enumerates canonical whole-disk block nodes with the existing
metadata and control capabilities. The release disk is busy. Partition
nodes, duplicate aliases, hot-plug nodes, unavailable layouts and devices
outside the 512-byte GPT installation profile are excluded. The kernel
still binds the rendered review to retained handles, device identities,
map revisions and partition ranges before reservation or writing.

The ESP records the root disk GUID, root PARTUUID, and the data PARTUUID.
Split data additionally records its own disk GUID. Boot checks these
identities across enumerated fixed devices before ext4 probes or replays
the volumes. Keep-data discovery reads the prior ESP and checks the same
identities. The installed system can boot after PCI slot changes, and split
root/data can use different storage transports. See the
[volume and boot contract](fs_layout.md#volumes-and-boot).

The production kernel uses the firmware framebuffer after virtio graphics
activation if no adapter registered. The explicit firmware desktop entry
also enables it. Seat input discovery is independent of display and
storage. An i8042 AUX device that identifies as a three-byte PS/2 mouse
registers under `/dev/relmouse-ps2`. The existing TrackPoint path remains
available for the observed ThinkPad variant.

## Firmware handoff

The two emulated PCI profiles establish direct DMA only for the known
virtual platform with no advertised remapper. The common handoff stops
bus mastering before activating native controllers and still rejects
unaccounted active functions. The scoped VMware ISA bridge has a
hardwired Bus Master bit and no active legacy DMA peripheral in this
profile. The VMware and VirtualBox S5 exceptions apply to captured DSDT
revisions. VirtualBox's preparation only writes debug output. VMware's
preparation clears the audited CRST bit while preserving the rest of the
host bridge register. Neither profile grants general runtime AML access.

Admin commands are serialized, with at most one command outstanding at a
time. A completion is identified by phase, SQID and CID; the reported SQ
head must remain within the queue bounds but need not equal the next slot,
because completion of the single outstanding command already makes its
slot reusable. The tested VirtualBox controller reports the just-consumed
slot rather than the next head. Concurrent admin commands would require
explicit head-based queue-space accounting. The ordinary NVMe command
timeout remains five seconds. Failure to identify a valid completion
isolates the controller and retains DMA backing unless quiescence is
established. A normal shutdown flushes mounted ext4 volumes before
retiring the native controller.

## Virtio-blk timeout policy

Report a read, write or flush completing at or beyond 500 ms as late.
Read and write requests get two seconds. Flushes get five seconds because
a backing flush may need to persist preceding writes. Configuration and
identity checks and reset acknowledgement each have a 500 ms budget.
The former 500 ms I/O cutoff retired entire disks. QEMU delay tests
observed roughly 800 ms completions for all three operations and recovery
from a read or write held for 2.4 seconds and a flush held for 5.4 seconds.
Normal VMware and VirtualBox installation and persistence runs exercise
NVMe, which uses its existing timeout and isolation policy.

The worker consumes valid used-ring entries before acting on expired
requests. Activation keeps `checking` set until the initial `GET_ID`
identity probe completes so no external requests are admitted during the
probe; the probe selects a free slot, matches its own request identity,
and dispatches any other completion like `step()`. A stalled queue closes
admission and the worker can make one reattachment attempt. Reset
acknowledgement is the ownership boundary before reuse of DMA buffers or
ring indices. The worker rejects changes to negotiated features, geometry,
queue layout or the fixed disk serial reported by GET_ID. A disk with no
usable serial keeps the extended deadlines and retires after a hard
timeout. Failed identity or reset checks leave the disk offline. If reset
cannot be acknowledged, live DMA backing remains pinned.

Outstanding writes and flushes are never replayed. Submitted operations
return uncertain outcomes, while requests still waiting for a descriptor
remain unsubmitted. Ext4 keeps its existing fail-stop behavior when a
journal transaction cannot establish durability. Remount and recovery
after reboot preserve writes fenced before an uncertain operation. Verify
using `tools/qualify_m45g_recovery.py`, which delays a disposable disk in a
separate local nbdkit process and verifies the cold-boot readback with
`e2fsck -fn`. In-process QEMU blkdebug holds can also exercise late
completion. An indefinite blkdebug breakpoint can block QEMU's own reset
drain and management thread.

## NVMe stall injection and mixed-target qualification

Controlled NVMe write-stall qualification uses
`tools/qualify_m45g_nvme_stall.py` (`just qualify-m45g-nvme-stall`) with a
release image built with `GULTALL_M45F_NVME_TESTS=1`. The harness serves
a disposable 64 MiB monolithicFlat VMDK extent through `nbdkit`
(`delay-write=8` and `log` filters) exported over FUSE by
`qemu-storage-daemon`. On direct-DMA virtual platforms without a guest
IOMMU, `Controller::isolate` clears PCI Bus Master (`bus_master=0`) and
calls `retire(false)`, so `dma/direct.rs` intentionally returns
`Err(Unsupported)` and keeps DMA backing pinned because late DMA cannot
be revoked. On VirtualBox 7.2.22, an 8.008 s host write stall triggered a
5.008 s guest timeout (`MayHaveWritten(DeviceLost)`), `bus_master=0`,
`NotSubmitted(DeviceLost)` on the follow-up write, unchanged reads on the
independent witness controller (`007000`), and normal boot to
`init: desktop ready`, with exactly one 4 KiB write at `0x101000`
reaching the host backing file. On VMware Workstation 26.0.1 (with
`user_allow_other` enabled in `/etc/fuse.conf` so setuid-root
`vmware-vmx` can open the FUSE-backed extent), an 8.008 s host write
stall triggered isolation of controller `1b0000`
(`elapsed_ns=8026248867`, `MayHaveWritten(DeviceLost)`, `bus_master=0`,
`DMA isolation Err(Unsupported)` keeping backing pinned),
`NotSubmitted(DeviceLost)` on the follow-up write, unchanged reads on
witness controller `130000`, and normal boot to `init: desktop ready`,
with exactly one 4 KiB write at `0x101000` reaching the host backing
file.

Mixed-target QEMU/KVM installation (NVMe root + separate virtio-blk or
NVMe data, plus same-disk control) is qualified by
`tools/qualify_m45g_mixed_install.py` (`just qualify-m45g-mixed`), which
verifies GPT/EFI selectors and boots the installed system with the NVMe
root moved to a new PCI slot. Across 13 tmpfs runs (4 pre-fix `--data
virtio`, 2 under parallel host CPU load, 3 on the earlier pre-commit
image, and 4 post-fix across `virtio`, `nvme`, and `same`) plus one
900 s LUKS-Btrfs run, zero kernel faults occurred; the origin of two
earlier pre-commit copy-time faults (including a cleared low byte on the
4 KiB kernel-text PTE for `gultall::pm_timer::now_ns`) remains
undetermined.
