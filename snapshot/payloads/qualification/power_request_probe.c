/* An ordinary program exercising the local power client ABI. */
#include "../commands/common.h"

int payload_main(const gultall_startup *startup) {
    const char **args = (void *)startup->argv;
    if (startup->argc != 2) return usage("power_request_probe shutdown|reboot");
    uint64_t action;
    if (user_equal(args[1], "shutdown")) action = GULTALL_POWER_SHUTDOWN;
    else if (user_equal(args[1], "reboot")) action = GULTALL_POWER_REBOOT;
    else return usage("power_request_probe shutdown|reboot");
    int64_t result = gultall_local_power_request(action);
    return error("power_request_probe", "request failed", result < 0 ? result : -5);
}
