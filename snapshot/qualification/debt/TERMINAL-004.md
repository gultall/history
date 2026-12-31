# TERMINAL-004 — First Tab completion after resizing appears on the next line

**Resolved in [M47a](../../milestones/47/47a.md).** See the [independent review](../../MILESTONE_REVIEW.md) for evidence.

## Reproduction

1. Open graphical Terminal and wait for the shell prompt.
2. Resize the Terminal window while the prompt is idle.
3. Type `fet` and press Tab once, with `fetch` as the only matching command.

**Reported result.** `fetch` appears on the next line. The issue seems to occur
only on the first command completion after a resize.

**Expected result.** The first Tab after a resize completes the command to
`fetch` in place at the active prompt, without printing a candidate line.

## Verification

Compare a unique completion before resizing, the first one after resizing,
and a subsequent one without another resize. Repeat after enlarging and
shrinking the window, with enough columns for the prompt and command to fit
on one row. Check that an ambiguous prefix can still display its candidates.

[Shell completion contract](../../milestones/31/31b.md) ·
[Terminal grid reflow](../../payloads/terminal.rs#L1079) ·
[Shell completion](../../payloads/shell/completion.rs#L155)
