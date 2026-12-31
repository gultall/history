# SHELL-006 — Append standard output with `>>`

**Resolved during independent M46d review at c5665318.** The KVM
Terminal qualification in tools/qualify_shell_append.py passed on
ramfs and native ext4. Checked the shell manual and interactive help.
The native build also appended source lines and rebuilt an edited
lexer specification. Evidence is in build/r46d/append, compiler and tools.

## Original report

During M45a ThinkPad tracing, the following command failed with
`expected a redirection operand at byte 62`.

```sh
shell /etc/trace > /tmp/base && sleep 120 && shell /etc/trace >> /tmp/base
```

Commit `ad5650bb` added stdout append and [guest checks](../../tools/qualify_shell_append.py).

Before that change, the [parser](../../payloads/shell/language.rs) treated the second `>` as
another operator. The [pipeline](../../payloads/shell/pipeline.rs) supported
append for stderr via `2>>` only. Using `>` again would truncate the first
sample. Separate files preserve both samples, so M45a can proceed.

## Closure criteria

- Recognize unquoted `>>` in interactive commands and scripts, with or
  without whitespace before the filename. Preserve quoted and escaped
  literals. Require one nonempty target after expansion.
- Route stdout through the existing append-open path. Create missing files
  and preserve prior bytes on existing files. Keep stderr independent.
  Report open failures with a failing status and skip the affected command.
- Verify exact bytes in the guest on ramfs and native ext4 after repeated
  appends, including a quoted path with spaces. Cover missing operands,
  denied writes, conditional execution, truncation with `>`, and simultaneous
  `>>` and `2>>` to distinct files. Update the shell manual and examples.
