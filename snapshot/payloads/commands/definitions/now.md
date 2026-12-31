Uses the UTC wall clock and the selected machine timezone rules. Output identifies the zone, abbreviation, and offset. The supported UTC range is 2007 through 2099. Invalid timezone configuration produces a diagnostic and uses the packaged America/Denver rules. An unavailable UTC source, date outside the supported range, or unreadable fallback rules is an error.

Returns status 0 on success, 1 on operation or output failure, and 2 on invalid invocation.
