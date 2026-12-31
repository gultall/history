Use format -T FILESYSTEM PARTITION with ext4, fat32 or exfat to create
a filesystem on an eligible unmounted GPT partition regardless of its type.
EFI System Partitions on disks backing the running installation are protected.
The command shows the
selected device identity and the inclusive block range before asking for
confirmation. Enter selects No by default. Y or the Yes selector confirms,
and N or Escape cancels. A write can destroy access to existing data in
that partition. If preparation fails after writing begins, inspect the
target before retrying.

Use `-L LABEL` or `--label LABEL` to set the filesystem volume label.
The command validates and shows the label before confirmation. ext4 accepts
up to 16 UTF-8 bytes, FAT32 up to 11 bytes in CP437, and exFAT up to 11
UTF-16 code units. Quote labels with spaces. For best FAT32 compatibility
with other operating systems, use uppercase letters.

The ext4 formatter creates a shared sticky `.trash` directory at the volume
root for private per-account Trash storage. FAT32 and exFAT create empty
volumes with their standard allocation metadata.
