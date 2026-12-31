# SHELL-002: Up arrow does not recall the previous command

Status: resolved by independent M13a review (2026-11-15), implementation through
`5ec96c1e5dc22093877bcda4cc46f3652609fa05`.
Subsystem: userspace shell line editor and command history.

The founder reports that Up arrow does not remember the previous command. The
interactive shell needs previous-command recall so a user can bring the last
command back into the editable input line and run it again or edit it first.
This is an explicit founder-added M13a acceptance blocker; it must not be deferred
to a later shell milestone merely because history was absent from the original
implementation scope. No new test or diagnosis is claimed here.

**Deadline: resolved before M13a (Initial interactive shell) acceptance.**

Closure requires Up arrow to recall the previous command visibly into the shell
editor, with working editing and execution through the existing lexer/parser.
Verify no-history behavior, recall after execution, editing a recalled command,
and preservation of immediate echo, Backspace, EOF and command-status behavior.
Use fallible storage without introducing an arbitrary command-length ceiling;
document history ownership, retention policy and allocation-failure behavior.
Independent review verifies closure. This finding does not require persistent
history across shell restarts or a general scripting feature.

Recorded at the founder's explicit request. Do not fix as part of this debt-only
change; investigation and implementation are deferred to subsequent work.

## Fix submitted at the founder's subsequent request

The explicit assignment to implement Up/Down navigation and Escape supersedes
the recording-only restriction above. The editor now navigates multiple stored
commands in both directions, restores the pre-navigation draft past the newest
entry, and clears input/draft/navigation with Escape. Recalled text stays editable
and runs through the ordinary lexer/parser/expander; stored entries are immutable.

History uses fallible growing packed buffers with no arbitrary population or
command-length limit. Nonblank submitted lines, including failed commands, are
retained verbatim for one shell process; respawn starts empty. Record failures
leave older history intact and still execute the command; recall failures preserve
the pending input/navigation. See [contracts](../../docs/M13a-IMPLEMENTATION.md)
and [evidence](../evidence/m13a/history/README.md). Independent review must verify
closure; this implementation does not close the finding unilaterally.

## Independent closure

The reviewer independently executed one/four-CPU history/Up/Down/Escape checks, including no-history boundaries, editable recall, raw status expansion, draft restoration, wrapped/4,505-byte input, EOF and fresh history after respawn. Actual-module ASan/UBSan tests passed growth, allocation failures, preserved state and exact cleanup. Source review verified fallible session ownership without fixed line/history population limits.

See [M13a review](../../MILESTONE_REVIEW.md) and
[independent evidence](../evidence/m13a-review/README.md). Earlier open/submitted
statements above are historical; this closes this specific debt, not the remaining
milestone review or publication obligations.
