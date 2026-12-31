# M45a removable-media policy

The `mountd` daemon reads `/etc/mountd.jsonc` and applies
administrator overrides from `/data/etc/mountd.jsonc`. It reads the
machine settings when it starts at desktop readiness for each signed-in
session. The configuration has version 1 and an `automount` value of
`"read-write"` (the shipped default), `"read-only"`, or `"off"`.
For example, the administrator can disable automatic mounts with
`{"version": 1, "automount": "off"}`. Sign out and back in to apply a change.

Inserting media before sign-in or in recovery publishes the disk and any
discovered volumes in `/dev`. Discovery supports verified GPT, 512-byte
sector MBRs with primary and extended logical partitions, and bare ext4,
FAT32 or exFAT volumes. A bare volume appears at `usbNp1` and spans the
attachment. MBR and bare-volume discovery leaves the partition layout
alone. The disk editor writes GPT layouts. The daemon watches `/dev` from
the active local session and chooses which volumes to mount, the mount mode,
and the mount point. For example, an ext4 partition published as `/dev/usb2p1` is
automatically mounted at `/mnt/usb2p1`. Native ext4 retains its on-disk ACLs.
A successful explicit unmount removes the auto-created mount point and the
daemon tries it again only after a new attachment.

The kernel publishes attachment identities, verifies mount authority,
enforces access checks, and handles device loss. Upon session retirement it
revokes access, then flushes and detaches the session's mounts once open
references drain. After surprise removal, new lookups lose the old mount
and existing references return I/O errors.

In the protected recovery shell, use
`disk mount --read-only /dev/usb2p1 /mnt/recovery` for inspection or
`disk mount --read-write /dev/usb2p1 /mnt/recovery` to write. Both commands remain
available when the machine configuration volume cannot be mounted. Run
`disk unmount /dev/usb2p1` before unplugging.

FAT32 and exFAT volumes use one confined `fat-volume` process per mount.
The process has no filesystem namespace and can read and write only its
assigned partition, subject to the mount mode. The kernel reuses the
data-only FUSE request protocol and enforces login scope. FAT uses UTF-8
long names that fit the native 255-byte component limit, short names in
code page 437, and UTC modification timestamps. FAT32 and exFAT use
mount-wide access and the FAT read-only attribute on files. The worker
selects EOF and completes each append batch in one request. Rename can
replace a compatible file or empty directory. The worker temporarily moves
the destination aside and attempts to restore it if moving the source fails.
If media fails during replacement, the on-disk `GULTALL-RENAME-*.BAK` entry
can hold the old destination for recovery.

The xHCI controller addresses a newly connected device and reads its
configuration. USB class dispatch then selects and configures the driver
and hands it the configured slot. M45a binds Bulk-Only Storage interfaces.
Unclaimed devices release their slots.

Build with `GULTALL_M45A_FS_TESTS=1` and use
`tools/qualify_m45a_followup.py` for simulated worker exit, rename rollback,
partition authority, and unplug during write in QEMU.
