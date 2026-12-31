**Usage**

`patch [-CR] [-p count] [-i patchfile] [target]`

Read a unified diff from standard input or the file selected by -i. A single-file diff can name its destination explicitly. Otherwise the old header path, or the new header path for file creation, is used inside the current directory. -p strips leading path components. -R reverses the changes and -C checks context without writing.

Hunks must match the given line numbers and their complete context. A header of /dev/null denotes creation or removal. Existing files must be regular files. Each changed file is staged alongside its destination and published with a conditional native ext4 rename that preserves the destination ACL. Earlier files in a multi-file diff may already be updated if a later diff fails. Coordinate with other writers editing the same file.

For example, after `diff -u old new >change.patch`, apply the differences using `patch -i change.patch copy`.
