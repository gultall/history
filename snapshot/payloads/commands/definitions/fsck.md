Check the explicitly selected unmounted Linux GPT partition. Inspection never writes to it. A successful check verifies the native ext4 metadata and reports that the volume is safe to mount. Pending recovery and damage return a failure status.

Repair asks for confirmation and defaults to No. The supported repair is native journal and orphan recovery after an interrupted write. A second audit reports remaining damage. Check again after a failed repair before mounting.

Recoverable scans allocated regular inodes for readable contents even when a directory is damaged. An inode number is the recovery identity when filenames or parent directories are unavailable. Recover creates a new file on another writable native ext4 volume and preserves sparse holes. A failed recovery may leave a partial destination. Regular file contents have no on-disk checksums. Compare recovered bytes with a trusted copy when available.
