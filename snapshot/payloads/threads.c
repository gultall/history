#include "support.h"
#ifdef M6_COUNTER
#include "mutex.h"
THREAD_ENTRY(owner_death) {
    check(gultall_mutex_lock(argument) == 0);
    return 99;
}
#elif defined(M6_GRANT)
THREAD_ENTRY(grant_waiter) {
    check(gultall_mutex_lock(argument) == 0);
    hook(0x138, 0); fail();
}
#elif defined(M6_CLOSE)
THREAD_ENTRY(close_waiter) {
    check(gultall_mutex_try_lock(argument) == -16);
    check(gultall_mutex_unlock(argument) == -1);
    check(gultall_mutex_lock(argument) == -130);
    hook(0x130, 0);
    return 0;
}
#elif defined(M6_SHARED)
THREAD_ENTRY(shared_worker) {
    uint64_t base = WORD(0x600020);
    WORD(base+argument*8) = argument;
    __atomic_fetch_add((uint64_t *)0x600030, 1, __ATOMIC_SEQ_CST);
    while (__atomic_load_n((uint64_t *)0x600038, __ATOMIC_ACQUIRE) != 1) pause_cpu();
    check(WORD(base+argument*8) == 0);
    WORD(base+argument*8) = argument;
    return 0;
}
#elif defined(M6_CANCEL)
THREAD_ENTRY(blocked) {
    gultall_mutex_lock(argument); fail();
}
THREAD_ENTRY(vm_owner) {
    (void)argument;
    int64_t mode = hook(0x132, 0);
    if (mode == 6) gultall_console_write(WORD(0x600020), 1);
    else if (mode == 3) { hook(0x137, 0); WORD(WORD(0x600040)) = 1; }
    else if (mode == 2) gultall_release(WORD(0x600020), 4096);
    else gultall_allocate(0, 2097152, 3);
    fail();
}
THREAD_ENTRY(vm_waiter) {
    (void)argument;
    int64_t mode = hook(0x133, 0);
    if (mode == 6) gultall_release(WORD(0x600020), 4096);
    else if (mode == 3) spin();
    else gultall_reserve(4096);
    fail();
}
#endif
int payload_main(const gultall_startup *startup __attribute__((unused))) {
#ifdef M6_COUNTER
    mutex_demo();
    gultall_mutex_desc d = {32, 1, 1, 0};
    check(gultall_mutex_create((uint64_t)&d) == -95);
    d.size = 31; check(gultall_mutex_create((uint64_t)&d) == -22);
    check(gultall_mutex_create(0) == -14);
    uint64_t mutex = new_mutex();
    check(gultall_thread_join(mutex) == -9);
    check(gultall_mutex_unlock(mutex) == -1);
    uint64_t thread = spawn(owner_death_entry, mutex);
    check(gultall_mutex_try_lock(thread) == -9);
    check(gultall_thread_join(thread) == 99);
    check(gultall_thread_join(thread) == 99);
    check(gultall_mutex_lock(mutex) == -130);
    check(gultall_mutex_try_lock(mutex) == -130);
    check(gultall_handle_close(thread) == 0);
    check(gultall_handle_close(mutex) == 0);
    mutex = new_mutex();
    check(gultall_mutex_lock(mutex) == 0);
    check(gultall_handle_close(mutex) == 0);
    hook(0x130, 0);
    gultall_thread_exit(0);
#elif defined(M6_GRANT)
    uint64_t mutex = new_mutex();
    check(gultall_mutex_lock(mutex) == 0);
    spawn(grant_waiter_entry, mutex);
    hook(0x136, 0);
    check(gultall_mutex_unlock(mutex) == 0);
    spin();
#elif defined(M6_CLOSE)
    uint64_t mutex = new_mutex();
    check(gultall_mutex_lock(mutex) == 0);
    uint64_t thread = spawn(close_waiter_entry, mutex);
    check(gultall_handle_close(thread) == 0);
    hook(0x136, 0);
    check(gultall_handle_close(mutex) == 0);
    gultall_thread_exit(0);
#elif defined(M6_SHARED)
    int64_t base = gultall_allocate_demand(0, 4096, 3); check(base > 0);
    WORD(0x600020) = base;
    hook(0x134, base);
    uint64_t handles[8];
    for (unsigned i = 0; i < 8; ++i) handles[i] = spawn(shared_worker_entry, i);
    while (__atomic_load_n((uint64_t *)0x600030, __ATOMIC_ACQUIRE) != 8) pause_cpu();
    hook(0x135, base);
    check(gultall_release(base, 4096) == 0);
    check(gultall_reserve(4096) == base);
    int64_t other = gultall_allocate(0, 4096, 3); check(other > 0);
    WORD(other) = 1234567;
    check(gultall_allocate(base, 4096, 3) == base);
    __atomic_store_n((uint64_t *)0x600038, 1, __ATOMIC_RELEASE);
    for (unsigned i = 0; i < 8; ++i) {
        check(gultall_thread_join(handles[i]) == 0);
        check(WORD(base+i*8) == i);
        check(gultall_handle_close(handles[i]) == 0);
    }
    check(WORD(other) == 1234567);
    check(gultall_release(base, 4096) == 0);
#elif defined(M6_CANCEL)
    int64_t demand = gultall_allocate_demand(0, 4096, 3); check(demand > 0);
    WORD(0x600040) = demand;
    int64_t base = gultall_allocate(0, 4096, 3); check(base > 0);
    WORD(0x600020) = base;
    uint64_t mutex = new_mutex();
    check(gultall_mutex_lock(mutex) == 0);
    spawn(blocked_entry, mutex); spawn(vm_owner_entry, mutex); spawn(vm_waiter_entry, mutex);
    hook(0x131, 0);
    spin();
#endif

    return 0;
}
