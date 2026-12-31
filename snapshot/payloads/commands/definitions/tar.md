**Usage**

`tar -c|-x|-t [-f archive] [-C directory] [file ...]`

Use -c to store relative files and directories, -t to list members, or -x to extract. Use -f to name the archive, or use standard output for creation and standard input for reading. -C changes the directory for the archived or extracted files. Short options may be bundled with or without a leading hyphen. A named archive must be new when using -c.

Extraction requires new file and directory names below the extraction directory. The archive may contain regular files and directories. Link and special-file members are rejected during extraction. Absolute paths, parent references, and invalid checksums are rejected. New objects inherit native ACLs. Ownership, mode and timestamp fields are not restored. Complete entries may remain after a later error.

To create a compressed archive, use `tar -c project | gzip >project.tar.gz`. To unpack, use `gunzip -c project.tar.gz | tar -x -C destination`.
