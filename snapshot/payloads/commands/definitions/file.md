Classifies each operand by its filesystem type or the signatures in its
contents. For example, it identifies ELF, PNG, archive and text files.
Use `-` to classify the prefix read from standard input.

ELF program and section header inspection requires a regular file on a
mapping-capable filesystem. When mapping fails, the command reports the
operand and the error, skips its ELF tables, and continues with any later
operands. A subsequent storage failure during mapped access can terminate the
process. Files edited while they are being inspected can yield inconsistent
results.

With `-h` or no link option, a symbolic link is reported by type. The
Gultall port does not print link targets or probe device contents.

Exit status is 0 on success, 1 for an operand or output error, and 2 for an
invalid invocation.

Adapted from Toybox 0.8.12 by the Toybox contributors, including the Android
Open Source Project and Rob Landley. See
`/usr/share/licenses/toybox/LICENSE` for licensing.
