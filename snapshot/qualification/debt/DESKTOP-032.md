# DESKTOP-032 — Make the time larger than the date in the taskbar clock

**Resolved in [M47a](../../milestones/47/47a.md).** See the [independent review](../../MILESTONE_REVIEW.md) for evidence.

The founder reports that the date looks slightly larger than the time
at the right end of the taskbar. The [taskbar renderer](../../payloads/compositor/paint.rs#L1108)
currently requests size 13 for both lines. The time should be easier
to pick out at a glance.

## Closure criteria

- When both lines are visible, keep the date on top in a smaller font
  and the time below it in a larger font. Include the optional weekday
  in the date styling.
- Check the running desktop at native size with seconds enabled and
  both 12-hour and 24-hour formats. Verify that the time is visibly
  larger and neither line clips, overlaps or crowds the tray.
- Keep the [Taskbar Clock preview](../../payloads/date_time_settings.rs#L1022)
  consistent with the two-line display. Verify that date-only and
  time-only settings still show a single centered line.
