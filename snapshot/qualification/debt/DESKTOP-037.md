# DESKTOP-037 — One desktop menu entry for session and power actions

**Resolved in [M47d](../../milestones/47/47d.md).** See the
[final independent review](../../MILESTONE_REVIEW.md) for evidence.

Consolidate the separate session and power commands in the
[desktop menu](../../payloads/desktop_shell/policy.rs) into a single
**Shut Down…** entry opening a Windows-style dialog.

## Closure criteria

- Opening the entry shows a choice of **Lock**, **Log Out**, **Shut Down**
  and **Restart**. Selecting an option alone takes no action.
- Support keyboard and pointer selection, explicit confirmation, and
  cancellation with Cancel, Escape or window close. Cancellation leaves
  the desktop and running applications intact.
- Confirm each option separately and verify the corresponding existing
  session or power operation runs once. Preserve authorization and
  orderly shutdown checks. Show failures to the user and preserve
  [power failure handling](POWER-002.md).
