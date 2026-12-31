Queries, sets, or clears the persistent ext4 `security.quarantine` mark on
files and directories.

`quarantine list PATH...` reports each operand as `marked`, `unmarked`, or
`unsupported`, and writes lookup, permission, or I/O errors to stderr.

`quarantine on PATH...` and `quarantine off PATH...` require the same
inode security-metadata mutation authority as `acl`. Repeated authorized
sets and clears succeed. A directory mark applies only to that directory;
its contents remain browsable, and reading a marked file as data remains
permitted. Kernel spawn denies execution of marked executables, scripts,
and script interpreters.

Returns status 0 on success, 1 on operation or output failure, and 2 on
invalid invocation.
