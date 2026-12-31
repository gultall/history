/* Hosted probe, compiled and run inside the installed guest. */
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdint.h>
#include <spawn.h>
#include <signal.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#include "gultall.h"

enum { PAGE = 4096, OFFSET = PAGE, FILE_SIZE = 2 * PAGE + 23 };
typedef _Atomic unsigned char byte;
extern char **environ;

#define CHECK(expr) do { \
    if (!(expr)) { \
        fprintf(stderr, "line %d: %s, errno=%d\n", __LINE__, #expr, errno); \
        exit(1); \
    } \
} while (0)

static void wait_for(byte *page, size_t at, unsigned char value) {
    for (int i = 0; i < 2000; ++i) {
        if (atomic_load(&page[at]) == value)
            return;
        struct timespec interval = {0, 10000000};
        nanosleep(&interval, NULL);
    }
    CHECK(atomic_load(&page[at]) == value);
}

static void read_byte(int fd, off_t at, unsigned char expected) {
    unsigned char got;
    CHECK(pread(fd, &got, 1, at) == 1);
    CHECK(got == expected);
}

static byte *map(int fd, size_t size, off_t offset) {
    void *page = mmap(NULL, size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, offset);
    CHECK(page != MAP_FAILED);
    return page;
}

static void peer(void) {
    int fd = open("m46g.data", O_RDWR);
    CHECK(fd >= 0);
    byte *page = map(fd, PAGE + 23, OFFSET);
    wait_for(page, 1, 'a');
    read_byte(fd, OFFSET + 1, 'a');
    atomic_store(&page[2], 'b');
    wait_for(page, 3, 'c');
    CHECK(close(fd) == 0);
    atomic_store(&page[4], 'd');
    // Exit with live translations and with the mapping as sole handle owner.
}

static void executable_exclusion(const char *self) {
    int fd = open(self, O_RDWR);
    CHECK(fd >= 0);
    CHECK(mmap(NULL, PAGE, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0) == MAP_FAILED
          && errno == ETXTBSY);
    CHECK(close(fd) == 0);

    fd = open("./m46g-exec", O_RDWR);
    CHECK(fd >= 0);
    byte *page = map(fd, PAGE, 0);
    CHECK(atomic_load(page) == 0x7f);
    char *const argv[] = {"./m46g-exec", "x", NULL};
    pid_t pid;
    CHECK(posix_spawn(&pid, argv[0], NULL, NULL, argv, environ) == ETXTBSY);
    CHECK(munmap(page, PAGE) == 0);
    CHECK(close(fd) == 0);
    // A cached page may still await the volume worker after unmap.
    int result;
    for (int i = 0; i < 200; ++i) {
        result = posix_spawn(&pid, argv[0], NULL, NULL, argv, environ);
        if (result != ETXTBSY)
            break;
        struct timespec interval = {0, 10000000};
        nanosleep(&interval, NULL);
    }
    CHECK(result == 0);
    int status;
    CHECK(waitpid(pid, &status, 0) == pid && WIFEXITED(status) && WEXITSTATUS(status) == 0);
}

static void unlinked_mapping(void) {
    int fd = open("m46g.unlinked", O_CREAT | O_EXCL | O_RDWR, 0600);
    CHECK(fd >= 0 && ftruncate(fd, PAGE) == 0);
    byte *page = map(fd, PAGE, 0);
    CHECK(unlink("m46g.unlinked") == 0);
    CHECK(close(fd) == 0);
    atomic_store(page, 'u');
    CHECK(msync(page, PAGE, MS_SYNC) == 0);
    CHECK(atomic_load(page) == 'u');
    CHECK(munmap(page, PAGE) == 0);
    CHECK(open("m46g.unlinked", O_RDONLY) == -1 && errno == ENOENT);
}

static void exhaust_space(int fd, int witness, off_t at) {
    static char zeros[16 * PAGE];
    const size_t batches[] = {sizeof zeros, PAGE};
    for (size_t i = 0; i < sizeof batches / sizeof *batches; ++i) {
        for (;;) {
            ssize_t written = pwrite(fd, zeros, batches[i], at);
            if (written < 0) {
                CHECK(errno == ENOSPC);
                break;
            }
            CHECK(written > 0 && at < 64 * 1024 * 1024);
            at += written;
        }
    }
    CHECK(pwrite(witness, "!", 1, PAGE) == -1 && errno == ENOSPC);
}

static void fill_and_unlink(int witness, int exit_mapped) {
    int fd = open("m46g.full", O_CREAT | O_EXCL | O_RDWR, 0600);
    CHECK(fd >= 0 && ftruncate(fd, PAGE) == 0);
    exhaust_space(fd, witness, PAGE);
    byte *page = map(fd, PAGE, 0);
    CHECK(atomic_load(page) == 0);
    atomic_store(page, 'x');
    CHECK(msync(page, PAGE, MS_SYNC) == -1 && errno == ENOSPC);
    CHECK(munmap(page, PAGE) == 0 && close(fd) == 0);

    // A linked file retains the failed store even between opens.
    fd = open("m46g.full", O_RDWR);
    CHECK(fd >= 0);
    read_byte(fd, 0, 'x');
    page = map(fd, PAGE, 0);
    CHECK(unlink("m46g.full") == 0);
    CHECK(msync(page, PAGE, MS_SYNC) == -1 && errno == ENOSPC);
    CHECK(munmap(page, PAGE) == 0);
    read_byte(fd, 0, 'x');
    CHECK(pwrite(witness, "!", 1, PAGE) == -1 && errno == ENOSPC);
    if (exit_mapped) {
        page = map(fd, PAGE, 0);
        CHECK(atomic_load(page) == 'x');
        atomic_store(page, 'y');
        CHECK(close(fd) == 0);
        // Exit with an unlinked, resident mapping and no open file descriptor.
    } else {
        CHECK(close(fd) == 0);
    }
}

static int64_t sync_native_result(const char *path, size_t length) {
    gultall_fs_open_desc open_file = {
        sizeof(open_file), 1, 0, (uintptr_t)path, length, GULTALL_FS_WRITE
    };
    int64_t handle = gultall_fs_open((uintptr_t)&open_file);
    CHECK(handle > 0);
    int64_t result = gultall_fsync(handle);
    CHECK(gultall_handle_close(handle) == 0);
    return result;
}

#define SYNC(path) sync_native_result(path, sizeof(path) - 1)

static void full_volume(const char *self) {
    for (int exit_mapped = 0; exit_mapped <= 1; ++exit_mapped) {
        int witness = open("m46g.witness", O_CREAT | O_EXCL | O_RDWR, 0600);
        CHECK(witness >= 0 && write(witness, "ready", 5) == 5);
        if (exit_mapped) {
            char *const argv[] = {(char *)self, "child-full", NULL};
            pid_t pid;
            int status;
            CHECK(posix_spawn(&pid, self, NULL, NULL, argv, environ) == 0);
            CHECK(waitpid(pid, &status, 0) == pid && WIFEXITED(status) && WEXITSTATUS(status) == 0);
        } else {
            fill_and_unlink(witness, 0);
        }
        ssize_t written = -1;
        for (int i = 0; i < 100; ++i) {
            written = pwrite(witness, "Y", 1, PAGE);
            if (written == 1)
                break;
            CHECK(written == -1 && errno == ENOSPC);
            struct timespec interval = {0, 100000000};
            nanosleep(&interval, NULL);
        }
        // The witness already has an allocated first block, so record a
        // failed reclaim even when diagnostics cannot allocate space.
        if (written != 1)
            CHECK(pwrite(witness, "stuck", 5, 0) == 5);
        CHECK(written == 1);
        CHECK(SYNC("m46g.witness") == 0);
        read_byte(witness, PAGE, 'Y');
        CHECK(close(witness) == 0 && unlink("m46g.witness") == 0);
    }
}

static void shrink_full_volume(const char *path, off_t size) {
    int witness = open("m46g.witness", O_CREAT | O_EXCL | O_RDWR, 0600);
    CHECK(witness >= 0 && write(witness, "ready", 5) == 5);
    int fd = open(path, O_CREAT | O_EXCL | O_RDWR, 0600);
    CHECK(fd >= 0 && ftruncate(fd, 2 * PAGE) == 0);
    exhaust_space(fd, witness, 2 * PAGE);
    byte *page = map(fd, 2 * PAGE, 0);
    atomic_store(&page[0], 'a');
    atomic_store(&page[71], 'b');
    atomic_store(&page[PAGE], 'c');
    CHECK(gultall_msync((uintptr_t)page, 2 * PAGE, GULTALL_MS_SYNC) == -ENOSPC);
    CHECK(munmap(page, 2 * PAGE) == 0 && close(fd) == 0);
    CHECK(SYNC("m46g.witness") == -ENOSPC);
    if (size == 0) {
        CHECK(gultall_local_power_request(GULTALL_POWER_SHUTDOWN) == -ENOSPC);
        CHECK(gultall_local_power_force(GULTALL_POWER_SHUTDOWN) == -ENOSPC);
    }
    fd = open(path, O_RDWR);
    CHECK(fd >= 0);
    read_byte(fd, 0, 'a');
    read_byte(fd, PAGE, 'c');
    int result = ftruncate(fd, size);
    if (result == -1)
        CHECK(pwrite(witness, "shrink failed", 13, 0) == 13);
    CHECK(result == 0);
    struct stat st;
    CHECK(fstat(fd, &st) == 0 && st.st_size == size);
    if (size != 0) {
        read_byte(fd, 0, 'a');
        page = map(fd, size, 0);
        CHECK(atomic_load(&page[0]) == 'a' && atomic_load(&page[71]) == 0);
        CHECK(munmap(page, PAGE) == 0);
    }
    CHECK(SYNC("m46g.witness") == 0);
    CHECK(pwrite(witness, "Y", 1, PAGE) == 1);
    CHECK(ftruncate(fd, 2 * PAGE) == 0);
    read_byte(fd, 0, size == 0 ? 0 : 'a');
    read_byte(fd, 71, 0);
    read_byte(fd, PAGE, 0);
    CHECK(SYNC("m46g.witness") == 0);
    CHECK(close(fd) == 0 && close(witness) == 0 && unlink("m46g.witness") == 0);
}

static void unmount_full_volume(void) {
    static const char volume[] = "/mnt/m46g";
    static const char path[] = "/mnt/m46g/mapped";
    static const char device[] = "/dev/vd1p1";
    gultall_fs_open_desc open_part = {
        sizeof(open_part), 1, 0, (uintptr_t)device, sizeof(device) - 1, GULTALL_FS_CONTROL
    };
    int64_t part = gultall_fs_open((uintptr_t)&open_part);
    CHECK(part > 0);
    gultall_disk_request request = {
        sizeof(request), 1, 0, 0, 0, (uintptr_t)volume, sizeof(volume) - 1
    };
    CHECK(gultall_disk_ioctl(part, GULTALL_DISK_MOUNT_PATH, &request) == 0);
    request.buffer = request.length = 0;
    int witness = open("/mnt/m46g/witness", O_CREAT | O_EXCL | O_RDWR, 0600);
    CHECK(witness >= 0 && write(witness, "ready", 5) == 5);
    int fd = open(path, O_CREAT | O_EXCL | O_RDWR, 0600);
    CHECK(fd >= 0 && ftruncate(fd, PAGE) == 0);
    exhaust_space(fd, witness, PAGE);
    byte *page = map(fd, PAGE, 0);
    atomic_store(page, 'u');
    CHECK(munmap(page, PAGE) == 0 && close(fd) == 0 && close(witness) == 0);
    CHECK(gultall_disk_ioctl(part, GULTALL_DISK_UNMOUNT, &request) == -ENOSPC);
    fd = open(path, O_RDWR);
    CHECK(fd >= 0);
    read_byte(fd, 0, 'u');
    CHECK(ftruncate(fd, 0) == 0 && close(fd) == 0);
    CHECK(gultall_disk_ioctl(part, GULTALL_DISK_UNMOUNT, &request) == 0);
    CHECK(gultall_handle_close(part) == 0);
}

// Both children keep storing into a page while the parent changes EOF.
static void store_until_eof(int slot) {
    int fd = open("m46h.live", O_RDWR);
    CHECK(fd >= 0);
    byte *page = map(fd, 2 * PAGE, 0);
    CHECK(close(fd) == 0);
    atomic_store(&page[PAGE + slot], 'a' + slot);
    atomic_store(&page[slot], 'r');
    wait_for(page, 2, '!');
    atomic_store(&page[4 + slot], 'y');
    for (;;)
        atomic_store(&page[PAGE + slot], 'a' + slot);
}

static void live_resize(void) {
    int fd = open("m46h.live", O_CREAT | O_EXCL | O_RDWR, 0600);
    CHECK(fd >= 0);
    byte *page = map(fd, 3 * PAGE, 0);
    struct stat st;
    CHECK(fstat(fd, &st) == 0 && st.st_size == 0);
    CHECK(msync(page, 3 * PAGE, MS_SYNC) == 0);
    CHECK(ftruncate(fd, 2 * PAGE) == 0);
    CHECK(atomic_load(&page[PAGE]) == 0);
    pid_t children[2];
    for (int i = 0; i < 2; ++i) {
        char *const args[] = {"./m46g-peer", i ? "1" : "0", NULL};
        CHECK(posix_spawn(&children[i], args[0], NULL, NULL, args, environ) == 0);
    }
    wait_for(page, 0, 'r');
    wait_for(page, 1, 'r');
    CHECK(pwrite(fd, "!", 1, 2) == 1);
    wait_for(page, 4, 'y');
    wait_for(page, 5, 'y');
    for (int i = 0; i < 8; ++i) {
        CHECK(pwrite(fd, "z", 1, PAGE + 3) == 1);
        read_byte(fd, PAGE + (i & 1), 'a' + (i & 1));
        CHECK(atomic_load(&page[PAGE + 3]) == 'z');
    }
    CHECK(ftruncate(fd, 17) == 0);
    for (int i = 0; i < 2; ++i) {
        int status;
        CHECK(waitpid(children[i], &status, 0) == children[i]);
        CHECK(WIFSIGNALED(status) && WTERMSIG(status) == SIGSEGV);
    }
    atomic_store(&page[20], 'x');
    // The hosted open subset does not expose O_APPEND. Exercise native append.
    gultall_fs_open_desc desc = {
        sizeof(desc), 1, GULTALL_FS_APPEND, (uintptr_t)"m46h.live",
        sizeof("m46h.live") - 1, GULTALL_FS_WRITE
    };
    int64_t append = gultall_fs_open((uintptr_t)&desc);
    CHECK(append > 0);
    gultall_fs_io_desc io = {sizeof(io), 1, 0, append, (uintptr_t)"A", 1, 0};
    CHECK(gultall_fs_write((uintptr_t)&io) == 1);
    CHECK(gultall_handle_close(append) == 0);
    CHECK(atomic_load(&page[17]) == 'A');
    CHECK(ftruncate(fd, 3 * PAGE) == 0);
    for (int i = 18; i < 3 * PAGE; ++i)
        CHECK(atomic_load(&page[i]) == 0);
    CHECK(munmap(page + PAGE, PAGE) == 0);
    atomic_store(&page[2 * PAGE], 'v');
    CHECK(msync(page + 2 * PAGE, PAGE, MS_SYNC) == 0);
    CHECK(munmap(page, 3 * PAGE) == 0);
    CHECK(close(fd) == 0 && unlink("m46h.live") == 0);
}

static void mapped_pressure(void) {
    // More than 1/1024 of the installed 1 GiB guest.
    enum { PAGES = 300 };
    int fd = open("m46h.pressure", O_CREAT | O_EXCL | O_RDWR, 0600);
    CHECK(fd >= 0 && ftruncate(fd, PAGE * PAGES) == 0);
    byte *page = map(fd, PAGE * PAGES, 0);
    atomic_store(page, 'p');
    for (int i = 1; i < PAGES; ++i)
        CHECK(atomic_load(&page[i * PAGE]) == 0);
    CHECK(atomic_load(page) == 'p');
    CHECK(munmap(page, PAGE * PAGES) == 0);
    CHECK(ftruncate(fd, 0) == 0 && close(fd) == 0 && unlink("m46h.pressure") == 0);
}

static void exercise(const char *self) {
    int fd = open("m46g.data", O_CREAT | O_EXCL | O_RDWR, 0600);
    CHECK(fd >= 0);
    CHECK(ftruncate(fd, FILE_SIZE) == 0);
    int ro = open("m46g.data", O_RDONLY);
    CHECK(ro >= 0);
    CHECK(mmap(NULL, 1, PROT_READ | PROT_WRITE, MAP_SHARED, ro, OFFSET) == MAP_FAILED
          && errno == EACCES);
    CHECK(close(ro) == 0);
    CHECK(fchmod(fd, 0400) == 0);
    CHECK(mmap(NULL, 1, PROT_READ | PROT_WRITE, MAP_SHARED, fd, OFFSET) == MAP_FAILED
          && errno == EACCES);
    CHECK(fchmod(fd, 0600) == 0);
    CHECK(mmap(NULL, PAGE, PROT_READ | PROT_WRITE, MAP_SHARED, fd, OFFSET + 1) == MAP_FAILED
          && errno == EINVAL);
    byte *future = map(fd, PAGE, 4 * PAGE);
    CHECK(munmap(future, PAGE) == 0);
    CHECK(mmap(NULL, 1, PROT_READ | PROT_WRITE | PROT_EXEC, MAP_SHARED, fd, OFFSET) == MAP_FAILED
          && errno == EINVAL);

    byte *page = map(fd, PAGE + 23, OFFSET);
    CHECK(close(fd) == 0);
    atomic_store(&page[1], 'a');
    atomic_store(&page[PAGE + 22], 'e');
    CHECK(atomic_load(&page[PAGE + 23]) == 0);
    atomic_store(&page[PAGE + 23], 't');
    CHECK(msync(page + 1, PAGE, MS_SYNC) == -1 && errno == EINVAL);
    CHECK(msync((void *)page, PAGE, MS_ASYNC) == -1 && errno == EINVAL);
    CHECK(mprotect((void *)page, PAGE, PROT_READ | PROT_EXEC) == -1 && errno == EACCES);
    CHECK(mprotect((void *)page, PAGE, PROT_NONE) == 0);
    CHECK(mprotect((void *)page, PAGE, PROT_READ | PROT_WRITE) == 0);
    CHECK(atomic_load(&page[1]) == 'a');

    char *const argv[] = {"./m46g-peer", "b", NULL};
    pid_t pid;
    CHECK(posix_spawn(&pid, argv[0], NULL, NULL, argv, environ) == 0);
    wait_for(page, 2, 'b');
    fd = open("m46g.data", O_RDWR);
    CHECK(fd >= 0);
    read_byte(fd, OFFSET + 2, 'b');
    CHECK(pwrite(fd, "c", 1, OFFSET + 3) == 1);
    CHECK(atomic_load(&page[3]) == 'c');
    CHECK(pwrite(fd, "!", 1, FILE_SIZE + 1) == 1);
    CHECK(atomic_load(&page[PAGE + 23]) == 0 && atomic_load(&page[PAGE + 24]) == '!');
    CHECK(ftruncate(fd, FILE_SIZE) == 0);
    CHECK(atomic_load(&page[PAGE + 24]) == 0);
    wait_for(page, 4, 'd');
    int status;
    CHECK(waitpid(pid, &status, 0) == pid && WIFEXITED(status) && WEXITSTATUS(status) == 0);
    CHECK(msync((void *)page, PAGE + 23, MS_SYNC) == 0);
    CHECK(munmap(page + PAGE, PAGE) == 0);
    CHECK(ftruncate(fd, FILE_SIZE + 1) == 0);
    CHECK(munmap(page, PAGE) == 0);
    CHECK(ftruncate(fd, FILE_SIZE + 1) == 0);
    CHECK(close(fd) == 0);
    executable_exclusion(self);
    unlinked_mapping();
}

static int64_t control(uint64_t number, uint64_t a, uint64_t b, uint64_t c) {
    __asm__ volatile ("syscall" : "+a"(number) : "D"(a), "S"(b), "d"(c)
                      : "rcx", "r11", "memory", "cc");
    return (int64_t)number;
}

static atomic_bool writer_ready;

static void wait_for_snapshot(void) {
    // Reach this point before the syncing thread can take the volume writer.
    // An executable page fault during thread startup could need that gate.
    while (control(0x16b, 3, 0, 0) == 0) {
        atomic_store(&writer_ready, 1);
        __asm__ volatile ("pause");
    }
}

static void await_writer(void) {
    while (!atomic_load(&writer_ready)) {
        struct timespec delay = {0, 1000000};
        nanosleep(&delay, NULL);
    }
}

static void *during_sync(void *mapping) {
    byte *page = mapping;
    wait_for_snapshot();
    atomic_store(&page[0], 'y');
    CHECK(control(0x16b, 1, 0, 0) == 0);
    return NULL;
}

static void *fail_during_sync(void *unused) {
    (void)unused;
    wait_for_snapshot();
    CHECK(control(0x163, 22, 1, 0) == 0);
    CHECK(control(0x16b, 1, 0, 0) == 0);
    return NULL;
}

static void shrink_rollback(void) {
    int fd = open("m46g.rollback", O_CREAT | O_EXCL | O_RDWR, 0600);
    CHECK(fd >= 0 && ftruncate(fd, 2 * PAGE) == 0);
    byte *page = map(fd, 2 * PAGE, 0);
    atomic_store(&page[0], 'a');
    atomic_store(&page[71], 'b');
    atomic_store(&page[PAGE], 'c');
    CHECK(control(0x16b, 11, 23, 0) == 0);
    CHECK(ftruncate(fd, 23) == -1 && errno == ENOMEM);
    struct stat st;
    CHECK(fstat(fd, &st) == 0 && st.st_size == 2 * PAGE);
    read_byte(fd, 0, 'a');
    read_byte(fd, 71, 'b');
    read_byte(fd, PAGE, 'c');
    CHECK(atomic_load(&page[PAGE]) == 'c');
    CHECK(ftruncate(fd, 23) == 0);
    CHECK(munmap(page, 2 * PAGE) == 0);
    CHECK(SYNC("m46g.rollback") == 0);
    CHECK(close(fd) == 0 && unlink("m46g.rollback") == 0);
}

static void instrumented(void) {
    enum { TRACE_PAGES = 132 };
    int fd = open("m46g.trace", O_CREAT | O_EXCL | O_RDWR, 0600);
    CHECK(fd >= 0 && ftruncate(fd, TRACE_PAGES * PAGE) == 0);
    CHECK(control(0x16b, 8, 0, 1) == 0);
    void *trace_base = (void *)UINT64_C(0x10000000000);
    const volatile unsigned char *trace = mmap(trace_base, TRACE_PAGES * PAGE, PROT_READ,
                                                MAP_PRIVATE | MAP_FIXED_NOREPLACE, fd, 0);
    CHECK((const void *)trace == trace_base);
    for (size_t i = 0; i < TRACE_PAGES; ++i)
        CHECK(trace[i * PAGE] == 0);
    CHECK(munmap((void *)trace, TRACE_PAGES * PAGE) == 0);
    CHECK(control(0x16b, 8, 0, 0) == 0);
    CHECK(close(fd) == 0);

    // Trace cache frame returns as well as translation teardown. The
    // pressure file is truncated after unmap to retire remaining cache pins.
    CHECK(control(0x16b, 8, 0, 1) == 0);
    mapped_pressure();
    CHECK(control(0x16b, 8, 0, 0) == 0);

    // Hold the volume worker while checking foreground snapshot/retry.
    CHECK(control(0x163, 19, 1, 0) == 0);
    shrink_rollback();
    fd = open("m46g.race", O_CREAT | O_EXCL | O_RDWR, 0600);
    CHECK(fd >= 0 && ftruncate(fd, 2 * PAGE) == 0);
    byte *page = map(fd, PAGE, OFFSET);
    atomic_store(&page[0], 'x');
    CHECK(control(0x16b, 9, OFFSET, 0) == 0);
    pthread_t racing;
    CHECK(pthread_create(&racing, NULL, during_sync, page) == 0);
    await_writer();
    CHECK(msync(page, PAGE, MS_SYNC) == 0);
    CHECK(pthread_join(racing, NULL) == 0);
    read_byte(fd, OFFSET, 'y');
    // A transient allocation failure must retain both the live byte and the
    // original mapping. The next call publishes the byte from the racing store.
    CHECK(control(0x163, 12, 0, 0) == 0);
    CHECK(msync(page, PAGE, MS_SYNC) == -1 && errno == ENOMEM);
    CHECK(atomic_load(&page[0]) == 'y');
    CHECK(SYNC("m46g.race") == 0);
    CHECK(munmap(page, PAGE) == 0);
    CHECK(close(fd) == 0);
    CHECK(control(0x16b, 10, 0, 0) == 0);
    // Leave the worker held. The guest driver reboots without shutdown.
}

// Start before injection and wait for the parent to confirm delayed EIO.
// Neither the program nor its working directory depends on the failed disk.
static void independent_io(void) {
    for (int i = 0; i < 3000; ++i) {
        int ready = open("/tmp/m46h.go", O_RDONLY);
        if (ready >= 0) {
            CHECK(close(ready) == 0);
            break;
        }
        CHECK(errno == ENOENT && i < 2999);
        struct timespec delay = {0, 10000000};
        nanosleep(&delay, NULL);
    }
    int fd = open("/tmp/m46h.check", O_CREAT | O_EXCL | O_RDWR, 0600);
    CHECK(fd >= 0 && write(fd, "v", 1) == 1);
    read_byte(fd, 0, 'v');
    CHECK(mmap(NULL, 1, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0) == MAP_FAILED
          && errno == EOPNOTSUPP);
    CHECK(close(fd) == 0 && unlink("/tmp/m46h.check") == 0);
}

static void delayed_error(void) {
    CHECK(control(0x163, 19, 1, 0) == 0);
    int fd = open("m46g.race", O_RDWR);
    CHECK(fd >= 0);
    CHECK(chdir("/tmp") == 0);
    char *const args[] = {"/tmp/m46g-error", "p", NULL};
    pid_t child;
    int status;
    CHECK(posix_spawn(&child, args[0], NULL, NULL, args, environ) == 0);
    byte *page = map(fd, PAGE, OFFSET);
    atomic_store(page, 'z');
    CHECK(control(0x16b, 9, OFFSET, 0) == 0);
    pthread_t injecting;
    CHECK(pthread_create(&injecting, NULL, fail_during_sync, NULL) == 0);
    await_writer();
    CHECK(msync(page, PAGE, MS_SYNC) == -1 && errno == EIO);
    CHECK(pthread_join(injecting, NULL) == 0);
    CHECK(atomic_load(page) == 'z');
    CHECK(msync(page, PAGE, MS_SYNC) == -1 && errno == EIO);
    CHECK(munmap(page, PAGE) == 0);
    CHECK(close(fd) == 0);
    int ready = open("/tmp/m46h.go", O_CREAT | O_EXCL | O_WRONLY, 0600);
    CHECK(ready >= 0 && close(ready) == 0);
    CHECK(waitpid(child, &status, 0) == child && WIFEXITED(status) && WEXITSTATUS(status) == 0);
    CHECK(control(0x16b, 10, 0, 1) == 0);
}

int main(int argc, char **argv) {
    if (argc == 1) {
        exercise(argv[0]);
        live_resize();
        mapped_pressure();
    } else if (argv[1][0] == '0' || argv[1][0] == '1') {
        store_until_eof(argv[1][0] - '0');
    } else if (argv[1][0] == 'b') {
        peer();
    } else if (argv[1][0] == 'i') {
        instrumented();
    } else if (argv[1][0] == 'p') {
        independent_io();
    } else if (argv[1][0] == 'e') {
        delayed_error();
    } else if (argv[1][0] == 'f') {
        full_volume(argv[0]);
    } else if (argv[1][0] == 't') {
        shrink_full_volume("m46g.zero", 0);
        shrink_full_volume("m46g.partial", 23);
    } else if (argv[1][0] == 'u') {
        unmount_full_volume();
    } else if (argv[1][0] == 'c') {
        int witness = open("m46g.witness", O_RDWR);
        CHECK(witness >= 0);
        fill_and_unlink(witness, 1);
        CHECK(close(witness) == 0);
    } else if (argv[1][0] == 's') {
        int fd = open("m46g.race", O_RDONLY);
        CHECK(fd >= 0);
        read_byte(fd, OFFSET, 'y');
        CHECK(close(fd) == 0);
    } else if (argv[1][0] == 'r') {
        int fd = open("m46g.data", O_RDONLY);
        CHECK(fd >= 0);
        for (int i = 1; i <= 4; ++i)
            read_byte(fd, OFFSET + i, 'a' + i - 1);
        read_byte(fd, FILE_SIZE - 1, 'e');
        read_byte(fd, FILE_SIZE, 0);
        CHECK(close(fd) == 0);
    }
    return 0;
}
