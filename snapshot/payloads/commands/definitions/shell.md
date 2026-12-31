With no operands, **shell** opens an interactive session on its assigned console. Type **help** for builtins, job control, and editing keys.

On an interactive console, `shell --run DIRECTORY PROGRAM [ARG ...]`
runs one foreground program before the first prompt. It changes to DIRECTORY
and passes the remaining words literally. A failed directory change skips
the program. The prompt remains available after errors.

Up and Down navigate command history. Ctrl+R searches backward as you type. Press Ctrl+R again for an older match, Enter to accept the match for editing, or Escape to restore the previous edit. Ctrl+Left and Ctrl+Right move by word. Home and End move to the start and end of the edit.

An open quote, trailing backslash, or unfinished pipeline or conditional list gives a `> ` continuation prompt. Enter submits the complete command. Escape or Ctrl+C cancels the edit. Ctrl+C at the primary prompt also clears a draft. Interactive history follows the startup home directory and remains available in memory when user storage is unavailable.

The interactive shell joins backslash-newline pairs outside single quotes before parsing. An interactive **alias** definition also joins these pairs within its command body before saving it.

In an interactive session, Ctrl+C interrupts the foreground job and Ctrl+Z stops it. A pipeline is one job. **jobs** shows running, stopped, and completed jobs. **fg** resumes a job with console input and waits for its next stop or exit. **bg** resumes a stopped job while the shell retains console input. Both take an optional `%job` number. Without a number, **fg** selects the latest job and **bg** selects the latest stopped job. **wait** reports 148 for a stopped job and leaves that job available to resume. A completed pipeline reports the last stage's status.

With a script path, the shell runs one command list per line. Use **&&** after a successful command and the double-pipe operator after a failed command. Both operators have equal precedence and associate left to right. A pipeline binds before either operator and takes the last stage's status.

Use `shell -c COMMAND [NAME [ARG ...]]` to evaluate a command string with
the same line rules as a script. `NAME`, when provided, becomes `$0` and
remaining arguments supply `$1` onward. The commands inherit the input,
output and diagnostic streams supplied to the shell.

`$0` is the supplied script path. `$1` through `$9` and `${10}` onward select arguments, and `$#` is the argument count. Forward arguments with `"$@"` to preserve spaces and empty arguments.

The script returns the last command's status or the value supplied to **exit**. An empty script returns zero. Script syntax errors report the path and line and return 2. File and read failures return 1.

Scripts accept LF or CRLF lines and unquoted **#** comments at the start of a word. Commands and quotes must fit on one physical line. Background jobs are available in the interactive shell.

Put `#!/bin/shell` on the first line to run a script as `./SCRIPT` or by name from PATH. Use that directive without an interpreter option for the Gultall shell. The script receives the same positional parameters in either launch form.

Unquoted **`*`**, **`?`**, and bracket patterns expand to existing pathnames in byte order. Brackets accept lists, ranges such as `[a-z]`, and negation such as `[!a-z]`. Each pathname is one argument, even if it contains spaces. A component must start with a literal dot to match a hidden entry. Patterns do not generate the special entries `.` and `..`. An unmatched pattern keeps its original spelling. Quotes and backslash protect pattern characters.

Use `$(COMMAND)` to capture stdout from a command or pipeline. The shell removes trailing newlines. In double quotes the result is one argument, including an empty result. Unquoted output splits on space, tab, and newline and can expand pathname patterns. Diagnostics still use the inherited stderr. The substitution runs with its own shell state and EOF on stdin. A failing substitution prevents its containing command from running and supplies its status. Ctrl+Z stops an interactive substitution as a job and discards the containing command.

Use `> FILE` to replace a command's standard output file and `>> FILE` to append to it. For example, `echo complete >> "build log"` adds a line while preserving previous output. Use `2> FILE` to replace the diagnostic output file and `2>> FILE` to append to it. The digit must be adjacent to the operator. Standard output and diagnostics can go to different files in the same command. Append creates a missing file and is supported on ramfs and native ext4. Redirections apply to external commands and require exactly one nonempty pathname per operand.

**shift [N]** discards the first N positional arguments and renumbers the
remaining arguments. N defaults to 1 and must be a nonnegative decimal
count no larger than `$#`. A successful shift returns 0. An invalid
shift reports an error, returns 2, and preserves all arguments.
`$0` keeps its original value. `"$@"` forwards the remaining arguments
individually, including empty arguments and arguments containing spaces.

In a script file or a multiline `shell -c` string, use a conditional like
this:

```sh
if test -d "$1"; then
    cd "$1" && shift && stage "$@"
else
    exit 1
fi
```

The condition can be a command, pipeline or `&&`/`||` list on the same
line as `if`. Write `then` on its own line or append `; then` to the
condition. Write optional `else` and required `fi` on their own lines.
Each branch contains at least one command. Conditionals can nest and can
contain ordinary script lines. Zero selects the `then` branch and any
other status selects the `else` branch if present. Only the selected
branch executes. The conditional returns its last executed branch status,
or 0 if the condition failed and there was no `else`. Use `&&`, `||`
or `exit` to control what happens after a failure. Malformed or incomplete
blocks report a one-based source line and a zero-based byte offset within the
original line, including indentation and the spelling of any aliases. Before
executing the condition, the shell checks command structure and leading
assignment names throughout the block, including within nested command
substitutions and commands in unselected branches. A pipeline stage or
redirected command must have a command word in addition to any assignments
and redirect operands.
Standalone assignments are allowed.
Syntax errors end the script with status 2. Operand expansion and checks
that depend on expanded values run only for the commands that execute.
See **man test** for the available predicates and their statuses.
