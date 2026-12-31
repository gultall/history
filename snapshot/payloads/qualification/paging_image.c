#include "../support.h"

#ifndef IMAGE_VALUE
#define IMAGE_VALUE 17
#endif

__attribute__((section(".late"), aligned(4096)))
static const unsigned char probe = IMAGE_VALUE;
__attribute__((section(".fail"), aligned(4096)))
static const unsigned char fault_probe = 31;
__attribute__((section(".disk_io"), aligned(4096)))
static const unsigned char disk_io_probe = 37;
__attribute__((section(".cancel"), aligned(4096), noinline))
static int execute_late(void) {
    __asm__ volatile ("" ::: "memory");
    return IMAGE_VALUE;
}
static volatile unsigned char zero_fill[8192];
__attribute__((aligned(4096)))
static volatile unsigned char pipe_fill[4096];

static unsigned readers;

static int pipe_lazy_read(void) {
    gultall_pipe_ends ends = {0, 0};
    if (gultall_pipe_create(&ends) != 0)
        return 88;
    static const char msg[] = "pipe-lazy-ok";
    gultall_fs_io_desc w = {sizeof w, 1, 0, ends.write, (uint64_t)msg, sizeof msg - 1, 0};
    if (gultall_fs_write((uint64_t)&w) != (int64_t)(sizeof msg - 1))
        return 89;
    if (gultall_handle_close(ends.write) != 0)
        return 90;
    // Failure atomicity: reading into a read-only ELF page must fail with -14
    // without consuming buffered bytes.
    gultall_fs_io_desc bad = {sizeof bad, 1, 0, ends.read, (uint64_t)&probe, 4, 0};
    if (gultall_fs_read((uint64_t)&bad) != -14)
        return 91;
    // Reading directly into an untouched lazy BSS page must populate it without
    // holding the pipe spinlock, then preserve EOF on the following read.
    gultall_fs_io_desc r = {sizeof r, 1, 0, ends.read, (uint64_t)pipe_fill, sizeof msg - 1, 0};
    if (gultall_fs_read((uint64_t)&r) != (int64_t)(sizeof msg - 1))
        return 92;
    for (unsigned i = 0; i < sizeof msg - 1; ++i) {
        if (pipe_fill[i] != (unsigned char)msg[i])
            return 93;
    }
    if (gultall_fs_read((uint64_t)&r) != 0)
        return 94;
    if (gultall_handle_close(ends.read) != 0)
        return 95;
    return 0;
}

THREAD_ENTRY(read_late) {
    (void)argument;
    __atomic_fetch_add(&readers, 1, __ATOMIC_ACQ_REL);
    while (__atomic_load_n(&readers, __ATOMIC_ACQUIRE) != 2)
        pause_cpu();
    return *(volatile const unsigned char *)&probe;
}

static int shared_fill(void) {
    gultall_thread_desc thread = {
        sizeof thread, 1, 0, (uint64_t)read_late_entry, 0, 4 * 4096,
    };
    int64_t a = gultall_thread_create((uint64_t)&thread);
    int64_t b = gultall_thread_create((uint64_t)&thread);
    if (a <= 0 || b <= 0)
        return 85;
    if (gultall_thread_join(a) != IMAGE_VALUE || gultall_thread_join(b) != IMAGE_VALUE)
        return 86;
    if (gultall_handle_close(a) != 0 || gultall_handle_close(b) != 0)
        return 87;
    return IMAGE_VALUE;
}

int payload_main(const gultall_startup *startup) {
    const char *const *args = (const char *const *)startup->argv;
    char mode = startup->argc > 1 ? args[1][0] : 'n';
    if (mode == 'v')
        return execute_late();
    if (startup->grant_count) {
        if (startup->grant_count != 2 ||
            gultall_semaphore_release(gultall_grant(startup, 0)) != 0 ||
            gultall_semaphore_acquire(gultall_grant(startup, 1)) != 0)
            return 80;
    }
    // The first BSS page is still untouched when passed to a resident-output call.
    static const char path[] = "/etc/version.jsonc";
    gultall_fs_open_desc open = {sizeof open, 1, 0, (uint64_t)path, sizeof path - 1,
                                    GULTALL_FS_READ};
    int64_t file = gultall_fs_open((uint64_t)&open);
    if (file <= 0)
        return 82;
    gultall_fs_io_desc read = {sizeof read, 1, 0, file, (uint64_t)zero_fill, 1, 0};
    if (gultall_fs_read((uint64_t)&read) != 1 || gultall_handle_close(file) != 0 ||
        zero_fill[0] != '{')
        return 83;
    if (mode == 't')
        return shared_fill();
    if (mode == 'p') {
        int err = pipe_lazy_read();
        return err ? err : IMAGE_VALUE;
    }
    if (mode == 'i')
        return *(volatile const unsigned char *)&disk_io_probe;
    if (zero_fill[8191] != 0)
        return 81;
    zero_fill[8191] = 1;
    if (mode == 'w')
        *(volatile unsigned char *)((uint64_t)&probe) = 1;
    if (mode == 'x')
        ((void (*)(void))((uint64_t)&probe))();
    unsigned value = *(volatile const unsigned char *)&probe;
    if (mode == 'f')
        return *(volatile const unsigned char *)&fault_probe;
    return value;
}
