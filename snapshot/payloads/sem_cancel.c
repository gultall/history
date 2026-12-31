#include "support.h"
THREAD_ENTRY(blocked) {
    if (WORD(0x600050) == 9) hook(0x137, 0);
    check(gultall_semaphore_acquire(argument) == 0);
    /* A grant cancelled before userspace return must never reach here. */
    fail();
}
int payload_main(const gultall_startup *startup __attribute__((unused))) {
    gultall_semaphore_desc d = {40, 1, 0, 0, 1};
    int64_t sem = gultall_semaphore_create((uint64_t)&d); check(sem > 0);
    int64_t mode = hook(0x132, 0);
    WORD(0x600050) = mode;
    spawn(blocked_entry, sem);
    if (mode == 9) spin();
    hook(0x139, 1);
    if (mode == 8) {
        check(gultall_semaphore_release(sem) == 0);
        spin();
    }
    hook(0x138, 0);
    fail();

    return 0;
}
