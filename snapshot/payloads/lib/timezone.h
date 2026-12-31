#ifndef GULTALL_TIMEZONE_H
#define GULTALL_TIMEZONE_H
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

/* Write a date (year, month, day) from the system timezone. */
int64_t gultall_timezone_date(int64_t utc, uint32_t calendar[static 3]);

/* Return the bytes written, or a negative native error. The output is
 * counted, with a trailing newline. output and fallback must be non-null,
 * disjoint, writable storage and need not be initialized. On success,
 * exactly the returned byte count is written to output and *fallback reports
 * whether the bundled default was used after a configuration error. Returns
 * -75 if capacity is smaller than the formatted line. */
int64_t gultall_timezone_format(int64_t utc, char *output, size_t capacity,
                                bool *fallback);
#endif
