#include "common.h"

static void clock_field(uint64_t value) {
    if (value < 10)
        text("0");
    number(value);
}

int payload_main(const gultall_startup *startup) {
    if (startup->argc != 1)
        return usage("uptime");

    const char *path = "/sys/uptime_ns";
    int64_t handle = open_path(path, 0, GULTALL_FS_READ);
    if (handle < 0)
        return error("uptime", path, handle);

    /* The versioned kernel report contains one u64 and fits into this buffer. */
    char report[96];
    uint64_t length = 0;
    int64_t count = 0;
    while (length < sizeof report &&
           (count = io(29, handle, report + length, sizeof report - length, 0)) > 0)
        length += count;
    gultall_handle_close(handle);
    if (count < 0)
        return error("uptime", path, count);

    static const char prefix[] = "{\"version\":2,\"uptime_ns\":";
    uint64_t at = sizeof prefix - 1;
    if (length <= at + 2)
        return error("uptime", path, -5);
    for (uint64_t i = 0; i < at; ++i) {
        if (report[i] != prefix[i])
            return error("uptime", path, -5);
    }
    uint64_t nanos = 0;
    for (; at < length && report[at] >= '0' && report[at] <= '9'; ++at) {
        unsigned digit = report[at] - '0';
        if (nanos > (UINT64_MAX - digit) / 10)
            return error("uptime", path, -75);
        nanos = nanos * 10 + digit;
    }
    if (at == sizeof prefix - 1 || at + 2 != length || report[at] != '}' ||
        report[at + 1] != '\n')
        return error("uptime", path, -5);
    uint64_t seconds = nanos / 1000000000;
    text("up ");
    number(seconds / 86400);
    text("d ");
    clock_field(seconds / 3600 % 24);
    text(":");
    clock_field(seconds / 60 % 60);
    text(":");
    clock_field(seconds % 60);
    text("\n");
    return !flush();
}
