# System time policy

M12b establishes this policy under [Milestone plan](../milestones/12/12b.md).
It is the local-time policy reference for subsequent clock implementation.
M12b supplied documentation only. M13a implements RTC-anchored UTC time and the
`now` utility; monotonic deadlines remain independent. See
[M13a implementation](M13a-IMPLEMENTATION.md) and [the clock ABI](SYSCALLS.md#utc-wall-clock-and-console-control-calls-4344-m13a).

## UTC and the hardware RTC

Interpret the hardware real-time clock (RTC) as **UTC**, throughout the year.
Do not apply the local timezone offset when reading the RTC into the UTC wall
clock. Future RTC writes must likewise store UTC; daylight-saving transitions
and timezone selection must never shift the RTC. The RTC convention is a Gultall
policy, not a claim that firmware or another installed OS already follows it.
Physical qualification must check the actual machine's RTC configuration.

M13a initializes UTC wall time from the UTC RTC or an equivalent platform source
and advances it using elapsed monotonic time. Invalid or unavailable source time
must produce a defined error or explicitly unknown time, rather than a fabricated
valid date. Local-time conversion is presentation policy. Monotonic deadlines
must remain independent of wall-clock adjustments and timezone changes.

## Initial local timezone

The default system timezone is **`America/Denver`**, the IANA timezone identity
for US Mountain time with daylight saving. Use the identity rather than an
abbreviation or a fixed offset as the policy's name.

For the current US rules (effective since 2007):

| Period or transition | America/Denver behavior |
| --- | --- |
| Standard time | MST, UTC−07:00 |
| Daylight time | MDT, UTC−06:00 |
| Start of DST | Second Sunday in March, at 02:00 standard local time (09:00 UTC); advance to 03:00 MDT |
| End of DST | First Sunday in November, at 02:00 daylight local time (08:00 UTC); return to 01:00 MST |

Apply the new offset at the transition instant. The spring interval from 02:00
through 02:59:59 local time does not occur; the autumn interval from 01:00
through 01:59:59 occurs twice. UTC-to-local conversion is unambiguous. Future
local-date/time input must explicitly handle missing and repeated times.

The [IANA tzdb North America source](https://data.iana.org/time-zones/tzdb/northamerica)
defines America/Denver with a −07:00 standard offset and US DST rules. The
[NIST DST explanation](https://www.nist.gov/pml/time-and-frequency-division/popular-links/daylight-saving-time-dst)
independently confirms the transition dates and local clock behavior. These
sources were checked on 2026-11-13. Rules can change; the current recurrence must
not be represented as complete historical or immutable future timezone data.

## Configuration convention and milestone consumers

The selected system zone is stored in `/data/etc/timezone.jsonc`. The host
timezone and process environment do not select Gultall's local timezone.
Date and Time Settings provides a Time Zone tab through Control Panel and
the calendar flyout. The owner can search the active database, compare
current and selected local times at the same instant, and then authenticate
to apply a change for all accounts. See the
[M43c configuration and lookup contract](M43c-IMPLEMENTATION.md).
| Milestone | Required application |
| --- | --- |
| M13a | Implement UTC wall-clock initialization and the ordinary `now` program. Display America/Denver local date/time with an unambiguous timezone indication, applying DST transitions rather than a fixed UTC offset. Establish and document the supported conversion range; do not silently apply the post-2007 recurrence to older dates with different rules. |
| M14 | Qualify actual UTC RTC initialization and America/Denver display on the designated ThinkPad, alongside the interactive system. QEMU does not qualify the physical RTC convention. |
| M43c | Introduce the timezone database and persist the selected **system** timezone in JSONC, separately from per-user desktop preferences. Apply the selected zone's rules to `now`, the desktop clock and flyout, and M40b's local date and time editor. Preserve explicit handling of skipped and repeated local times. Retain America/Denver as the initial default. A timezone change leaves UTC wall time, RTC interpretation, and monotonic time independent. Define the configuration path, schema, and validation when implementing this capability. |
| M61a | Reuse the wall-clock facilities and M43c database in the installer. Interpret local date/time input in the selected zone, explicitly handling DST gaps and overlaps. Persist the installed timezone, retain UTC RTC storage, and verify time display and timezone after reboot. |

M13a reads the ACPI-declared CMOS century register on boot, validates source
dates in 2000–2099 and advances UTC from the shared monotonic clock. M43c
uses the selected zone for civil-time presentation from 2007-01-01 07:00:00
UTC through 2099-12-31 23:59:59 UTC. `now` reports errors outside that range.

The taskbar clock uses the same UTC sample source and timezone library
as `now`. Its default shows the abbreviated local date and weekday above
12-hour time. The flyout shows the prevailing offset. Users can configure
the date, weekday, time, seconds and 24-hour notation in the Taskbar Clock
tab. The entry shows `--:--` if UTC or local conversion is unavailable.
Authenticated system date/time edits still persist a UTC RTC update.
[Clock implementation and failures](M40b-IMPLEMENTATION.md#clock-settings-and-system-time)
## Review vectors

These UTC-to-local reference cases cover winter, summer and both sides of the
2026 transitions. They are policy examples, not output from a Gultall wall clock.
The numeric offset disambiguates the repeated hour.

| UTC input | Expected America/Denver local output |
| --- | --- |
| 2026-01-15 12:00:00Z | 2026-01-15 05:00:00 −07:00 MST |
| 2026-07-15 12:00:00Z | 2026-07-15 06:00:00 −06:00 MDT |
| 2026-03-08 08:59:59Z | 2026-03-08 01:59:59 −07:00 MST |
| 2026-03-08 09:00:00Z | 2026-03-08 03:00:00 −06:00 MDT |
| 2026-11-01 07:59:59Z | 2026-11-01 01:59:59 −06:00 MDT |
| 2026-11-01 08:00:00Z | 2026-11-01 01:00:00 −07:00 MST |

Independent review should compare the identity, offsets and transition rule with
IANA and NIST, check these vectors with a timezone implementation, and trace the
consumer requirements to M13a/M43c/M61a. Host conversion only verifies the policy
examples; M13a must exercise real guest conversion and initialization. See the
[M12b verification record](../qualification/evidence/m12b/README.md).

M14 adds an ACPI PM shared monotonic backend with periodic wrap maintenance;
CMOS interpretation, supported civil-date range and America/Denver presentation
are unchanged. See [M14 contracts](M14-IMPLEMENTATION.md#shared-monotonic-clock)
and the [physical rate/UTC validation procedure](M14-HARDWARE-TEST.md).
No physical clock qualification is claimed before those checks are executed.
