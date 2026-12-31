# M13a — Initial interactive shell

Implementation from accepted M12d `254846e35e2dd06c48e47a6d3852626f4a0755be`
on local `milestone_13a_dev`. Independent acceptance remains pending.

SHELL-001 (startup prompt), SHELL-003 (service identity), and
[SHELL-002](../qualification/debt/SHELL-002.md) (session command history) fixes
are submitted for independent closure. Independent acceptance remains pending.

## Running and command interface

`just build` and `just run` start init and the standalone `/bin/shell`, with
init's fresh default-seat consumption grant. The dedicated `shell.jsonc`
service selects shell with a 100 ms delayed respawn and `start: after-startup`.
Init completes required startup work and finishes splash diagnostics before
launching it. Its `starting` diagnostic precedes runnable publication, so parent
launch logging cannot overwrite the initial prompt. Kernel bootstrap is unchanged; service eligibility extends the existing init
supervisor. `/bin/keyboard` remains the unchanged ordinary
echo application apart from compile-time shell callback integration; its direct
and line-test builds retain their prior behavior.

The original prompt is `gultall:<absolute cwd> $ `, including its trailing space.
The current shell can change its prompt text and style through
[/etc/shell.jsonc](../config/README.md#shell-prompt). It queries
the process cwd each time; failed navigation leaves that cwd unchanged. If a cwd
was detached or cannot be reported, the prompt says `<cwd unavailable>` rather
than inventing a path. Input uses the existing seat/report validation, shared
keyboard modifiers, fallible storage and loss recovery. Characters echo immediately; Backspace removes and visibly erases one pending
ASCII byte, including across wrapped rows. Ctrl+D exits on an empty line
with the previous status and has no effect on a nonempty line. Input loss discards
partial text and diagnoses/resynchronizes; allocation failure discards through
Enter. Child execution blocks the shell's sole continuation using process wait;
input arriving meanwhile remains in the seat queue subject to its explicit loss
policy. No process-wide execution lock or kernel command interpreter is added.

Builtins have separate implementations in `payloads/shell/{cd,help,exit}.c`:

| Builtin | Contract |
| --- | --- |
| `cd [--] [directory]` | Change the actual shell cwd; no operand selects `/` until HOME exists. Absolute and relative paths use ordinary VFS semantics. No directory stack. |
| `help [--]` | Display grammar, builtins, lookup, editing/EOF and discovery via `ls /bin`. |
| `exit [--] [status]` | Omitted status uses previous status. Explicit decimal 0–255. Usage error returns 2 and continues. |

Bare names search the fixed `/bin` directory only. A slash bypasses search and
selects an absolute or cwd-relative path. Builtins take precedence. There is no
lookup cache. Spawn uses call 38 with counted arguments and **zero** grants;
utilities acquire ordinary VFS access themselves. No seat/input authority is
implicitly inherited. Child cwd is the existing independent spawn snapshot.
Output uses call 0's existing native boot console. Utilities require named files;
`-` is an ordinary filename in this version (there is no stdin marker). There are
no invented standard-stream handles, environments, pipelines, or redirections.
Those later milestones can replace the application output adapter while retaining
the lexer, AST, spawn and explicit-grant boundary.

Status initially is zero. Blank lines preserve it. The previous foreground status
is captured before expansion, including builtin results. Unknown commands return
127, located but unexecutable commands 126, and shell lexical/syntax/usage errors
2. A namespace race that removes a previously located executable also returns
127. Ordinary child u32 statuses are preserved. Fault, out-of-memory and other
abnormal completion map respectively to 139, 137 and 143, with a diagnostic;
these are documented shell conventions, not Unix signals. Local allocation/wait
failure returns 1. No child is abandoned after a successful spawn: the shell owns
and closes its completion handle after wait (process teardown covers interruption).

## Lexer, syntax and expansion

Input acquisition is in `shell/input.c`, tokenization in `lexer.c`, parsing in
`parser.c`, expansion in `expand.c`, and execution in `execute.c`. `shell.c`
owns state and the complete-line transaction. All allocations are fallible;
private vectors are reclaimed on success and every error, before another prompt.
No fixed line, word, token or argument-population ceiling is introduced.

Supported grammar (one complete input line):

```
input          := [ simple-command ]
simple-command := WORD { WORD }
WORD           := { unquoted-byte | escaped-byte | single-quoted | double-quoted }
single-quoted  := "'" { byte-except-single-quote } "'"
double-quoted  := '"' { double-byte | escaped-double-byte | '$?' } '"'
```

Spaces and tabs separate words only outside quotes. Adjacent fragments concatenate
without splitting; quotes preserve empty arguments. Unquoted backslash escapes
the following byte. Within double quotes it escapes dollar, backtick, double
quote and backslash; before another byte the backslash is preserved. Single
quotes preserve everything literally. `$?` expands in unquoted/double-quoted
fragments and remains literal in single quotes or when escaped. No general dollar
expansion exists yet: other unescaped dollar forms diagnose an unsupported form.
Unescaped backticks diagnose unsupported substitution outside single quotes.
A final backslash or unclosed quote is a lexical error. There is no multiline
continuation. NUL, CR and newline are invalid within a supplied complete line.

Lexer tokens carry byte spans, word-fragment ranges, literal/status/empty kind,
quote context and escaping. Quote markers also have spans; no input acquisition
buffer pointer survives execution. Reserved operators `| & ; < > ( )` are tokens;
the parser rejects them before any execution. It builds a structured simple
command retaining each token/fragment span. Expansion alone produces contiguous
argument bytes and counted spawn descriptors, fixing pointers only after storage
growth finishes. Execution never splits command strings.

M13c can add parameter fragment kinds, assignment-word classification and
field-splitting during expansion while retaining quote/source information.
Pipelines, lists and redirects can add AST nodes and parser productions around
simple commands. Reserved tokens already have a syntax boundary. Their execution
will require the corresponding future stream APIs; no future syntax is accepted
and silently ignored now.

## Separate ordinary utilities

Each installed command has one source under `payloads/commands/` and one separately
linked `/bin/<name>` ELF. `common.h`, `runtime.c`, `lines.h` and `civil.h` share
support, not a multicall dispatcher. Build inventory still seeds ordinary ramfs
files; shell lookup, `ls` and executable loading see the same namespace.

Option parsing stops at the first operand. `--` before operands ends option
parsing; subsequent leading dashes are literal. Unsupported options/arity return
2 with usage. `echo` recognizes an initial `-n`, prints `--` as text and otherwise
prints its arguments separated by spaces plus a newline. It has no backslash
interpretation. `true`/`false` accept no operands and return 0/1.

| Commands | Behavior |
| --- | --- |
| `cat [--] file...` | Stream all file bytes, including an unterminated final line. |
| `ls [--] [path]...` | Default `.`, enumerate complete names, including dot entries; suffix directories with `/`. Fallible name-buffer growth retries the same cookie. |
| `write [--] path text` | Create or open a regular file, truncate, write exactly the supplied argument, including empty text; no implicit newline. Report incomplete writes. |
| `cp [--] source destination` | Regular files, overwrite without trailing bytes; directory destination appends source basename. Compare filesystem/inode identity before truncation, including `.`/`..` aliases. Errors can leave a partial destination; no atomic replacement guarantee. |
| `rm`, `mkdir`, `rmdir` | One or more paths, continue after per-operand errors with unsuccessful status. No recursive or parent-creation flags. `rm` rejects directories; `rmdir` rejects nonempty directories/files. |
| `pwd [--]` | Dynamically query the actual cwd, no fixed path cap. |
| `head [-n N] [--] file...` | Default ten lines, nonnegative decimal count; zero emits no content. Multiple-file headers. |
| `tail [-n N] [--] file...` | Default ten lines; scan backward in bounded blocks, then output a size snapshot's suffix. Correct final newline/unterminated line handling; concurrent shrink/short read reports failure. No follow mode. |
| `wc [-lwc] [--] file...` | Default newline/word/byte counts, ASCII whitespace is space, TAB, LF, VT, FF, CR. Final unterminated words count. Totals for multiple files; explicit total overflow detection. |
| `cmp [--] file1 file2` | Status 0 equal, 1 different, 2 error (including output failure). First differing byte is one-based; shorter-file diagnostic only after observing EOF. Positive short reads are accumulated independently until a full bounded block, EOF or error. |
| `stat [--] path...` | Actual type, size and filesystem/inode IDs only. |
| `sleep [--] seconds` | Nonnegative integer, zero allowed; reject duration arithmetic overflow, use existing monotonic finite process wait with an empty set. |
| `clear [--]` | Native output control, clear/home framebuffer; unsupported output targets fail. |
| `now [--]` | UTC wall clock -> America/Denver date/time with MST/MDT, zone identity and numeric UTC offset. |
| `gultallsay [--] text` | A small text penguin and speech line. |

Transfer buffers are process-private static storage because current native entry
has one stack page. Their 4096-byte size bounds **one transfer**, never total
file size/line count. Utilities are single-threaded. Namespace/inode operations
retain the existing VFS concurrency and handle-pin contracts; failed opens and
metadata checks precede truncation. A create race retries an ordinary open.
No persistence across reboot or stronger concurrent-copy snapshot is promised.

## Time, output and debt

See [the living syscall contract](SYSCALLS.md#utc-wall-clock-and-console-control-calls-4344-m13a)
and [time policy](TIME-POLICY.md). The authoritative `config/version.jsonc` is
`Milestone 13a`; packaging and early splash consume the existing M12c snapshot.

FS-001 is submitted for closure: snapshots copy directly by segment; immutable
readers and exclusive output writers remember the current segment and traverse
both directions, including reverse parent scans and getcwd assembly. VFS name
copy/compare use cursors too. Back-links are non-owning and never affect iterative
frame destruction. Cursor state belongs to an operation, not shared backing;
owner borrows pin pages without additional locks. Deterministic crossed-link
counts scale linearly, and inherited VFS cancellation/failure/race/cleanup tests
remain applicable. No path-length limit or ABI change was introduced.
FS-002's directory-search/enumeration cost and HANDLE-001/ALLOC-002 remain at their
accepted later gates; this milestone adds no evidence requiring earlier closure.
PAYLOAD-001 maintenance includes the reference, both bindings and both example
payloads for calls 43/44; unchanged syscalls/wrappers require no contract edits.
Physical RTC/input integration remains explicitly unverified until M15.

## Verification entry points

`just test-shell` runs the real lexer/parser/expander with ASan/UBSan and
allocation-failure injection at the syscall adapter; explicit allocation counters
verify cleanup (LeakSanitizer itself cannot inspect this sandbox).
`just test-command-errors` compiles the actual write/cp sources against host-only
error stubs for short writes, ENOMEM, read errors and same-file-before-truncate
cleanup. These are unit tests, not substitutes for guest functionality.
`just qualify-m13a` builds native utility probes and drives real guest commands
on one/four CPUs, then controlled RTC boots. A final
`python3 tools/qualify_m13a.py --normal-smoke` restores/builds and observes the
default image without the optional probe. The retained M12d normal/held qualifier
now explicitly selects `/bin/keyboard` using a temporary service configuration;
its version check follows the packaged authoritative label.

Self-review additionally rejects escaped NUL/newline/CR in complete-line lexer
input and classifies a quoted empty command name as unknown (127). Native
utility probes, interactive input, host error-injection tests, full inherited
one/four-CPU regression runs and a final default-image smoke check are recorded
in the handoff. No physical-hardware claim is made.

## Interactive echo correction

Following founder feedback, the shell now writes and flushes each accepted ASCII
character immediately. Enter emits only the newline before execution, so commands
are not displayed twice. Backspace changes pending input only when nonempty and
emits call 0's destructive Backspace control; the console erases the previous
visible cell, including a wrapped row. Empty-line Backspace cannot erase the
prompt. Loss/allocation diagnostics start on a fresh line. The standalone
keyboard echo application retains its original deferred-echo behavior.

`--live-echo-only` qualification checks actual framebuffer text before Enter,
visible deletion, wrapped-line erasure back to the original prompt, empty-line
Backspace, and single execution/output after Enter. It is included in
`just qualify-m13a`. Call 0 retains its buffer/register/error ABI; the reference
and both library comments document the new byte-8 control behavior. No new
syscall, allocation, shared editor state or lock is introduced.

## Startup prompt and service identity corrections (SHELL-001 / SHELL-003)

The original prompt was printed before required startup work finished. Subsequent
init diagnostics followed it on the same line, leaving the final visible line at
`SPLASH complete` rather than an idle prompt. A no-input framebuffer test reproduced
this failure. Renaming the service alone would not establish an ordering boundary.

Init schema v1 now accepts optional `start: immediate` (the existing default) or
`start: after-startup`. Deferred jobs become eligible after required `startup:
completed` jobs succeed and init finishes the real splash-completion call. A job
cannot both defer until startup and block startup completion; the parser rejects
that circular configuration. Invalid/duplicate start fields are rejected through
the existing per-file schema error path. Deferred job spawn failures remain fatal.
This uses the existing supervisor/completion wait loop, without a sleep heuristic,
extra polling, readiness syscall or implicit authority. It does not prevent an
unrelated background process from writing to the shared console.

The shell's `/etc/init/shell.jsonc` explicitly selects the deferred phase, retaining
its existing consumption-only seat grant and respawn policy. Init logs deferred
launch intent **before** spawn, never a success message after the child becomes
runnable. The normal image contains no keyboard-named shell service. The retained
keyboard echo qualifier generates its own `keyboard.jsonc` and removes the shell
service from that fixture; it preserves the original immediate-launch behavior.

The native syscall reference, register/descriptor contracts and C/Rust libraries
are unchanged: this is userspace service policy over existing spawn, wait and
startup-report operations. SHELL-001 and SHELL-003 fixes are submitted for
independent closure; SHELL-002 command history is also submitted for independent closure.

`just qualify-shell-startup` exercises the no-input initial/respawn prompt on
one/four CPUs, delayed required work, and failed required work, then restores
the normal image. The optional phase setting preserves legacy configurations
omitting `start`; existing init supervision regressions remain applicable.

## Command history and Escape (SHELL-002)

Up selects successively older submitted commands; at the oldest it stops. Down
selects newer commands, then restores the draft that was present before the first
Up. Down on a fresh draft and navigation with no history have no effect. Editing
a recalled command changes only the pending input; navigating away discards those
edits. Enter records and executes the edited text normally, creating a new newest
entry. Escape clears the entire pending input and saved draft, leaves navigation,
and restores an empty prompt. Escape does not execute, enter a blank history item,
or change the previous command status. It can also cancel discard-through-Enter
after input allocation failure, starting a fresh prompt without erasing diagnostics.

History belongs to the sole shell editor continuation and lasts for that shell
process. It retains nonblank submitted lines verbatim, including duplicates,
unknown commands and syntax errors. Blank/space/tab-only lines are omitted.
Quoting and `$?` remain raw until the ordinary lexer/parser/expander processes a
recalled line on Enter; no separate command execution path is added. Exit and
respawn discard history; it is not persistent. Input loss clears browsing/draft
state but retains previously submitted entries.

`history.c` packs text bytes and offset/length records in independently growing,
fallible userspace buffers. There is no fixed history-entry or command-length cap.
Both vectors are funded before an entry is published; offsets survive relocation.
If recording cannot allocate, a diagnostic is printed and the command still runs,
with older history intact. Recall funds the draft/replacement before changing
input or navigation; failure diagnoses and preserves both. All storage is released
by editor cleanup or normal process VM teardown. No kernel/SMP synchronization or
new syscall is introduced. C/Rust ABI reference/wrappers remain unchanged.

Repainting erases the old pending input and prompt using the existing destructive
Backspace interface, then redraws the current prompt and replacement. This also
restores a prompt after long input scrolled its old prompt off-screen. Viewport
scrolling is not reversed and off-screen output is not reconstructed. Control
bytes in cwd are shown as `\xHH` so prompt text cannot issue editing controls and
its displayed cell count remains well-defined. Ordinary cwd paths keep their
existing display. The standalone keyboard echo program still ignores arrows and
Escape; only shell builds translate those keys to editor actions, with the existing
fresh-press/repeat/modifier filtering.

`just test-shell-history` runs the actual history implementation with ASan/UBSan,
packing/growth, navigation boundaries, draft restoration, immutable stored entries,
keyboard action filtering and staged allocation-failure cleanup.
`just qualify-shell-history` drives the actual shell through Up/Down/Escape,
editable recalls, wrapped/4505-byte commands, status preservation, EOF and fresh
respawn history on one/four CPUs. These checks also run in `just qualify-m13a`.

M31a adds Left and Right in ANSI shells. The cursor stops at the limits of the
pending line. Typing inserts at the cursor, Backspace deletes before it, and
recall or draft restoration puts the cursor at the end of the recalled text.
When the prompt and command fit the current row, the shell repaints input in
place. When they wrap or the Terminal geometry changes, the shell can show a
single editing row with markers for text outside the visible slice. That row
edits the same complete command, including any text outside the viewport.

## M15d foreground policy update

M15d supersedes the historical zero-grant external spawn/typeahead policy above.
Init grants shell slot 0 subscription rights 20 and slot 1 control rights 10.
Every external foreground child receives one fresh CONSUME-only subscription.
Shell waits, then commits SYNC and discards pending report/held translation state
before the next prompt; child-time typeahead is discarded. Builtin behavior is
unchanged. The Enter path skips the old report suffix and boundary after that
SYNC. This is temporary coordination, not exclusive input ownership or revocation.
See [M15d implementation](M15d-IMPLEMENTATION.md) and the living syscall reference.
