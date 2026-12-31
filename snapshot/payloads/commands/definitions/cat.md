## Behavior

With no file operands, or for an operand of `-`, read standard input.
When standard input is a console, display available input before waiting
for more. Ctrl+D ends console input.
Print file contents. Operands follow the generated synopsis. Use -- before a leading dash in an operand. Filesystem errors are reported and return failure.

Readable device streams use their own cursor. For example, `cat /dev/klog` prints the kernel records available at open and exits at the end of that snapshot.

Returns status 0 on success, 1 on operation or output failure, and 2 on invalid invocation.

[Tip: use `--` before a filename beginning with a dash.]{.tip}
