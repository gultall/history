# M25a disk-backed boot and system layout

## Image and boot handoff

`just build-system` packages one raw disk image at `build/gultall-system.img`.
The MBR has a FAT32 EFI System Partition and a 4 KiB-block ext4 system
partition. UEFI starts Limine from the ESP, and Limine loads the kernel ELF
and passes `system-disk=00:07.0` in the kernel arguments. On QEMU, `just
run-system` attaches that image as the boot device at the selected virtio-blk
function. Writes go to the image. The system build reuses the existing
kernel version handoff and packages the same version configuration bytes
in `/etc/version.jsonc`. On Linux, `just flash-image /dev/sdX build/gultall-system.img`
writes the same prepared artifact to a confirmed whole USB disk and verifies
the full image by readback. Use the saved image path if it differs from the
build output and compare the displayed SHA-256 to the QEMU qualification digest.
M25a demonstrates disk-root operation on QEMU. Native ThinkPad USB storage
and persistence are M27 work.

The selected PCI function's activation outcome is retained, so either worker
may run first. A scheduled boot continuation waits for the block driver and
validates both MBR entries, their bounds, and disjointness. The ext4 volume
owns a checked partition span of the boot-lifetime device. All volume
reads and writes remain inside the second partition. The continuation
recovers ext4 and builds the root namespace privately. The packaged
`/devices` and `/tmp` directories receive devfs and ramfs, respectively.
On an earlier system volume with no `/tmp`, boot creates the mount point
through the existing ext4 journal. The contents of `/tmp` are lost on reboot.
`/mount` stays an ordinary directory on the ext4 root. Namespace publication
precedes device registration, orphan-worker publication, and construction of
the first userspace task.
The ordinary VFS ELF loader opens `/boot/init` from the ext4 root. The
dedicated boot entry fails with a boot diagnostic when the selected device,
root, or init is unavailable. An explicit `system-disk` setting must supply
one valid PCI address and cannot be combined with another disk selector.
Malformed, repeated, or conflicting system settings stop early boot with
a fatal diagnostic before either root is initialized.

Init uses the existing `/etc/init` service format. The system image includes
the compositor and text shell service definitions. Terminal launches
`/bin/shell`, and commands and applications use the existing `/bin`
layout. The Editor saves through the native VFS. The separate ramfs image
made by `just build` continues to support the earlier boot, optional data
mounts, and qualification profiles, including its secondary ramfs at `/mount`.

## Writable 512-byte media

The 512-byte system profile reserves the two ext4 boot-area sectors for a
checksummed superblock backup. Under the exclusive volume checkpoint gate,
setting the recovery flag saves the current primary and flushes the backup
before writing the primary sectors. The journal flush makes that flag and
the complete log stable before the journal start is published. If the
published transaction checkpoints ext4 block zero, it saves the journal's
new superblock as the backup before writing the new primary. Either
backup can then protect the final flag clear because it differs from the
clean primary by at most the flag and checksum. The backup is invalidated
after the primary and journal state are durable. A mount invalidates any
remaining backup after recovery.

A valid primary takes precedence over a backup even if a crash interrupted
the backup write or invalidation. An invalid primary requires a checksummed
backup with matching immutable fields and exactly one matching sector.
After confirming the journal bootstrap and validating its superblock,
mount restores the saved primary while retaining the durable backup. A second
interruption during this repair leaves either the same recoverable split
or a complete primary. JBD2 then decides the outcome. A torn recovery flag
before journal publication leaves the old filesystem. A torn primary
checkpoint with a published transaction replays the committed log. A torn
clear of the recovery flag leaves the completed checkpoint. Recovery
validates the journal before applying any home updates.

The QEMU crash model assumes stable writes after flush and a cut leaving
whole 512-byte sectors from before or after a write. Virtio logical size
by itself supplies no physical power-loss guarantee. JBD2 start, sequence,
and checksum change within one sector. The checked group descriptors and
journal inode used for bootstrap are sector-aligned and individually fit
within a sector. Unpublished journal payload writes are ignored, and
published payloads are checksum-validated before replay. The ext4 boot
area is reserved for Gultall in this profile. Use e2fsprogs for offline
inspection and consistency checks on clean volumes.

All disk work may sleep. The volume gate excludes readers during
checkpoint. Mount recovery has exclusive ownership before userspace
publication. Allocation and I/O failures during preparation report a
boot failure without publishing an incomplete namespace. Existing
checkpoint failure and completed-prefix policies apply to writable
root operations. Neither the syscall contract nor the C and Rust wrappers
change. The root uses the same native opens, reads, writes, enumeration,
and namespace operations as the accepted ext4 data mount.
