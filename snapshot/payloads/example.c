#include "lib/gultall.h"
static void check(int ok) {
    if (!ok) { gultall_console_write((uint64_t)"PAYLOAD C FAIL\n", 15); gultall_exit(); }
}
int payload_main(const gultall_startup *startup __attribute__((unused))) {
    int64_t wall=gultall_wall_time();check(wall>0 || wall==-61);
    check(gultall_console_control(99)==-95);
    for(unsigned op=1;op<=2;op++){int64_t n=gultall_console_control(op);check(n>0||n==-95);}
    check(gultall_reserve(1) == -22);
    check(gultall_handle_close(0) == -9);
    check(gultall_mutex_create(0) == -14);
    gultall_mutex_desc d = {32, 1, 0, 0};
    int64_t h = gultall_mutex_create((uint64_t)&d);
    check(h > 0);
    check(gultall_mutex_lock(h) == 0);
    check(gultall_mutex_try_lock(h) == -35);
    check(gultall_mutex_unlock(h) == 0);
    check(gultall_handle_close(h) == 0);
    gultall_semaphore_desc sem = {40, 1, 0, 1, 1};
    h = gultall_semaphore_create((uint64_t)&sem);
    check(h > 0);
    check(gultall_semaphore_release(h) == -75);
    check(gultall_semaphore_acquire(h) == 0);
    check(gultall_semaphore_release(h) == 0);
    check(gultall_handle_close(h) == 0);
    check(gultall_semaphore_acquire(h) == -9);
    int64_t base = gultall_allocate(0, 4096, 3);
    check(base > 0);
    *(volatile uint64_t *)base = 42;
    check(*(volatile uint64_t *)base == 42);
    check(gultall_release(base, 4096) == 0);
    check(gultall_console_write((uint64_t)"PAYLOAD C PASS\n", 15) == 15);

    return 0;
}
