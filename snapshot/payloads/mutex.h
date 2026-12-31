#ifndef PAYLOAD_MUTEX_H
#define PAYLOAD_MUTEX_H
#include "support.h"
THREAD_ENTRY(mutex_worker) {
    for (unsigned i = 0; i < 100; ++i) {
        check(gultall_mutex_lock(argument) == 0);
        uint64_t value = WORD(0x600008);
        delay(1000);
        WORD(0x600008) = value + 1;
        check(gultall_mutex_unlock(argument) == 0);
    }
    return 42;
}
static void mutex_demo(void) {
    WORD(0x600008) = 0;
    uint64_t mutex = new_mutex(), handles[8];
    check(gultall_mutex_lock(mutex) == 0);
    check(gultall_mutex_try_lock(mutex) == -35);
    for (unsigned i = 0; i < 8; ++i) handles[i] = spawn(mutex_worker_entry, mutex);
    delay(4000000);
    check(gultall_mutex_unlock(mutex) == 0);
    for (unsigned i = 0; i < 8; ++i) {
        check(gultall_thread_join(handles[i]) == 42);
        check(gultall_handle_close(handles[i]) == 0);
    }
    check(WORD(0x600008) == 800);
    check(gultall_handle_close(mutex) == 0);
    check(gultall_mutex_try_lock(mutex) == -9);
    static const char message[] = "\nMUTEX: threads=8 counter=800 joined=8 PASS\n";
    gultall_console_write((uint64_t)message, sizeof(message)-1);
}
#endif
