**Usage**

`awk [-F separator | --csv] [-v name=value]... [-f program-file | program] [file ...]`

Run a sequence of pattern and action rules over records from files or
standard input. An omitted pattern selects every record. An omitted action
prints the current record. `BEGIN` and `END` run before and after input.
Use `-f` to read program text from a file and `-v` to assign a variable
before `BEGIN`. With `--csv`, input uses comma-separated fields with
support for quotes, doubled quotes, and newlines within quoted fields.

- `$0` is the current record. `$1` and following values are its fields.
  `FS` is the input field separator, also set by `-F`. `NF` is the
  field count. `NR` counts all input records and `FNR` counts records
  in the current file. `FILENAME` names that file.
- A rule may select records by a comparison, an extended regular
  expression, or a pair of patterns forming a range. Actions can use
  conditions, loops, associative arrays, and user-defined functions.
- `print` separates values with `OFS` and finishes with `ORS`.
  `printf` uses an explicit format. Redirect with `>` or `>>`,
  read records using `getline`, and use `close(name)` to finish a file
  or command pipe. Command pipes and `system()` use the Gultall shell.
- Built-ins include `length`, `substr`, `split`, `match`, `sub`,
  `gsub`, `sprintf`, and the usual mathematical functions.

For example, `awk -F : '{print $1}' file` prints the first colon-separated
field of every record. `awk '{total += $2} END {print total}' file`
totals the second field. This implementation is based on One True Awk.
