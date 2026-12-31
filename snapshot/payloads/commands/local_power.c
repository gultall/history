#include "common.h"

#ifdef GULTALL_LOCAL_REBOOT
#define ACTION GULTALL_POWER_REBOOT
#define NAME "reboot"
#else
#define ACTION GULTALL_POWER_SHUTDOWN
#define NAME "shutdown"
#endif

int payload_main(const gultall_startup *startup) {
    (void)startup;
    int64_t result;
    if (command_get(&native_command_result, "force")->count) {
        text("Attempting a forced power transition. Recent writes may be lost.\n");
        result = gultall_local_power_force(ACTION);
    } else {
        result = gultall_local_power_request(ACTION);
    }
    return error(NAME, "power transition failed", result < 0 ? result : -5);
}
