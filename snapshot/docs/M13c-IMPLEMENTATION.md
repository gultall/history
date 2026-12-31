# M13c: Shell environment commands, grammar, and PATH

Local implementation branch: `milestone_13c_dev`. Base: accepted integration tip
`5aafad5d6e6e589b9a99fbf99b6c18a44235b919`, after accepted M13b
`e7fe4bd6908e80d80a09d9e0438573293b8efd0c` and the founder's milestone planning
updates. This document describes an implementation submission; independent
acceptance, integration, tagging and publication belong to the reviewer.

## Variables and commands

The standalone seat-fed shell imports every startup environment entry as an
exported variable. Init still receives an empty kernel startup environment, then
sets its owned `PATH=/bin` before launching services. Every service/respawn receives
that snapshot through M13b; existing service configuration files need no changes.
No kernel environment dictionary or implicit capability inheritance is introduced.

Names are ASCII `[A-Za-z_][A-Za-z0-9_]*`, case-sensitive. Values may be empty and
contain any non-NUL byte admitted by the input/startup interfaces. A missing
variable expands to empty; a present empty variable remains present for export
and environment enumeration. Shell variables comprise all local and exported
values; the process environment comprises only the exported subset.

| Interface | Behavior |
| --- | --- |
| `NAME=value ...` | A command consisting only of assignment words sets shell variables. New variables are local; changing an exported variable also changes its exported value. Success returns 0. |
| `export [--] [NAME[=value]...]` | Export existing values or set and export explicit values. A missing bare NAME becomes present empty. With no operands, print exported `NAME=value` entries in insertion order, one per line. Values are raw, not shell-escaped/reusable script text. |
| `unset [--] [NAME...]` | Remove both the shell value and export attribute. Missing names and no operands succeed. |
| `printenv [--] [NAME...]` | Separate `/bin/printenv` executable reads its actual child startup environment. No operands prints ordered `NAME=value` entries. Named operands print values, one per present name, in operand order. Missing names produce no value and status 1; present empty prints an empty line. |
| `cd [--] [directory]` | No operand selects HOME when present, otherwise `/`. Explicit operands retain M13a semantics; an empty HOME is an empty path and fails through the VFS. |

Invalid identifiers/options give status 2. Export/unset apply their whole operand
list transactionally: invalid input or allocation failure leaves both variable
sets unchanged. Printenv validates all identifiers before printing and returns 2
for invalid usage, 1 for missing names/output failure, otherwise 0. The shell's
allocation failures report a diagnostic and return 1. Existing option delimiter,
ordinary child status, abnormal completion mapping, prompt, history, EOF, exit,
respawn and parser-error status contracts remain as in M13a.

`NAME=value command ...` creates a private command variable scope. Prefix names
are visible/exported to the command even if previously local or absent; other
local variables remain unexported. On completion or failure all variable changes
in that scope are discarded. This policy applies to **every builtin**, including
export/unset: `X=temp export Y=value` persists neither X nor Y. Builtin operational
side effects still apply (`cd` changes the real cwd; `exit` exits). This uniform
policy deliberately does not adopt POSIX special-builtin assignment persistence.
A child receives exported variables plus the prefix entries through ordinary
M13b environment spawn. Neither child mutation nor later shell mutation can
change the other process's snapshot.

## Grammar, expansion, and ownership

The M13a lexer/parser/expansion/execution boundaries remain. The AST retains source
spans, quotation, escape flags, parameter-name spans and assignment classification.
The source buffer is borrowed until expansion completes; resulting argument and
assignment storage is owned independently of it.

```
input          := [ simple-command ]
simple-command := { assignment-word } [ WORD { WORD } ]
assignment-word := IDENTIFIER '=' { word-fragment }
parameter      := '$?' | '$' IDENTIFIER | '${' IDENTIFIER '}'
```

Only leading words with a completely unquoted/unescaped `NAME=` prefix are
assignment words. A raw invalid identifier followed by `=` in that position is
a syntax error (2), before execution. Quoted/escaped prefixes and assignment-like
words after a command are ordinary arguments. For the statically spelled plain
`export` command, valid `NAME=` operands are declaration words whose expansions
do not split. Dynamically expanded/quoted command spellings still dispatch to
the builtin but their operands use ordinary argument expansion; quoting values
is always sufficient to preserve them.

Prefix assignments expand in order, so `A=one B=$A` sets B to `one`. Ordinary
command arguments expand against the preceding shell state, before the prefix
is installed: `A=new echo "$A"` prints the old value. All `$?` fragments use the
preceding foreground status. Blank input leaves that status unchanged.

Single quotes suppress expansion and escaping. Outside single quotes, `$NAME`
and `${NAME}` insert the variable value; double quotes preserve the entire
expanded word as one argument. Unquoted **expansion bytes only** split on ASCII
space, tab and newline. Literal or escaped whitespace never splits. Leading,
trailing and repeated separators do not produce empty fields. Adjacent literal
fragments join the first/last resulting fields. An entirely unquoted unset/empty
expansion produces no argument; explicit quote markers preserve empty arguments.
Assignment values never split. IFS customization, globbing and tilde expansion
are not implemented; a variable named IFS has no special meaning.

Unquoted backslash escapes the next byte; double-quoted backslash escapes dollar,
backtick, double quote and backslash and remains literal before other bytes.
Escaped dollars and single-quoted parameters remain literal. All other unescaped
parameter forms (including standalone `$`, positional/special parameters except
`$?`, `${?}`, default/replacement operators and unclosed braces), command
substitution and backticks are diagnosed explicitly. Operators, pipelines,
redirection, scripting and multiline continuation remain unsupported and are
rejected before execution. Expansions are never parsed again as shell syntax.

`variables.c` reuses M13b's owned environment storage for the all-values set and
exported subset. The single shell continuation owns both; no shared mutable
instance, process-global execution lock or new cross-CPU synchronization exists.
Execution prepares a private scope before applying assignments or variable
builtins and publishes both sets together only after success. Expansion uses
private ordered assignment scratch. All vectors grow fallibly with checked
arithmetic through native VM allocation; no line/variable/argument count ceiling
is added. Offsets remain stable across argument-buffer relocation and become
pointers only after expansion finishes. Cleanup is iterative and allocation-free.
Failed scope construction/mutation cannot partially change durable variables.
The existing runtime's linear lookup/full-copy mutation/import scaling remains
subject to ENV-001/002; these are M27 gates, not closed by M13c.

## Executable lookup and process integration

Builtin precedence is `cd`, `help`, `exit`, `export`, `unset`, independent of PATH.
No cache is used. A command containing `/` bypasses PATH. Other names search the
current shell variable PATH, including command-prefix overrides, in colon order:

- Unset PATH supplies no candidates and yields 127 for external bare names.
- Empty PATH is one empty component and therefore searches the cwd.
- Every empty component, including leading/trailing components, denotes cwd.
- Relative nonempty components resolve against the actual current cwd.
- No implicit cwd search is added. Init's `/bin` default includes installed tools.
- A nonexported PATH still controls shell lookup but is absent from children.

Each candidate uses ordinary VFS lookup and the existing environment-bearing
spawn, with zero handle grants. Missing/ENOTDIR candidates continue. Located but
unexecutable candidates also continue, permitting a later valid executable. If
none runs, status is 126 if any candidate had a non-missing failure, otherwise
127. Namespace races are classified from the actual probe/spawn result. ENOMEM
in lookup/spawn or local path/scope construction aborts with status 1. Explicit
paths use the same classification without trying other names. No script fallback
or new executable permission policy is introduced. The successful child's
completion handle is waited and closed exactly as in M13a.

The kernel and syscall ABI are unchanged. The living `docs/SYSCALLS.md`, C
`lib/gultall.h`/`environment.h`, and Rust `lib/gultall.rs`/`environment.rs` were checked:
call 38 already carries the explicit exported snapshot, calls 27/13 supply probe
and close, call 39 supplies wait. Layouts, ownership, errors, registers/clobbers
and grants remain those of accepted M13b. Only the reference's application-policy
note changes to describe init PATH and shell export policy; both language
libraries remain correct without edits under PAYLOAD-001. ELF command metadata/man remain M15.

## Validation and debt

`just test-shell` checks actual lexer/parser/expander behavior under ASan/UBSan.
`just test-shell-variables` checks actual variable builtins and execution scopes,
including all allocation failures through multi-entry/multipage transactions,
unchanged old state and exact allocation recovery. `just qualify-m13c` supplies
real virtio key events to one/four-CPU normal-system boots, captures the actual
Milestone 13c splash pixels, and checks variables, export/unset, printenv, quoting,
field splitting, unsupported syntax, private prefixes, PATH lookup and changes,
HOME, ordinary M13a command probes, EOF/respawn and status behavior. Guest output
is never supplied by the host. See the evidence record for executed results.

No debt closure is asserted. Previously resolved FS-001 and SHELL-001/002/003
remain intact. ENV-001/002/003 remain due before M27, FS-002 before M23,
HANDLE-001/ALLOC-002 before M17, API-001 before M47b. This workload introduces no
new IPC payload pressure or large handle population activating earlier triggers.
Physical ThinkPad validation is unverified; M13c is QEMU-only under the approved
subdivision, with physical shell/clock integration assigned to M14.
