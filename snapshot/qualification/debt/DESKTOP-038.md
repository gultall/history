# DESKTOP-038 — Configurable idle screensaver with optional session lock

**Resolved in [M47d](../../milestones/47/47d.md).** See the
[final independent review](../../MILESTONE_REVIEW.md) for evidence.

Provide a desktop preference for starting a screensaver after
a user-selected number of idle minutes. Let the user choose independently
whether activation locks the session.

## Closure criteria

- Save the timeout and lock preference per user. Verify keyboard and
  pointer activity restart the idle interval. Check two different
  intervals and verify activation only after uninterrupted inactivity.
- With locking off, input dismisses the saver and returns to the desktop.
  With locking on, lock the session at activation. Waking the display
  requires normal authentication before the desktop becomes accessible.
  Exiting the saver must never unlock an already locked session.

## M47d sample screensavers

- **Moving clock** displays the current date and time on black, periodically
  moving to random fully visible positions and changing text color.
- **Flurry** takes its visual reference from the Mac OS X screensaver.
  Luminous streams of multicolored particles flow across black, shifting
  hue continuously as they curl into evolving organic patterns.
