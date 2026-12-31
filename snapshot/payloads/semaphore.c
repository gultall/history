#include "semaphore.h"
THREAD_ENTRY(waiter) {
    check(gultall_semaphore_acquire(argument) == 0);
    return 71;
}
int payload_main(const gultall_startup *startup __attribute__((unused))) {
    check(gultall_semaphore_create(0) == -14);
    gultall_semaphore_desc d = {40, 1, 0, 0, 0};
    check(gultall_semaphore_create((uint64_t)&d) == -22);
    d.maximum = 1; d.initial = 2;
    check(gultall_semaphore_create((uint64_t)&d) == -22);
    d.initial = 0; d.flags = 1;
    check(gultall_semaphore_create((uint64_t)&d) == -95);
    d.flags = 0; d.size = 32;
    check(gultall_semaphore_create((uint64_t)&d) == -22);
    d.size = 40; d.version = 2;
    check(gultall_semaphore_create((uint64_t)&d) == -22);
    uint64_t mutex = new_mutex();
    check(gultall_semaphore_acquire(mutex) == -9);
    check(gultall_semaphore_release(mutex) == -9);
    check(gultall_handle_close(mutex) == 0);
    uint64_t sem = new_semaphore(UINT64_MAX, UINT64_MAX);
    check(gultall_semaphore_release(sem) == -75);
    check(gultall_semaphore_acquire(sem) == 0);
    check(gultall_semaphore_release(sem) == 0);
    check(gultall_semaphore_release(sem) == -75);
    check(gultall_mutex_lock(sem) == -9);
    check(gultall_handle_close(sem) == 0);
    check(gultall_semaphore_acquire(sem) == -9);
    check(gultall_semaphore_release(sem) == -9);
    sem = new_semaphore(0, 1);
    uint64_t handles[8];
    for (unsigned i = 0; i < 8; ++i) {
        handles[i] = spawn(waiter_entry, sem);
        /* Observation waits until this acquisition is registered; no guest
         * synchronization is performed by the hook. */
        hook(0x139, i+1);
    }
    /* Test-only alias exercises close after lookup has pinned the object. */
    int64_t alias = hook(0x13a, sem); check(alias > 0);
    check(gultall_handle_close(sem) == 0);
    for (unsigned i = 0; i < 8; ++i) {
        check(gultall_semaphore_release(alias) == 0);
        check(gultall_thread_join(handles[i]) == 71);
        check(gultall_handle_close(handles[i]) == 0);
    }
    check(gultall_semaphore_release(alias) == 0);
    check(gultall_semaphore_release(alias) == -75);
    check(gultall_semaphore_acquire(alias) == 0);
    check(gultall_handle_close(alias) == 0);
    semaphore_demo();
    hook(0x13b, 0);

    return 0;
}
