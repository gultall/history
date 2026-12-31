Use `ln -s [--] TARGET LINK`. The link stores TARGET as supplied. An absolute
target starts at the filesystem root. A relative target starts in the
directory containing LINK. The target may be absent when the link is created.

LINK is the new name and must be absent. Use `--` before a target beginning
with a dash. Use `rm LINK` to remove the link while keeping its target.

Returns status 0 on success, 1 on operation or output failure, and 2 on
invalid invocation.
