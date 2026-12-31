/* Timing entry only: all filesystem operations execute in the guest kernel. */
#include "support.h"
int payload_main(const gultall_startup *startup __attribute__((unused))) { hook(0x149, 0); gultall_exit();
    return 0;
}
