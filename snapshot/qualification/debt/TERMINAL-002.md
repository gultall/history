# TERMINAL-002 — Multiple tabs and windows from the Terminal menu

**Resolved in [M47a](../../milestones/47/47a.md).** See the [independent review](../../MILESTONE_REVIEW.md) for evidence.

Graphical Terminal has one session per window. Add **New Tab** and **New Window** to its Terminal menu. New Tab opens and selects a separate shell session in the same window. New Window opens a separate Terminal window with its own session.

Verify by starting a foreground job in one tab, opening another tab and entering a command there. Switching back must recover the first tab's display and running job. Closing the second tab must preserve the first. Use New Window and verify that closing the new window leaves the original window and its tabs usable.
