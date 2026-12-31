## Behavior

With no operands, list the working directory. A file operand prints its
path. Directory operands list entries in filesystem order, including
`.` and `..`. Directory names end in `/`. With multiple operands each
directory listing starts with its path.

Use `ls -l` for the file type, permission bits, size in bytes, local
modification time and name. The leading character is `-` for a file,
`d` for a directory, `c` for a device or `l` for a symbolic link.
A link includes its target after `->`. A trailing slash follows a link
to a directory. A dash in the time column means the time is unavailable.

The first and last permission triplets show native owner and world
read, write and execute bits. The middle triplet stays `---` because
Gultall has no Unix group bits. Use `acl get PATH` for the owner,
named users and tag rules. Long listings require metadata access.

## Color

On ANSI consoles, the shipped palette distinguishes directories, device
nodes, symbolic links, and files marked executable. Other regular files use
the normal text color. The default executable color is bright green.
A file can have an executable marker or owner or world execute rights
visible through its metadata. Color alone does not guarantee execution.
Directory suffixes and listing order still apply. Control bytes in names
are shown as hexadecimal escapes.

Each invocation reads `/etc/ls.jsonc`, then `/data/etc/ls.jsonc`, then
`$HOME/etc/ls.jsonc`. Set `"color": false` to disable color. Personal
settings can override `color` and individual entries in `colors`.
The palette keys are `file`, `directory`, `device`, `symlink`, and `executable`.
Choose `default`, a basic ANSI color such as `red` or `blue`, or a
`bright-` variant. Invalid settings fall back to plain output.

Returns status 0 on success, 1 on operation or output failure, and 2 on invalid invocation.

[Tip: use `ls /bin` to discover installed utilities.]{.tip}
