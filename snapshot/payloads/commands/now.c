#include "common.h"
#include "../lib/timezone.h"

int payload_main(const gultall_startup *s) {
    const char **v = (void *)s->argv;
    int64_t i = operands(s->argc, v);
    if (i < 0 || (uint64_t)i != s->argc) return usage("now [--]");
    int64_t utc = gultall_wall_time();
    if (utc < 0) return error("now", "UTC source unavailable", utc);
    char line[224];
    bool fallback;
    int64_t length = gultall_timezone_format(utc, line, sizeof line, &fallback);
    if (length < 0) return error("now", "local time unavailable", length);
    if (fallback) {
        user_log diagnostic = {.diagnostic = true};
        (void)(diagnostic_text(&diagnostic, "now: invalid system timezone; using America/Denver\n")
               && user_log_flush(&diagnostic));
    }
    put(line, length);
    return finish(0);
}
