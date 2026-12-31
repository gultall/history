#include "common.h"

int payload_main(const gultall_startup *startup) {
    (void)startup;
#ifdef GULTALL_M37A_RUNAS_NATIVE_TEST
    int64_t unsupported = gultall_power_transition(GULTALL_POWER_SHUTDOWN);
#endif
    int64_t result = gultall_power_transition(GULTALL_POWER_REMOUNT_ROOT);
    if (result < 0) return error("remount-root", "remount failed", result);
#ifdef GULTALL_M37A_RUNAS_NATIVE_TEST
    if (unsupported != -22 ||
        gultall_power_transition(GULTALL_POWER_REMOUNT_ROOT) != -13 ||
        gultall_power_transition(GULTALL_POWER_SHUTDOWN) != -13)
        return error("remount-root", "one-shot qualification failed", -5);
#endif
    return text("System root is writable until reboot.\n") && flush() ? 0 : 1;
}
