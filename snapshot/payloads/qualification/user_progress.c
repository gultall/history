#include "../support.h"

/* The boot and fault-isolation qualification phases launch three copies. */
int payload_main(const gultall_startup *startup) {
    BYTE(0x600000) = gultall_argument(startup);
    volatile uint64_t value = 0;
    for (unsigned i = 0; i < 8; ++i) {
        for (unsigned j = 0; j < 2000000; ++j) value = value * 1664525 + 1013904223;
        gultall_console_write(0x600000, 1);
    }
    hook(0x108, 0);
    gultall_console_write(0x600000, 1);
    return 0;
}
