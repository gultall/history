Use `find ROOT [-name PATTERN] [-type f|d]`. The type filter accepts
`f` for regular files or `d` for directories. Supply the filters in either
order. The root is tested too. Quote the pattern for the shell.

Patterns match the entire basename, case-sensitively by byte. `*` matches
any number of bytes, `?` matches one, and brackets match sets or ranges, with
`!` for negation. Backslash quotes the next pattern byte. Leading dots match
normally. Paths are printed one per line. Traversal skips symbolic link
targets and continues through accessible siblings after a path error.
A trailing slash on ROOT requires the final entry itself to be a directory.

Returns 0 for a completed search, 1 on an operation or output error and 2
on invalid invocation.
