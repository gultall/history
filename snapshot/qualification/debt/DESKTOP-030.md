# DESKTOP-030 — Remove the duplicate Appearance entry from Settings

**Resolved in the independently reviewed M43d runtime at 58dcbbee.**

Keyboard and pointer menus contained only Control Panel and Clipboard. Both opened Control Panel. Hit testing excluded the third row. Appearance launched from the directory and desktop context menu. See the [review](../../MILESTONE_REVIEW.md).

The [Settings submenu](../../payloads/desktop_shell/policy.rs) lists
Appearance directly beside Control Panel. Appearance already has an entry
inside Control Panel, leaving two routes in the same submenu.

## Closure criteria

- Open Menu → Settings using the keyboard and pointer. Verify that
  Appearance has no standalone row or selectable blank slot and that
  Control Panel remains reachable by both methods.
- Launch Appearance from Control Panel and verify that the desktop
  context menu still opens Appearance. Update menu tests that expect
  the standalone Settings entry.
