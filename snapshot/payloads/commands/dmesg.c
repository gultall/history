#include "common.h"

int payload_main(const gultall_startup *s) {
    (void)s;
    bool follow = command_get(&native_command_result, "follow")->count != 0;
    const char *path = follow ? "/dev/klog-follow" : "/dev/klog";
    int64_t h = open_path(path, 0, 1);
    if (h < 0) return error("dmesg", path, h);
    char buffer[1024];
    int status = 0;
    for (;;) {
        int64_t n = io(29, h, buffer, sizeof buffer, 0);
        if (n == -75) {
            status = 1;
            if (!text("dmesg: unread kernel records were evicted\n")) break;
            continue;
        }
        if (n < 0) status = error("dmesg", path, n);
        if (n <= 0 || !put(buffer, n)) break;
    }
    gultall_handle_close(h);
    return finish(status);
}
