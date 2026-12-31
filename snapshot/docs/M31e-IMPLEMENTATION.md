# M31e shell scripts and login startup

Run `shell SCRIPT [ARG ...]` from Terminal or recovery. The shell opens a
regular file with ordinary VFS credentials and resolves relative paths from
the caller's working directory. Start it with `#!/bin/shell` to run it as
`./SCRIPT [ARG ...]` or by name from PATH. The script file and stdin are independent.
Each LF or CRLF line contains one command list. The shell also executes a
final line without a newline. An unquoted `#` at the start of a script word
begins a comment. Blank and comment-only lines preserve the preceding status.
Quotes, escapes and pipelines are confined to a physical line.

The lexer recognizes unquoted `&&` and `||` alongside the pipe and redirect
operators. It checks the structure of the full conditional list before
execution. A pipeline has precedence over both conditional operators, and
both operators associate left to right. The shell expands and runs a right-hand
pipeline only if the latest status meets its operator's condition. A skipped
branch keeps that status. Script syntax errors report path, line and byte
position on available stderr and terminate with status 2 even when diagnostic
delivery fails. Open, read and script-buffer failures
report status 1. Earlier completed commands keep their effects. Command
failure alone continues execution. At EOF the last executed command supplies
the status, with zero for an empty script. `exit` returns immediately with the
given status or the current status when the operand is omitted.

`$0` is the path exactly as supplied. `$1` through `$9` reference the first
nine arguments and `${10}` onward reference later arguments. Missing values
expand to empty. `$#` counts arguments after the path. In command words,
`"$@"` expands to one field per argument, including empty arguments, and
disappears when there are no arguments. Adjacent fragments join the first and
last fields. Unquoted positional values use the existing whitespace splitting.
Single-value assignment expansion joins the arguments of `$@` with spaces.
The shell uses counted native arguments for every launch.

## Ownership and failure

The script process owns an open file handle, one mapped VFS read buffer and a
fallibly grown buffer for the longest physical line. Short reads advance the
offset by the bytes delivered. An I/O error discards the partial line. A
running script can observe concurrent edits to unread portions of the file.
No argument-count or line-length ceiling is added beyond available memory
and the native spawn contract.

Script children inherit the enclosing job's cancellation membership and the
script's available standard streams. Peer launches select optional inheritance
independently for stdin, stdout and stderr. An absent direction needs no grant. The script waits for each foreground command.
Its pipeline supervisor funds the pipe endpoints before launching stages,
releases its copy at each stage boundary and waits for all launched stages.
A stage-specific preparation or launch failure closes that stage's handles
and supplies its status. The last stage supplies the pipeline status. Ctrl+C
in an interactive caller stops the script and its descendants through the
existing job. An init service with only output authority can run scripts and
use redirected or piped input. Background launches and background conditional
lists are outside the script grammar. Interactive single-command and
single-pipeline background jobs remain available.

## Native shebang launch

Process spawn recognizes `#!` in its private executable snapshot and selects
a native ELF interpreter by absolute VFS path. It stages and validates the
interpreter before constructing the child. There is one interpreter hop.
Spawn prepends the interpreter, optional literal argument and original script
pathname to the original argument tail. The interpreter receives the normal
launch context, including job, environment, grants and streams. The shell's
command completion recognizes the shebang prefix. Native spawn performs
full validation for every caller.

The staging step can fail for lack of memory. For interpreted input, spawn
uses the staged snapshot to select the interpreter, releases it, and passes
the original pathname. The launched interpreter opens that pathname with
its normal authority. Concurrent edits and pathname replacement can change
the script it reads. This follows the pathname-based shebang convention.
M47b's registrable handlers will have a pinned read-only source contract.
The existing call and startup layouts carry the rewritten arguments and
the normal result. The syscall reference and both wrappers document the
new behavior.
[Native shebang ABI](SYSCALLS.md#shebang-dispatch-m31e) · [EXEC-001](../qualification/debt/EXEC-001.md)

## Login startup before and after authentication

The normal single-user system starts its session when init finishes required
startup work and enables after-startup services and the desktop. Configure a
machine service with `start: after-startup` and `wait: once` to run a script at
that boundary. Init passes the normal initial `HOME` and `PATH` and delegates
its ordinary service output. The script starts at `/`. The desktop and service
can start concurrently. Init logs the service status and a script failure
does not block session startup. Recovery skips machine service discovery.
Opening Terminal or replacing the compositor leaves the one-shot service
finished. Use an init-required startup service for machine work that must
complete before the session can start.

In M32 the authenticated session launcher will take over the login trigger
after credentials are verified. It can invoke the same `shell SCRIPT [ARG ...]`
under the authenticated process identity, with that session's credentials,
home, environment, and explicitly delegated streams. Machine-wide services
remain in init's boot scope. Per-account hook selection belongs to M32's
account and authorization design.
[Configure a login script](../config/README.md#login-startup)
