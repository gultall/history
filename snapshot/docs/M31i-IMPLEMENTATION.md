# M31i persistent shell history and interactive editing

The interactive Rust shell snapshots its startup `HOME` once for history
selection. Use an absolute path with no empty, `.` or `..` components.
Normal init supplies `/home/root` through the compositor and
Terminal. An owner can prepare another private home and start a shell with
that home in its environment. A shell-local assignment after startup leaves
the active history profile in place. Script and substitution processes
leave history untouched. A manually started profile shell belongs to the
launching shell's foreground job and can be interrupted through that job.

Fresh images and installs provision the owner home with mode `0700`.
The private home is the access boundary for the shell-owned
`$HOME/.gultall-history-v1` directory and its records. Pre-M32 Gultall runs a
single trusted owner session. Custom and retained homes need equivalent
protection when identity checks are introduced. At M32 the authenticated
session launcher supplies the account's provisioned home and launches the
shell with that account's credentials. The permission model must protect
the home and record directory against traversal and replacement by other accounts. `HOME`
selects a path and confers no filesystem authority.

## Retention and concurrent writes

On startup the shell reads the selected profile's recent records into its
session-local history. No home, a missing home or an unavailable data
volume leaves ordinary in-memory recall available. A storage error can
emit one diagnostic per shell. History errors leave command execution
and its exit status independent. Each open shell keeps its startup
snapshot and its own subsequent submissions.

Submissions retain the original edit, including newlines, before evaluation.
The shell saves it to disk when evaluation returns, including for a normal
shell exit, so filesystem history work stays off the foreground launch path.
A Terminal closed while its command is running may lose that submission.
Blank and canceled edits leave no record. Consecutive duplicate submissions
are separate entries. The session retains at most 128 entries and 512 KiB
of command bytes, evicting the oldest on either limit. A command above the
byte limit can still execute. Persistent records hold up to 16 KiB of
command text each. Longer input can still be recalled within the current
session's budget.

The versioned directory contains one regular file per record, named by a
nonzero sixteen-digit lowercase hexadecimal sequence. Each file begins
with a four-byte little-endian length followed by that many command bytes.
Readers reject records with a missing or inconsistent length, blank text,
or bytes outside printable ASCII and LF. They check the regular file
identity before reading. A reader can miss a new record while a concurrent
writer still has it under construction. Exact length and the native
durable-prefix write contract make a partially written record invisible
on later startups.

Each append observes the directory high-water mark across all entry kinds
and claims the next name with create-exclusive. On collision it rescans
and retries above the rejected name. Sequence exhaustion emits the history
diagnostic and leaves session recall available. A writer owns only its
newly created file. The read and trim scans consider regular files only.
Trimming uses the latest 128 sequence slots measured from the newest
regular file. Foreign entries can leave gaps in that window and are skipped
by both scans. Concurrent pruners tolerate names already removed. Old
files can survive a failed or interrupted trim and are ignored on reads
outside the retention window. A subsequent submission retries cleanup.
Torn records occupy slots until they age out. Native ext4 serializes
namespace mutations under the existing per-volume write gate. The shell
owns its private buffers and handles and uses no shared shell lock or
wall-clock ordering.

## Editor and parser

Up and Down browse local history and restore the original draft and cursor
when returning past the newest entry. Ctrl+R searches backward for a
case-sensitive substring as the query changes. Repeating Ctrl+R finds the
next older match and stops at the oldest. Backspace shortens the query.
Enter accepts the match into the editor, with a second Enter submitting
it. Escape restores the pre-search edit. Cursor keys accept a matching
line and then move in it. Ctrl+Left and Ctrl+Right move over
whitespace-delimited words. Home and End address the complete edit.

On Enter, the interactive lexer detects an open quote, trailing backslash
or an unfinished pipeline or conditional list. The shell only displays
`> ` and adds a physical newline while the grammar still needs input.
Outside quotes the newline separates words. Quoted newlines become literal
argument bytes. The interactive shell removes unquoted and double-quoted
backslash–newline pairs before recognizing words, parameters or operators.
The evaluator reports byte offsets in this joined input. The editor and
history retain the physical input. A recalled edit uses the same submission
path as freshly typed input. Moving into earlier
input or recalling multiline history shows line breaks as `\n` in the
editable view. An interactive alias definition applies the same joining
rule to its body before validating and storing the single command. Alias
expansion then sees the joined tokens, including in a pipeline or a
command substitution. Single-quoted bytes within the body stay literal.
Script input and command substitution source retain their existing
physical-line grammar.

Escape and Ctrl+C abandon a continuation and restore the primary prompt.
Ctrl+C clears a pending primary edit without changing the previous command
status. The active foreground route still sends Ctrl+C to the job with the
existing status 130 and handback rules. At an empty shell prompt a late
Ctrl+C key event needs no edit action. Terminal and recovery use the same
seat decoder, parser and editor. History uses ordinary directory enumeration,
create-exclusive, stat, positional I/O and unlink through the existing
[native filesystem ABI](SYSCALLS.md#filesystem-calls-2736-m9c).
