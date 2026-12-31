Renames a file, directory or symbolic link on a writable filesystem supporting
native rename. When DESTINATION names a directory, move SOURCE into it under
its original basename. A compatible target can be replaced atomically.
The destination directory requires search and the rights for the selected
rename or copy. Directory metadata and enumeration are unnecessary.
Across mounts, mv copies a regular file to a new or existing regular file
and then removes the source. A persistent ext4 quarantine mark is preserved on
the destination; if it cannot be preserved, mv reports failure before
publishing an unmarked copy and retains the source. A failed copy leaves the
source in place and may leave a partial destination. If removing the source
fails, mv reports the error and retains the completed copy. This sequence is
non-atomic.
Cross-mount moves of directories and symbolic links report EXDEV. A bare
source link on the same mount is moved as a link.
On journaled ext4, a trailing slash on SOURCE requires the entry itself to
be a directory. Virtio-fs reports EOPNOTSUPP for that spelling. A trailing
slash on DESTINATION requires an existing directory.

Returns 0 on success, 1 on operation failure and 2 on invalid invocation.
