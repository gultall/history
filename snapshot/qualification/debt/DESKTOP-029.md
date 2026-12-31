# DESKTOP-029 — Exclude Control Panel and its applets from Programs

**Resolved in the independently reviewed M43d runtime at 58dcbbee.**

Programs excluded the directory and all nine applets through the last scroll position. Welcome, all nine directory launches, search, Quick Launch and the clock flyout worked. See the [review](../../MILESTONE_REVIEW.md).

The founder reports that Menu → Programs lists Control Panel and its
applets alongside ordinary applications. These entries duplicate the
settings directory and make Programs harder to browse.

## Closure criteria

- Compare the full Programs list against the [Control Panel directory](../../payloads/control_panel.rs).
  Verify that neither Control Panel nor any registered applet appears in
  Programs, including applets that also run independently.
- Verify that Menu → Settings → Control Panel still opens the directory
  and each applet launches from it. Check that ordinary programs such as
  Welcome remain available and that Menu search, existing shortcuts and
  the clock flyout still work.
- Keep the separate [Appearance menu change](DESKTOP-030.md) scoped to Settings.
