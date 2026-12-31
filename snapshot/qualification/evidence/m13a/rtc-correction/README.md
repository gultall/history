# R13A-03 RTC binary-year correction

The decoder now rejects binary year fields greater than 99 before adding the
century. This prevents invalid fields (such as year 150, century 19) from being
normalized into valid supported years. The existing Gregorian/2000..2099 check
continues to reject unsupported centuries and calendar values.

Executed `cargo test -p ponderosa-core civil::`: all three focused date/RTC tests
passed, including invalid binary 100/150/255 with century 19/20, valid 00/99 with
century 20, and out-of-range centuries. See `unit.log`.
`cargo fmt --all -- --check` passed. No image build or guest execution was performed
by this correction agent; final guest revalidation belongs to the reviewer.

No syscall contract changes: invalid RTC fields already require unknown time,
reported as ENODATA by call 43. The living reference and C/Rust wrappers remain
consistent without edits. Independent acceptance remains pending.
