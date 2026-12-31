Print filesystem metadata. Operands follow the generated synopsis. Use -- before a leading dash in an operand. Filesystem errors are reported and return failure.

Regular files with an advisory executable marker are shown as `file executable`.
The loader checks the file contents when starting a program.

Returns status 0 on success, 1 on operation or output failure, and 2 on invalid invocation.
