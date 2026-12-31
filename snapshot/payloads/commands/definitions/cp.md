Copy SOURCE to DESTINATION. An existing destination directory receives the source basename. Regular files replace existing file contents. Copying a file onto itself fails before truncation.

Use `cp -r source destination` to copy a directory, including hidden files and empty subdirectories. `-R` and `--recursive` are equivalent. Without a recursive option a directory is omitted with an error. If destination does not exist, it becomes the copy. If it already exists as a directory, the copy goes into destination/source. Existing directories merge and unrelated files remain. Copying a directory into itself or a descendant is rejected.

Recursive copies reproduce symbolic links where supported. A link needs an unused destination name. A marked symbolic link is rejected because link creation cannot preserve its mark atomically. Recursive copies refuse to follow links encountered inside the destination tree. Unsupported entries and other errors stop the copy. Earlier work and partial file contents may remain.

Persistent ext4 quarantine marks on files and directories are preserved. A marked file or directory cannot be copied onto a filesystem that cannot store its mark.

Copying a regular file into a directory requires search and permission to create or write the selected child. Recursive copying additionally needs source enumeration and metadata access for directory identity checks.

Returns status 0 on success, 1 on operation or output failure, and 2 on invalid invocation.
