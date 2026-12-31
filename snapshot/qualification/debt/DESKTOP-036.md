# DESKTOP-036 — Remember File Manager hidden-file visibility

**Resolved in [M47d](../../milestones/47/47d.md).** See the
[final independent review](../../MILESTONE_REVIEW.md) for evidence.

The founder specified account defaults under File Manager → Settings
and independent View overrides in each window.

## Original observation

[File Manager](../../payloads/file_manager.rs) toggles a
window-local flag. Opening another window or restarting the app loses
the choice.

## Closure criteria

- Provide a persistent per-user **Show Hidden Files** setting. Hide hidden
  files by default when no preference has been saved.
- Change the setting with two windows open. Both should reflect the choice,
  as should newly opened windows. Verify both values after navigating,
  restarting File Manager and signing in again.
- Confirm a second user's preference remains independent and that hiding
  entries leaves the files on disk unchanged.
