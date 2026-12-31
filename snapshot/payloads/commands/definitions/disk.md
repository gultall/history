disk list shows assembled block devices, their partitions, and detected bare volumes.
Numbered device names are specific to this boot. A USB name can be reused
when a drive is replaced on the same port. If a repeatable NVMe alias is
available, list prints the alias beside its device.

disk edit DEVICE opens a full-screen table of partitions and free space.
Use Up or Down to select a row, Page Up or Page Down to move by a screen,
and Left or Right to see wide fields. L redraws after a window resize.

On a free row, N accepts a size such as 24 MB, 0.04 GB or 65536 LBA.
A bare integer is an exact block count. New MB and GB sizes round up to
a logical block, then to the next 1 MiB boundary when it fits in the
selected region. This keeps successive aligned partitions adjacent.
The header shows disk capacity, and the selected row shows capacity or
usable free space. F fills the selected free region from its first 1 MiB
aligned start to its last LBA.

On a partition, D deletes the entry and R accepts a signed size change
such as +500 MB or -2048 LBA. Growth needs adjacent free space. Shrink
returns trailing blocks to free space. The start LBA stays fixed. The
editor changes GPT metadata only. It does not resize, relocate or check
a filesystem, and truncating a partition can make its data inaccessible.

T changes the type to linux, esp, swap, basic or a custom GPT type GUID.
M changes the name. I changes the PARTUUID to a supplied GUID or generates
one when you enter new. A new PARTUUID can break boot or mount references.
B (Start blank) stages an empty GPT and does not erase partition data.

If field input is too long, use Backspace to correct it or Escape to leave
the field. U undoes the latest edit. W reviews the final layout in the same
table, including unchanged partitions and the previous ranges of changed
or deleted entries.
Enter defaults to No and returns to editing. Y writes, and Q quits
without writing. A disk with any mounted partition is protected. After
writing the table, use format -T with ext4, fat32 or exfat on the
partition device to create a filesystem.

After a successful write the partition devices are refreshed automatically.
If the table was written but nodes are unavailable, use disk rescan DEVICE
on the unmounted disk to revalidate its table. An interrupted write can leave
incomplete metadata.

disk mount PARTITION DIRECTORY mounts a supported filesystem. For ext4, use an
existing native directory or a new directory under a writable native parent.
The command asks before covering a nonempty directory. Its contents become
visible again after unmounting. Existing open handles continue to refer to
their original files. Boot mounts, /bin and /mnt/host are protected.

For FAT32 or exFAT on hot-plugged USB media, use a new directory
directly beneath /mnt in the signed-in session. FAT mounts use a confined
filesystem process and apply mount-wide access within the session.

disk unmount PARTITION flushes and detaches the volume. Leave its
directories, close any open files and unmount any volumes it contains
before retrying a busy unmount. Gultall removes an empty mount point it
created in RAM for a hot-plugged USB volume. Other mount points remain
as ordinary directories. Mounted partitions are protected from formatting.

In a signed-in session, `mount` and `unmount` run `disk mount` and
`disk unmount` with the same arguments and exit status. `umount` is a
link to `unmount`.

Use disk mount --read-only PARTITION DIRECTORY to inspect a volume
without writes. An ext4 volume that needs journal replay requires a
writable mount. The --read-write option selects the same writable mode
as an unqualified disk mount. At the protected installed recovery shell,
run disk mount directly in the foreground and use disk unmount when
finished. Ext4 continues to enforce the volume's ACLs.

Use disk mount-ramfs DIRECTORY to attach an independent RAM filesystem
over an existing empty native directory you may modify. Use
disk unmount-ramfs DIRECTORY to detach it. Unmount discards the filesystem's
contents and exposes the original empty directory. Leave its directories,
close its open files and detach nested mounts before unmounting.
