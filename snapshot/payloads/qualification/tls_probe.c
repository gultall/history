#include "../lib/gultall.h"

static uint64_t fs_load(uintptr_t offset) {
    uint64_t value;
    __asm__ volatile("movq %%fs:(%1), %0" : "=r"(value) : "r"(offset) : "memory");
    return value;
}

static int exercise(uint64_t marker) {
    uint64_t slot = marker;
    if (gultall_tcb_set((uintptr_t)&slot) || fs_load(0) != marker)
        return 1;
    if (gultall_tcb_set(UINTPTR_MAX) != -22 || gultall_tcb_set(1) != -22
        || gultall_tcb_set(0x600000000000) != -22 || fs_load(0) != marker)
        return 2;

    // Leave several timer intervals for preemption or migration while the
    // other threads own different FS bases.
    uint64_t start = gultall_monotonic_time();
    do {
        if (fs_load(0) != marker)
            return 3;
    } while (gultall_monotonic_time() - start < 100000000);

    if (gultall_tcb_set(0) || fs_load((uintptr_t)&slot) != marker)
        return 4;
    return 0;
}

__attribute__((used)) static _Noreturn void run_worker(uint64_t marker) {
    // With a fresh base of zero, FS-relative access at an ordinary address
    // reads the same object as an unprefixed load.
    uint64_t slot = marker;
    if (fs_load((uintptr_t)&slot) != marker)
        gultall_thread_exit(5);
    gultall_thread_exit(exercise(marker));
}

__attribute__((naked)) static void worker(void) {
    __asm__ volatile("call run_worker\nud2");
}

int payload_main(const gultall_startup *startup) {
    (void)startup;
    uint64_t slot = UINT64_C(0x1122334455667788);
    enum { WORKERS = 8 };
    uint64_t handles[WORKERS];
    if (gultall_tcb_set((uintptr_t)&slot))
        return 1;
    for (unsigned i = 0; i < WORKERS; ++i) {
        gultall_thread_desc desc = {sizeof(desc), 1, 0, (uintptr_t)worker, i + 1, 8192};
        int64_t handle = gultall_thread_create((uintptr_t)&desc);
        if (handle < 0)
            return 2;
        handles[i] = handle;
    }
    for (unsigned i = 0; i < WORKERS; ++i) {
        if (gultall_thread_join(handles[i]) || gultall_handle_close(handles[i])
            || fs_load(0) != slot)
            return 3;
    }
    if (gultall_tcb_set(0) || fs_load((uintptr_t)&slot) != slot)
        return 4;
    static const char pass[] = "M41A NATIVE TLS PASS\n";
    return gultall_stdout_write(pass, sizeof(pass) - 1) != sizeof(pass) - 1;
}
