# QUAL-016 — Combined M36b observer expects an inline Editor discard prompt

**Resolved in [M47a](../../milestones/47/47a.md).** See the [independent review](../../MILESTONE_REVIEW.md) for evidence.

The combined M36b installed regression passed
the card games and observed the Summit Stacks pair at its destination. It
then timed out when the Editor's New command opened a focused discard dialog.
The historical observer checks for a change to the parent Editor's status
strip, which the current modal does not change. The run ended before the
later Terminal checks.
[Visible discard dialog](../evidence/m40g/editor-confirmation.png) ·
[Combined run](../evidence/m40g/m36b-combined.log.gz)

Before treating the full combined command as an unattended gate, update its
Editor assertions to observe the current dialog and its cancellation, and
check its remaining Editor and Terminal expectations against current UI.
The isolated Summit and Scopa modes and the M40g game demonstration do not
use the historical Editor assertion.
