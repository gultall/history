Use `grep [-F] [-i] PATTERN [PATH...]` to search each line for a fixed string.
Matching is case-sensitive by default; pass `-i` for case-insensitive ASCII
matching, preserving the original lines in output. `-F` is accepted for
compatibility. An empty pattern matches every line. The final unterminated line
is searched too. Use `--` before a pattern starting with a dash.

Use `-r` to descend directories without following symbolic links, and `-l`
to print each matching file once and stop reading it at its first match.
Without `-l`, matching lines are printed. Paths prefix lines when searching
recursively or given multiple operands. An explicitly named file symlink is
accepted in nonrecursive mode. Search continues after errors in individual
paths wherever possible.
In recursive mode a trailing slash requires the final entry itself to be a
directory.

Returns 0 if any file matches, 1 if no file matches, and 2 on invocation,
operation or output error, even if another file matches.

With no path operands, or for a nonrecursive operand of `-`, read standard input. Recursive search requires a path.
