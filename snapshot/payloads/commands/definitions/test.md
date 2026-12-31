With no operands, the result is false. With one string, the result is
true if the string is nonempty. Use `-n STRING` for nonempty and
`-z STRING` for empty. Compare strings byte for byte with
`LEFT = RIGHT` and `LEFT != RIGHT`. Quote expansions to keep a spaced or
empty operand intact.

Use `-eq`, `-ne`, `-lt`, `-le`, `-gt` or `-ge` between signed 64-bit
decimal integers. An optional leading plus or minus sign is accepted.

File predicates take one path. Use `-e` for existence, `-f` for a regular
file, `-d` for a directory, `-s` for a nonempty regular file, and `-L`
for a symbolic link. All except `-L` follow the final symbolic link.
Use `-r`, `-w` and `-x` to check read, write and execute or search
access for the effective account. An empty or missing path is false.
Access denial is false for the three access predicates. Other lookup or
metadata failures are errors.

Prefix a predicate with `!` to invert true and false. For instance,
`test ! -f "$1"` checks for the absence of a regular file.
Use shell `&&` and `||` to combine invocations.

The exit status is 0 for true, 1 for false, or 2 for malformed operands,
out-of-range integers or a filesystem error. Errors include a diagnostic
on standard error.
