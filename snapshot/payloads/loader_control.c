/* Qualification timing entry; loader operations run in the guest kernel. */
#include "support.h"
int payload_main(const gultall_startup *startup __attribute__((unused))) { hook(0x14b, 0);
    return 0;
}
