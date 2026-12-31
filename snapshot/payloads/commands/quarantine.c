#include "common.h"

static int quarantine_usage(void) {
    return usage("quarantine [--nofollow] list|on|off [--] PATH...");
}

static bool report_line(const char *path, const char *state) {
    return text(path) && text(": ") && text(state) && text("\n");
}

static int report_unsupported(const char *path) {
    user_log log;
    log.used = 0;
    log.diagnostic = true;
    (void)(diagnostic_text(&log, "quarantine: ") && diagnostic_text(&log, path) &&
           diagnostic_text(&log, ": unsupported (error -95)\n") && user_log_flush(&log));
    return 1;
}

int payload_main(const gultall_startup *startup) {
    const char *const *args = (const void *)startup->argv;
    uint64_t count = startup->argc, i = 1, flags = 0;
    if (i < count && user_equal(args[i], "--nofollow")) {
        flags = GULTALL_QUARANTINE_NOFOLLOW;
        ++i;
    }
    if (i >= count) return quarantine_usage();
    const char *action = args[i++];
    uint64_t operation;
    if (user_equal(action, "list")) operation = GULTALL_QUARANTINE_QUERY;
    else if (user_equal(action, "on")) operation = GULTALL_QUARANTINE_SET;
    else if (user_equal(action, "off")) operation = GULTALL_QUARANTINE_CLEAR;
    else return quarantine_usage();

    if (i < count && user_equal(args[i], "--nofollow")) {
        if (flags) return quarantine_usage();
        flags = GULTALL_QUARANTINE_NOFOLLOW;
        ++i;
    }
    if (i < count && user_equal(args[i], "--")) {
        ++i;
    } else if (i < count && args[i][0] == '-' && args[i][1] != '\0') {
        return quarantine_usage();
    }
    if (i >= count) return quarantine_usage();

    int status = 0;
    for (; i < count; ++i) {
        const char *path = args[i];
        gultall_fs_quarantine_desc descriptor = {
            sizeof descriptor, 1, flags, operation, PTR(path), user_strlen(path)
        };
        int64_t result = gultall_fs_quarantine(&descriptor);
        if (operation == GULTALL_QUARANTINE_QUERY) {
            if (result == 1) {
                if (!report_line(path, "marked")) status = 1;
            } else if (result == 0) {
                if (!report_line(path, "unmarked")) status = 1;
            } else if (result == -95) {
                if (!report_line(path, "unsupported")) status = 1;
            } else {
                flush();
                error("quarantine", path, result);
                status = 1;
            }
        } else if (result == -95) {
            report_unsupported(path);
            status = 1;
        } else if (result < 0) {
            error("quarantine", path, result);
            status = 1;
        }
    }
    if (operation == GULTALL_QUARANTINE_QUERY && !flush()) status = 1;
    return status;
}
