# M31h shell expansion and stderr redirection

## Pathname expansion

The native Rust evaluator retains quote and escape information through field
splitting. After expansion, each argument or redirection operand is eligible
for pathname expansion. An unquoted parameter or substitution can supply
pattern syntax. Assignment values and export declarations are single-value
contexts. A tilde's substituted HOME bytes are literal. Completion resolves
prefixes without performing command substitution or pathname expansion and
escapes wildcard bytes in completed names.

A star matches zero or more component bytes. A question mark matches one
byte. Brackets match a byte list, ranges with an unquoted hyphen, or a
complement with leading unquoted exclamation mark. An unclosed opening
bracket is literal. Matching uses unsigned bytes without locale rules. A
slash always separates path components. A component needs a literal
leading dot to match a hidden entry. The shell never generates the special
entries `.` and `..`. Explicit literal components have ordinary VFS meaning.
A trailing slash requires a directory. The result preserves the pattern's
path spelling, including repeated separators and a relative prefix. A final
symbolic link can match even when its target is missing. Intermediate links
are followed by ordinary VFS lookup.

Each field's matches are sorted in unsigned byte order and each complete
pathname is one argument. With no matches, the field retains its bytes.
A vanished directory or a nondirectory branch has no matches. Other VFS
errors and allocation failures abort expansion with a diagnostic and status
1. Enumeration observes the live filesystem and can race with namespace
changes. The matcher and traversal use fallible buffers and iterative loops.

## Command substitution

`$(COMMAND)` accepts one physical line in the existing evaluator grammar,
including pipelines and conditional lists. Substitutions nest, including
inside double quotes. Single quotes or an escaped dollar preserve the
spelling. Backticks and background lists are outside the grammar.
A hash inside a substitution is an ordinary byte, which keeps the closing
delimiter on the same physical line even in a script.

The evaluator inherits the caller's working directory, variables, exported
environment, aliases, positional arguments and preceding status. Its shell
state is private. The caller and evaluator share the ordinary filesystem.
The evaluator sees EOF on stdin and inherits stderr. The caller reads stdout
from an unnamed ramfs file after successful completion. Trailing LF bytes
are removed. Double quotes preserve the result as one field, including an
empty field. Unquoted results use the standard space/tab/LF field splitting
and pathname expansion. In assignments they remain one unsplit value.
Captured bytes are never parsed as shell source. An embedded NUL fails
because native arguments and environment entries cannot represent it.

The last executed command or explicit exit supplies substitution status.
An empty substitution succeeds. A nonzero status discards the captured
stdout, diagnoses the failure on stderr and aborts the containing pipeline
before launch. Ordinary conditional-list rules can handle that status.
Launch, capture read and allocation errors diagnose and return 1.
Each interactive substitution is a foreground job, with the normal console
handoff and Ctrl+C status. Ctrl+Z returns status 148, discards the containing
line and keeps the stopped evaluator in the job table. Resuming collects
that job's status. Its private output is discarded when it exits. A script
or nested substitution launches captures as peers in its existing job.

The shell opens its capture file in the production ramfs at `/tmp` or the
legacy scratch mount at `/mount`. The kernel creates a detached file backed
by ordinary ramfs pages. The parent holds a positional read handle and the
evaluator owns a standard stdout binding. The last reference retires the
file. There is no named scratch-file window or fixed capture capacity.
Writing capture data can exhaust memory and the producing process receives
the ordinary short-write or error result. The parent buffers only successful
output and uses fallible growth. Waiting for job stop or completion cannot
deadlock on a full pipe.

The process entry runs the shell on a joined native worker with a 32 KiB
guarded stack. The scratch space covers the nested editor, evaluator and
spawn call frames. Input size and substitution nesting use mapped buffers
and separate processes. The entry retains the startup mapping through
the worker's lifetime and returns the worker's exit status.

## Independent diagnostic output

An unquoted, adjacent `2>` truncates or creates a diagnostic file. `2>>`
opens or creates one for append. A separated or quoted digit is an
ordinary argument. A redirect needs one nonempty pathname after expansion.
Redirects take effect from left to right. A later redirect for the same
stream takes precedence. Earlier file effects survive a later failure.
The existing pipeline supervisor reports open failures on inherited stderr,
closes the failed stage's pipe ends, and applies the usual last-stage status
rule. Stateful shell builtins retain the existing external-only redirection
restriction.

Append handles use the native write path. EOF selection shares the ramfs
inode data lock or ext4 checkpoint write gate with ordinary growth and
truncation. Each kernel-staged chunk has one selected EOF. Writers can
interleave between chunks without claiming each other's append offsets.
Virtio-fs append returns EOPNOTSUPP because the current host path offers
positional writes and cannot serialize EOF selection with host writers.
Ordinary redirects and globs still use VFS on that mount.

[Native syscall contract](SYSCALLS.md#filesystem-calls-2736-m9c) · [Stream transfer](SYSCALLS.md#call-52-standard-stream-io)
