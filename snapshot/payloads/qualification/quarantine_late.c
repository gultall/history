#include "../support.h"
#include <stdbool.h>

#define PTR(x) ((uint64_t)(x))

static const char late_page[4096] __attribute__((section(".late"), aligned(4096), used)) =
    "M39F-LATE-OK\n";

static uint64_t str_len(const char *s) {
    uint64_t n = 0;
    while (s[n]) ++n;
    return n;
}

static int64_t open_file(const char *path, uint64_t flags, uint64_t rights) {
    gultall_fs_open_desc d = {sizeof d, 1, flags, PTR(path), str_len(path), rights};
    return gultall_fs_open(PTR(&d));
}

static void write_file(const char *path, const char *data, uint64_t len) {
    int64_t h = open_file(path, GULTALL_FS_CREATE, GULTALL_FS_WRITE);
    if (h < 0) gultall_exit_status(10);
    gultall_fs_io_desc io = {sizeof io, 1, 0, (uint64_t)h, PTR(data), len, 0};
    if (gultall_fs_write(PTR(&io)) != (int64_t)len) gultall_exit_status(11);
    gultall_handle_close((uint64_t)h);
}

static void sleep_ms(uint64_t ms) {
    gultall_wait_result res = {0};
    gultall_wait_desc w = {
        sizeof w, 1, 1, 0, 0, gultall_monotonic_time() + ms * 1000000ULL, PTR(&res), 0
    };
    gultall_process_wait(PTR(&w));
}

int payload_main(const gultall_startup *startup) {
    const char *const *argv = (const char *const *)startup->argv;
    if (startup->argc != 4) return 2;
    const char *ready_path = argv[1];
    const char *go_path = argv[2];
    const char *out_path = argv[3];

    /* Signal ready BEFORE touching late_page so launch acceptance completes
     * while the .late PT_LOAD segment is still unmapped/unfaulted. */
    write_file(ready_path, "ready\n", 6);

    bool released = false;
    for (unsigned tries = 0; tries < 500; ++tries) {
        int64_t h = open_file(go_path, 0, GULTALL_FS_READ);
        if (h >= 0) {
            gultall_handle_close((uint64_t)h);
            released = true;
            break;
        }
        sleep_ms(20);
    }
    if (!released) return 12;

    /* Now fault in the .late segment via M39d executable snapshot paging. */
    const volatile char *p = late_page;
    char copy[32];
    uint64_t len = 0;
    while (len < sizeof copy - 1 && p[len] != '\0') {
        copy[len] = p[len];
        ++len;
    }
    write_file(out_path, copy, len);
    return 0;
}
