`cal` displays a Gregorian calendar for the current month, a specified `YEAR`
(1 through 9999), or a specified `MONTH` and `YEAR`. `MONTH` may be a number
from `1` to `12` or an English month name or three-letter abbreviation.

When standard output supports ANSI sequences, today's date is highlighted.

With `-e` or `--events`, `cal` also displays matching entries loaded in order
from:

- `/usr/share/cal/events.jsonc` (system events)
- `/data/etc/cal-events.jsonc` (machine-wide custom events)
- `~/etc/cal-events.jsonc` (per-user custom events)

Missing custom event files are ignored. Each file is a JSONC object with
`"version": 1` and an `"events"` array of objects containing `"month"` (1..12),
`"day"` (1..31), optional `"year"`, and `"text"`.

With no date operands, `--events` shows events for today ("On this day"). With
`MONTH YEAR`, it lists events in that month. With `YEAR`, it lists events from
that year.
