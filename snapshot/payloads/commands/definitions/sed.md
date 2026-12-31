**Usage**

`sed [-nE] [-e script]... [-f script-file]... [script] [file ...]`

Apply editing commands to text read from the files or standard input. Use
`-n` to suppress printing at the end of each cycle. `-E` and `-r` select
extended regular expressions. `-e` adds script text and `-f` reads script
text from a file. Without either option, the first operand is the script.

An address can be a line number, `$` for the last input line, or a regular
expression delimited by slashes. Two addresses separated by a comma
select a range. A trailing `!` inverts the selection. Commands without an
address apply to every line. Separate commands with newlines or semicolons
and use braces to apply several commands to the same selection.

- `s/pattern/replacement/` substitutes the first match. The suffix `g`
  substitutes all matches, a number selects one match, and `p` prints on
  substitution. In the replacement, `&` inserts the whole match and
  `\1` through `\9` insert captured groups.
- `p` prints the pattern space, `P` prints its first line, and `=` prints
  the input line number. `d` deletes the pattern space and starts the next
  cycle, and `D` deletes its first line. `q` stops reading input.
- `a`, `i`, and `c` append, insert, and replace text. `y/set1/set2/`
  transliterates characters. `r file` reads a file into the output and
  `w file` writes the pattern space to a named file.
- `h` and `H` replace or append to the hold space. `g` and `G` copy it
  back or append it, and `x` exchanges the spaces. `n` reads the next line
  into the pattern space and `N` appends the line.
- `:label` defines a label, `b` branches, and `t` branches after a
  successful substitution. `l` prints with nonprinting characters escaped.

For example, `sed -n '2,5p' file` displays lines two through five.
Input must be text without embedded NUL. The port writes a newline after
printed lines and does not provide an in-place editing option.
