# M29a internal NVMe storage

Boot the production GPT image from USB. The USB image supplies / and /data.
`ls /dev` shows whole-disk and partition devices, and `disk list` shows their
capacity, identity, partition bounds and mount locations. Use the printed
identity to match approved media. GPT suffixes start at p1 and preserve table
entry numbering. The boot USB is /dev/usb0. NVMe and virtio devices use
boot-local names such as /dev/nvme0 and /dev/vd0.

When an NVMe controller supplies a usable serial, /dev/nvme-id-… is a
symbolic link to its numbered device. The alias is derived from the model,
serial and namespace ID and omits PCI address and enumeration order. Ambiguous
identities and hash collisions suppress the alias. Use the model, serial and
capacity from `disk list` for human verification.

- Run `disk edit /dev/nvme0` to inspect the existing layout. The M29a P action
  staged a single aligned replacement. In the M29c editor, B followed by F
  stages the same whole-disk layout. W reviews the changes and Y confirms
  the write. Enter defaults to No. [Current editor](M29c-IMPLEMENTATION.md)
- Run `format -T ext4 /dev/nvme0p1` to create ext4. The prompt shows the device
  identity, size and affected block range. Both commands keep the selected
  handle open through the prompt and use the foreground console input lease.
- Run `disk mount /dev/nvme0p1 /mnt/internal` to mount the selected volume.
  /mnt is the conventional location. A path can also name an existing native
  directory or a new child of a writable native directory, such as
  /home/no-such-dir. Covering a nonempty directory asks for confirmation.
- Use `disk unmount /dev/nvme0p1` to flush and detach the filesystem and
  reveal the covered directory. An automatically created directory remains.
  Leave the volume and close any handles before unmounting a busy volume.
  Existing boot mounts, /bin and /mnt/host are protected.
- Partition writes automatically refresh device nodes. Use
  `disk rescan /dev/nvme0` to refresh an unmounted disk after an outside change
  or a publication failure.

Preparation is destructive. Replacing GPT writes the backup entries and
header and flushes them before replacing the primary copy, then writes a
protective MBR. Formatting invalidates the old primary superblock and clears
the reserved Gultall recovery area before writing metadata. It publishes the
new primary after the journal, metadata and sparse backups are durable.
An interrupted operation can leave incomplete metadata. The profile has
4 KiB blocks, 256-byte inodes, extents, metadata checksums and the internal
JBD2 v3 CRC32C journal. It uses lazy inode-table initialization outside
group zero. GPT and ext4 identifiers require a CPU with RDRAND. The tool does
not erase user data blocks or perform general-purpose filesystem repair.
[Command ABI](SYSCALLS.md#native-disk-administration-49-m29a)

## Kernel ownership and limits

The USB-root takeover owns PCI configuration on the BSP. It disables and
drains the known firmware bus masters before enabling VT-d and restores
bridge forwarding on NVMe paths after the units are active. Both xHCI and
NVMe obtain directional, coherent mappings from the same DMA platform.
Each segment-zero remapping unit has one root and context table hierarchy.
Each requester has its own hardware domain ID, private second-stage
tables and backing. The backend supports firmware endpoint and bridge
scopes and segment fallbacks. It refuses reserved-memory regions that
cover an intended requester because identity-mapping those regions needs
a separate policy. The ThinkPad takeover retains its captured board and
firmware checks. Firmware-active remapping, ATS, interrupt remapping,
segments beyond PCI segment zero and runtime device attachment are
outside the current path.

Queue memory is funded before hardware publication. Publication uses
table cache maintenance and context and IOTLB invalidation. An allocation
or validation failure before publication releases unpublished backing.
An NVMe completion timeout or invalid completion disables bus mastering and
revokes the requester context without waiting for the failed device to reset.
The hardware can complete an outstanding transaction late, so that path
retains the backing. Orderly controller retirement also stops or resets the
device before revoking its requester context and invalidating the caches. The backend only releases frames when controller
quiescence and IOMMU read/write drains were confirmed. Other units and
requester contexts remain active. Unit tables and uncertain backing stay
owned until reboot.

Each NVMe controller provides one active namespace with 512-byte logical
blocks. The Samsung reports FLBAS bit 4 even though the selected format
defines zero metadata bytes. The driver accepts either placement value
for a metadata-free format and checks the actual LBA format before
publishing the disk. [NVMe Base Specification 1.4c](https://www.nvmexpress.org/wp-content/uploads/NVM-Express-1_4c-2021.06.28-Ratified.pdf)

CAP determines the queue depth limit, doorbell stride, required
minimum page size and enable/reset timeout. The controller uses one
page-backed admin queue pair and one I/O queue pair with at most one
outstanding command. Submission uses 4 KiB private, direction-specific
bounce pages and the selected namespace ID for Read, Write and Flush.
The kernel verifies completion phase, command ID, submission queue ID,
head and status. Boot polls with a deadline. At runtime a per-controller
sleeping lock serializes commands and the caller parks between polls.
No interrupt-delivery path or hotplug is implemented for NVMe. Both target
controllers are expected to work in this mode, subject to physical validation.

The shared kernel registry publishes block objects through devfs. Boot mounts
pin the relevant partition identities, and dynamic mounts use the same
per-disk gate as preparation. Whole-disk operations refuse any mounted child.
On a partition-map change, old memberships are retired together. The verified
replacement set is funded before it is published together. A retained handle
keeps its old identity and fails with ESTALE after retirement. Format keeps
the partition geometry and advances the confirmation revision. Userspace
requests checked controls through its open handle.
Mounted partitions go through existing ext4 volume,
checkpoint and namespace ownership. Namespace topology serializes new lookup
against final detach. Open locations and nested mounts pin the attachment
and make unmount busy. The final checkpoint flushes the volume before
detach. A stop published under that checkpoint prevents the retiring orphan
worker from submitting further writes. The worker owns its instance until
it exits. Command confirmation uses a retained directory handle to reject
a changed target. Power preflight closes disk administration before acquiring
any volume checkpoint, then holds the checkpoints through process
retirement. After flushing, the firmware path completes NVMe shutdown,
retires native DMA mappings and runs the existing ThinkPad S5 preparation.

## Physical qualification

1. On the designated ThinkPad P16 Gen 2, use Linux to inventory the drives
   and record the approved scratch partition on each NVMe drive. Record
   the model, serial, PARTUUID and LBA range for each selection. Use
   `lsblk -o PATH,MODEL,SERIAL,PARTUUID,FSTYPE,SIZE,MOUNTPOINTS` and, if
   needed, `sudo sgdisk --print DEVICE` to read the partition bounds. The
   captured layout includes LUKS on both drives. Confirm any shared Btrfs
   membership and preserve existing volumes. Existing compatible ext4
   test partitions can be used as-is.
2. Record the tested commit and source image SHA-256. Use the corrected
   qualified image from the handoff. On Linux, unmount the partitions of
   the approved disposable USB stick and run
   `just flash-image /dev/disk/by-id/USB-STICK IMAGE` with the actual whole-USB
   device path and image path. Compare the prompt's hash with
   `sha256sum IMAGE` and save the successful flash readback result. Boot
   through the ThinkPad UEFI USB menu and capture the Milestone 29a splash.
3. In Gultall, capture `dmesg`, `disk list` and
   `cat /etc/version.jsonc`. Preserve both NVMe CAP lines with the raw CAP,
   queue limit and minimum page size. Look for `NVMe 060000: CAP=` and
   `NVMe 070000: CAP=`, which correspond to PCI 06:00.0 and 07:00.0.
   Gultall reads the controller registers at boot. This capture requires
   only `dmesg` in Gultall and can be done without writing to any volume.
   Record the USB xHCI/VT-d readiness
   and the mount ownership for `/` and `/data`. Match each approved
   PARTUUID to its Gultall partition node through model, serial and LBA
   range. Preview and cancel disk preparation on disposable media and
   verify the GPT and known contents. Confirm whole-disk editing or
   formatting only on media expressly approved for that operation.
4. Mount the two chosen partitions concurrently with
   `disk mount HYNIX_PARTITION /mnt/hynix` and
   `disk mount SAMSUNG_PARTITION /mnt/samsung`, substituting the verified
   `/dev/…` nodes. Capture `disk list`, then run the following commands
   with a filename and tokens unique to this run.

   ```sh
   write /mnt/hynix/m29a-reboot hynix-reboot
   write /mnt/samsung/m29a-reboot samsung-reboot
   write /data/m29a-reboot usb-reboot
   cat /mnt/hynix/m29a-reboot
   cat /mnt/samsung/m29a-reboot
   cat /data/m29a-reboot
   reboot
   ```

5. Boot the same USB again and match and remount the original partitions.
   Capture `disk list` and read all three files back with `cat`. Read
   `/etc/version.jsonc` again to exercise USB system-root reads. Repeat
   the three writes and immediate reads with separate filenames and
   tokens for the shutdown phase. Run `shutdown` and observe actual
   power-off. Power the machine on, boot the same USB, remount the same
   volumes, and capture the six readbacks and any preservation checks.
6. Return the image fingerprint, device and volume identity mapping,
   photos or logs of both CAP reports and all three boot sessions, and
   the observed reboot and power-off outcomes to the reviewer. Include
   any failure, timeout, DMA fault or incomplete shutdown.

[ThinkPad inventory and evidence](THINKPAD-HARDWARE.md#m29a-m30-and-m61-nvme-and-installation)
