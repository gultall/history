/* Enter preemptible guest allocator tests; the host only observes assertions. */
#include "support.h"
int payload_main(const gultall_startup *startup __attribute__((unused))) { hook(0x148, 0); gultall_exit();
    return 0;
}
