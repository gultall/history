#include "../support.h"
#include "../lib/posix/gultall_posix.h"
#include <stdbool.h>

#define PAGE 4096UL
#define PTR(x) ((uint64_t)(x))
#define NOTE(message) gultall_stdout_write(message, sizeof(message) - 1)
#define CHECK(condition) do { if (!(condition)) { \
    NOTE("M39E assertion failed: " #condition "\n"); \
    gultall_exit_status(1); \
} } while (0)

static uint64_t length(const char *s) {
    uint64_t n = 0;
    while (s[n]) ++n;
    return n;
}

static int64_t open_file(const char *path, uint64_t flags, uint64_t rights) {
    gultall_fs_open_desc open = {sizeof open, 1, flags, PTR(path), length(path), rights};
    return gultall_fs_open(PTR(&open));
}

static int64_t transfer(uint64_t handle, const void *bytes, uint64_t n, uint64_t offset, bool write) {
    gultall_fs_io_desc io = {sizeof io, 1, 0, handle, PTR(bytes), n, offset};
    return write ? gultall_fs_write(PTR(&io)) : gultall_fs_read(PTR(&io));
}

static void size_file(uint64_t file, uint64_t size) {
    gultall_fs_truncate_desc truncate = {sizeof truncate, 1, 0, file, size};
    CHECK(gultall_fs_truncate(PTR(&truncate)) == 0);
}

static void remove_file(const char *path) {
    gultall_fs_path_desc remove = {sizeof remove, 1, 0, PTR(path), length(path)};
    CHECK(gultall_fs_remove(PTR(&remove)) == 0);
}

static int64_t map(uint64_t handle, uint64_t length, uint64_t offset) {
    return gultall_mmap(0, length, GULTALL_PROT_READ, GULTALL_MAP_PRIVATE, handle, offset);
}

static void pipe_fault(uint64_t mapped, int64_t error) {
    gultall_pipe_ends pipe;
    unsigned char buffer = 0;
    CHECK(gultall_pipe_create(&pipe) == 0);
    CHECK(transfer(pipe.write, (const void *)mapped, 1, 0, true) == error);
    CHECK(gultall_handle_close(pipe.write) == 0);
    CHECK(transfer(pipe.read, &buffer, 1, 0, false) == 0);
    CHECK(gultall_handle_close(pipe.read) == 0);
}

static int64_t launch(const char *const *argv, size_t count) {
    gultall_arg args[7];
    CHECK(count <= sizeof args / sizeof args[0]);
    for (size_t i = 0; i < count; ++i)
        args[i] = (gultall_arg){PTR(argv[i]), length(argv[i])};
    gultall_spawn_streams_desc spawn = {
        .base.base = {
            .size = sizeof spawn, .version = 4, .path = PTR(argv[0]), .path_bytes = length(argv[0]),
            .arguments = PTR(args), .argument_count = count,
        },
        .stdin_handle = GULTALL_STREAM_INHERIT_IF_AVAILABLE,
        .stdout_handle = GULTALL_STREAM_INHERIT_IF_AVAILABLE,
        .stderr_handle = GULTALL_STREAM_INHERIT_IF_AVAILABLE,
    };
    return gultall_process_spawn(PTR(&spawn));
}

static int64_t start(const char *self, const char *path, const char *mode) {
    const char *argv[] = {self, mode, path};
    return launch(argv, sizeof argv / sizeof argv[0]);
}

static void wait(uint64_t child, uint64_t kind, uint64_t status, uint64_t detail) {
    gultall_wait_result result;
    gultall_wait_desc wait = {sizeof wait, 1, 0, PTR(&child), 1, 0, PTR(&result), 0};
    CHECK((int64_t)child > 0);
    CHECK(gultall_process_wait(PTR(&wait)) == 0);
    CHECK(result.kind == kind && result.status == status && result.detail == detail);
    CHECK(gultall_handle_close(child) == 0);
}

static void set_acl(const char *path, const char *rights) {
    const char *argv[] = {"/bin/acl", "set", path, "--owner", rights, "--world", "none"};
    wait(launch(argv, sizeof argv / sizeof argv[0]), GULTALL_PROCESS_EXITED, 0, 0);
}

static int64_t control(uint64_t op, uint64_t address, uint64_t argument) {
    return gultall_raw(0x16b, op, address, argument);
}

static void observe(uint64_t op, uint64_t expected_bits) {
    uint64_t deadline = gultall_monotonic_time() + 3000000000ULL;
    while ((control(op, 0, 0) & expected_bits) != expected_bits) {
        CHECK(gultall_monotonic_time() < deadline);
        pause_cpu();
    }
}

THREAD_ENTRY(load) {
    return *(const volatile unsigned char *)argument;
}

static gultall_pipe_ends shared_pipe;
static uint64_t staged_mapping;
static unsigned char witness;
static bool start_map, start_remove;
__attribute__((section(".late"), aligned(4096)))
static const unsigned char late_elf_byte = 'L';

THREAD_ENTRY(remove_first) {
    while (!__atomic_load_n(&start_remove, __ATOMIC_ACQUIRE)) pause_cpu();
    return gultall_munmap(argument, PAGE);
}

THREAD_ENTRY(copy) {
    return transfer(shared_pipe.write, (const void *)argument, 4, 0, true);
}

THREAD_ENTRY(first_copy) {
    return control(5, argument, 0);
}

THREAD_ENTRY(first_map) {
    while (!__atomic_load_n(&start_map, __ATOMIC_ACQUIRE)) pause_cpu();
    int64_t base = map(argument, PAGE, 0);
    CHECK(base > 0);
    __atomic_store_n(&staged_mapping, (uint64_t)base, __ATOMIC_RELEASE);
    return 0;
}

THREAD_ENTRY(elf_copy) {
    return control(6, argument, 0);
}

THREAD_ENTRY(load_witness) {
    unsigned char value = *(const volatile unsigned char *)argument;
    __atomic_store_n(&witness, value, __ATOMIC_RELEASE);
    CHECK(control(7, 0, value) == 0);
    return value;
}

static int64_t thread(uint64_t entry, uint64_t address) {
    gultall_thread_desc desc = {sizeof desc, 1, 0, entry, address, 4 * PAGE};
    int64_t handle = gultall_thread_create(PTR(&desc));
    CHECK(handle > 0);
    return handle;
}

static void join(uint64_t handle, int64_t status) {
    CHECK(gultall_thread_join(handle) == status);
    CHECK(gultall_handle_close(handle) == 0);
}

static void first_admission(uint64_t file) {
    volatile unsigned char source = 'S';
    CHECK(control(0, 0, 8) == 0);
    int64_t mapper = thread(PTR(first_map_entry), file);
    int64_t copy = thread(PTR(first_copy_entry), PTR(&source));
    observe(3, 1);
    __atomic_store_n(&start_map, true, __ATOMIC_RELEASE);
    observe(4, 1UL << 16);
    CHECK(control(1, 0, 0) == 0);
    join(copy, 'S');
    join(mapper, 0);
    uint64_t address = __atomic_load_n(&staged_mapping, __ATOMIC_ACQUIRE);
    CHECK(address > 0 && gultall_munmap(address, PAGE) == 0);
}

static void triple_wait(const char *path) {
    int64_t h = open_file(path, 0, GULTALL_FS_READ);
    CHECK(h > 0);
    uint64_t base = map(h, PAGE, 0);
    CHECK((int64_t)base > 0 && gultall_handle_close(h) == 0);
    __atomic_store_n(&witness, 0, __ATOMIC_RELAXED);
    CHECK(control(0, base, 12) == 0);
    int64_t removal = thread(PTR(remove_first_entry), base);
    int64_t reader = thread(PTR(load_witness_entry), base);
    observe(3, 1);
    int64_t copy = thread(PTR(elf_copy_entry), PTR(&late_elf_byte));
    observe(4, 1UL << 32);
    __atomic_store_n(&start_remove, true, __ATOMIC_RELEASE);
    observe(4, 1);
    CHECK(control(1, 0, 0) == 0);
    join(reader, 'a');
    join(copy, 'L');
    join(removal, 0);
    CHECK(__atomic_load_n(&witness, __ATOMIC_ACQUIRE) == 'a');
    NOTE("M39E disk ELF copy, data fill and unmap fence order PASS\n");
}

static const char mount_path[] = "/tmp/m39e-volume";
static const char mount_source[] = "/tmp/m39e-volume/source";

static void disk_mount(const char *partition) {
    const char *argv[] = {"/bin/disk", "mount", partition, mount_path};
    wait(launch(argv, sizeof argv / sizeof argv[0]), GULTALL_PROCESS_EXITED, 0, 0);
}

static void disk_unmount(const char *partition, uint64_t status) {
    const char *argv[] = {"/bin/disk", "unmount", partition};
    wait(launch(argv, sizeof argv / sizeof argv[0]), GULTALL_PROCESS_EXITED, status, 0);
}

static void held_mount(const char *partition) {
    int64_t h = open_file(mount_source, 0, GULTALL_FS_READ);
    CHECK(h > 0);
    uint64_t base = map(h, 2 * PAGE, 0);
    CHECK((int64_t)base > 0);
    remove_file(mount_source);
    CHECK(gultall_handle_close(h) == 0);
    disk_unmount(partition, 1);
    CHECK(*(const volatile unsigned char *)base == 'A');
    CHECK(control(0, base + PAGE, 12) == 0);
    (void)thread(PTR(load_entry), base + PAGE);
    observe(3, 1);
    CHECK(gultall_munmap(base, 2 * PAGE) == 0);
    disk_unmount(partition, 1);
    CHECK(control(1, 0, 0) == 0);
    // A stale fill for an address with no replacement faults this process.
    spin();
}

static void injected(uint64_t file, uint64_t other) {
    uint64_t base = map(file, 3 * PAGE, 0);
    CHECK((int64_t)base > 0);
    CHECK(control(2, base, 0) == -14);
    CHECK(*(const volatile unsigned char *)base == 'A');
    CHECK(control(2, base, 0) == 'A');
    CHECK(control(0, base + PAGE, 32) == 0);
    CHECK(gultall_munmap(base + PAGE, PAGE) == -12);
    CHECK(*(const volatile unsigned char *)(base + PAGE) == 'B');
    CHECK(gultall_munmap(base, 3 * PAGE) == 0);

    for (uint64_t failure = 1; failure <= 2; ++failure) {
        base = map(file, PAGE, 0);
        CHECK((int64_t)base > 0 && control(0, base, failure) == 0);
        pipe_fault(base, failure == 1 ? -14 : -12);
        CHECK(*(const volatile unsigned char *)base == 'A');
        CHECK(gultall_munmap(base, PAGE) == 0);
    }
    // A separate process probes table funding before it has any low leaves.
    // Anonymous reservations can move both the requested page and its paging
    // hierarchy beyond addresses used by the executable.

    for (uint64_t failure = 0; failure <= 1; ++failure) {
        if (failure == 0) CHECK(control(8, 0, 1) == 0);
        base = map(file, PAGE, 0);
        CHECK((int64_t)base > 0 && control(0, base, 12 | failure) == 0);
        int64_t reader = thread(PTR(load_entry), base);
        observe(3, 1);
        CHECK(gultall_munmap(base, PAGE) == 0);
        CHECK(map(other, PAGE, 0) == (int64_t)base);
        CHECK(control(1, 0, 0) == 0);
        join(reader, 'R');
        CHECK(gultall_munmap(base, PAGE) == 0);
        if (failure == 0) CHECK(control(8, 0, 0) == 0);
    }

    base = map(file, 2 * PAGE, 0);
    CHECK((int64_t)base > 0 && *(const volatile unsigned char *)(base + PAGE - 1) == 'x');
    CHECK(gultall_pipe_create(&shared_pipe) == 0);
    CHECK(control(0, base + PAGE, 12) == 0);
    int64_t removal = thread(PTR(remove_first_entry), base);
    int64_t copier = thread(PTR(copy_entry), base + PAGE - 2);
    observe(3, 1);
    __atomic_store_n(&start_remove, true, __ATOMIC_RELEASE);
    observe(4, 1);
    CHECK(control(1, 0, 0) == 0);
    join(copier, 4);
    join(removal, 0);
    char bytes[4];
    CHECK(transfer(shared_pipe.read, bytes, sizeof bytes, 0, false) == sizeof bytes);
    CHECK(bytes[0] == 'w' && bytes[1] == 'x' && bytes[2] == 'B' && bytes[3] == 'y');
    CHECK(gultall_handle_close(shared_pipe.read) == 0);
    CHECK(gultall_handle_close(shared_pipe.write) == 0);
    CHECK(gultall_munmap(base + PAGE, PAGE) == 0);
    NOTE("M39E injected copies, resident policy, failed split, stale fills and copy fence PASS\n");
}

static void exercise(const char *self, const char *path, const char *replacement, bool inject) {
    int64_t h = open_file(path, GULTALL_FS_CREATE,
        GULTALL_FS_READ | GULTALL_FS_WRITE | GULTALL_FS_TRUNCATE);
    int64_t other = open_file(replacement, GULTALL_FS_CREATE, GULTALL_FS_READ | GULTALL_FS_WRITE);
    CHECK(h > 0 && other > 0);
    CHECK(transfer(h, "A", 1, 0, true) == 1);
    CHECK(transfer(h, "wxBy", 4, PAGE - 2, true) == 4);
    CHECK(transfer(h, "XYZ", 3, 3 * PAGE, true) == 3);
    if (inject) first_admission(h);
    int64_t empty = map(other, PAGE, 0);
    CHECK(empty > 0);
    pipe_fault(empty, -14);
    CHECK(gultall_munmap(empty, PAGE) == 0);
    CHECK(transfer(other, "R", 1, 0, true) == 1);

    CHECK(map(h, 0, 0) == -22 && map(h, 1, 1) == -22 && map(h, UINT64_MAX, 0) == -75);
    CHECK(map(h, PAGE, UINT64_MAX - (PAGE - 1)) == -75);
    CHECK(gultall_mmap(0, PAGE, 3, GULTALL_MAP_PRIVATE, h, 0) == -95);
    CHECK(gultall_mmap(0, PAGE, 1, 1, h, 0) == -95);
    int64_t hinted = gultall_mmap(PAGE, PAGE, GULTALL_PROT_READ,
                                    GULTALL_MAP_PRIVATE, h, 0);
    CHECK(hinted > 0 && gultall_munmap((uint64_t)hinted, PAGE) == 0);
    int64_t reservation = gultall_mmap(0, 4 * PAGE, GULTALL_PROT_READ | GULTALL_PROT_WRITE,
                                        GULTALL_MAP_PRIVATE | GULTALL_MAP_ANONYMOUS,
                                        UINT64_MAX, 0);
    CHECK(reservation > 0);
    uint64_t mixed = (uint64_t)reservation;
    CHECK(gultall_munmap(mixed + 2 * PAGE, 2 * PAGE) == 0);
    CHECK(gultall_mmap(mixed + 2 * PAGE, 2 * PAGE, GULTALL_PROT_READ,
                       GULTALL_MAP_PRIVATE | GULTALL_MAP_FIXED_NOREPLACE, h, 0)
           == (int64_t)(mixed + 2 * PAGE));
    volatile unsigned char *mixed_bytes = (void *)mixed;
    mixed_bytes[PAGE] = 'M';
    CHECK(mixed_bytes[2 * PAGE] == 'A' && mixed_bytes[3 * PAGE] == 'B');
    CHECK(gultall_mprotect(mixed + PAGE, 2 * PAGE, GULTALL_PROT_READ, 0) == 0);
    CHECK(mixed_bytes[PAGE] == 'M' && mixed_bytes[2 * PAGE] == 'A');
    CHECK(gultall_munmap(mixed + PAGE, 2 * PAGE) == 0);
    CHECK(mixed_bytes[3 * PAGE] == 'B');
    CHECK(gultall_munmap(mixed, PAGE) == 0 && gultall_munmap(mixed + 3 * PAGE, PAGE) == 0);
    CHECK(map(UINT64_MAX, PAGE, 0) == -9);
    int64_t write_only = open_file(path, 0, GULTALL_FS_WRITE);
    int64_t dir = open_file("/tmp", GULTALL_FS_DIRECTORY, GULTALL_FS_METADATA);
    int64_t remote = open_file("/mnt/host/plain.txt", 0, GULTALL_FS_READ);
    CHECK(write_only > 0 && dir > 0 && remote > 0);
    CHECK(map(write_only, PAGE, 0) == -13 && map(dir, PAGE, 0) == -21 && map(remote, PAGE, 0) == -95);
    CHECK(gultall_handle_close(write_only) == 0 && gultall_handle_close(dir) == 0);
    CHECK(gultall_handle_close(remote) == 0);

    gultall_posix_file sdk;
    CHECK(gultall_posix_open(path, GULTALL_POSIX_RDONLY, &sdk) == 0);
    unsigned char out[6];
    CHECK(gultall_posix_read(&sdk, out, 1) == 1 && out[0] == 'A');
    int64_t result = gultall_posix_mmap(0, 3 * PAGE, GULTALL_POSIX_PROT_READ,
                                         GULTALL_POSIX_MAP_PRIVATE, &sdk, PAGE);
    CHECK(result > 0 && sdk.offset == 1 && gultall_posix_close(&sdk) == 0);
    const volatile unsigned char *data = (const void *)result;
    CHECK(gultall_raw(4, result, 3 * PAGE, 0) == -22);
    CHECK(gultall_munmap(1, PAGE) == -22 && gultall_munmap(result, 0) == -22);
    gultall_pipe_ends pipe;
    CHECK(gultall_pipe_create(&pipe) == 0);
    CHECK(transfer(pipe.write, (const void *)data, 2, 0, true) == 2);
    CHECK(transfer(pipe.read, (const void *)data, 2, 0, false) == -14);
    CHECK(transfer(pipe.read, out, 2, 0, false) == 2 && out[0] == 'B' && out[1] == 'y');
    CHECK(gultall_handle_close(pipe.write) == 0 && gultall_handle_close(pipe.read) == 0);
    CHECK(data[PAGE] == 0);
    CHECK(transfer(h, "new", 3, 3 * PAGE, true) == 3);
    CHECK(data[2 * PAGE] == 'n' && data[2 * PAGE + 2] == 'w' && data[2 * PAGE + 3] == 0);
    CHECK(transfer(h, "g", 1, 3 * PAGE + 3, true) == 1 && data[2 * PAGE + 3] == 0);
    CHECK(gultall_munmap(result + PAGE, 1) == 0);
    CHECK(gultall_munmap(result + PAGE, 1) == 0);
    CHECK(data[0] == 'B' && data[2 * PAGE] == 'n');

    if (inject) injected(h, other);
    const char *tests[] = {"write", "execute", "eof", "io", "oom", "table"};
    for (unsigned i = 0; i < (inject ? 6U : 3U); ++i) {
        int64_t child = start(self, path, tests[i]);
        CHECK(child > 0);
        wait(child, i >= 4 ? GULTALL_PROCESS_OUT_OF_MEMORY : GULTALL_PROCESS_FAULTED, 0,
             i >= 4 ? 0 : 14);
    }
    if (inject) {
        wait(start(self, path, "reclaim_unmap"), GULTALL_PROCESS_EXITED, 0, 0);
        wait(start(self, path, "reclaim_exit"), GULTALL_PROCESS_EXITED, 0, 0);
    }

    uint64_t fresh = map(h, 5 * PAGE, 0);
    CHECK((int64_t)fresh > 0);
    size_file(h, 1);
    CHECK(data[2 * PAGE] == 'n');
    pipe_fault(fresh + PAGE, -14);

    // Replace the name before this page's first touch. The old open and map
    // continue to refer to the original inode even after its last link is gone.
    gultall_fs_rename_desc rename = {
        sizeof rename, 1, 0, PTR(replacement), length(replacement), PTR(path), length(path)
    };
    int64_t renamed = gultall_fs_rename(PTR(&rename));
    if (renamed == -95) {
        remove_file(path);
        remove_file(replacement);
        int64_t created = open_file(path, GULTALL_FS_CREATE, GULTALL_FS_READ | GULTALL_FS_WRITE);
        CHECK(created > 0);
        CHECK(transfer(created, "R", 1, 0, true) == 1);
        CHECK(gultall_handle_close(created) == 0);
    } else {
        CHECK(renamed == 0);
    }
    CHECK(gultall_handle_close(h) == 0 && gultall_handle_close(other) == 0);
    int64_t reopened = open_file(path, 0, GULTALL_FS_READ);
    CHECK(reopened > 0 && reopened != h && data[0] == 'B');
    CHECK(*(const volatile unsigned char *)fresh == 'A');
    CHECK(transfer(reopened, out, 1, 0, false) == 1 && out[0] == 'R');
    CHECK(gultall_handle_close(reopened) == 0);
    CHECK(gultall_posix_munmap((const void *)data, 3 * PAGE) == 0);
    CHECK(gultall_munmap(fresh, 5 * PAGE) == 0);
    reopened = open_file(path, 0, GULTALL_FS_READ);
    CHECK(reopened > 0);
    int64_t grant = map(reopened, PAGE, 0);
    CHECK(grant > 0);
    set_acl(path, "m");
    CHECK(map(reopened, PAGE, 0) == -13);
    CHECK(transfer(reopened, out, 1, 0, false) == -13);
    CHECK(*(const volatile unsigned char *)grant == 'R');
    set_acl(path, "rwm");
    CHECK(gultall_handle_close(reopened) == 0 && gultall_munmap(grant, PAGE) == 0);
    remove_file(path);
    NOTE("M39E mappings, file identity, EOF, process faults and cleanup PASS\n");
}

int payload_main(const gultall_startup *startup) {
    const char *const *argv = (const void *)startup->argv;
    CHECK(startup->argc >= 2);
    const char *mode = argv[1];
    if (startup->argc == 4) {
        exercise(argv[0], argv[2], argv[3], mode[0] == 'i');
        return 0;
    }
    CHECK(startup->argc == 3);
    if (mode[0] == 't' && mode[1] == 'r') {
        triple_wait(argv[2]);
        return 0;
    }
    if (mode[0] == 'm') {
        disk_mount(argv[2]);
        wait(start(argv[0], argv[2], "held"), GULTALL_PROCESS_FAULTED, 0, 14);
        disk_unmount(argv[2], 0);
        disk_mount(argv[2]);
        CHECK(open_file(mount_source, 0, GULTALL_FS_READ) == -2);
        disk_unmount(argv[2], 0);
        NOTE("M39E mount pin, paused fill pin and remount PASS\n");
        return 0;
    }
    if (mode[0] == 'h') held_mount(argv[2]);
    int64_t h = open_file(argv[2], 0, GULTALL_FS_READ);
    CHECK(h > 0);
    if (mode[0] == 'r') {
        CHECK(gultall_reserve(2 * 1024 * 1024) > 0);
        int64_t base = map(h, PAGE, 0);
        CHECK(base > 0 && gultall_handle_close(h) == 0);
        CHECK(control(8, 0, 1) == 0);
        CHECK(*(const volatile unsigned char *)base == 'A');
        if (mode[8] == 'u') {
            CHECK(gultall_munmap(base, PAGE) == 0);
            CHECK(control(8, 0, 0) == 0);
        }
        return 0;
    }
    if (mode[0] == 't') {
        int64_t base;
        for (;;) {
            base = map(h, PAGE, 0);
            CHECK(base > 0);
            if ((uint64_t)base >= (1UL << 30)) break;
            CHECK(gultall_munmap(base, PAGE) == 0);
            uint64_t step = ((1UL << 30) - (uint64_t)base) & ~(PAGE - 1);
            while (step > PAGE) {
                int64_t r = gultall_reserve(step);
                if (r == base) break;
                if (r > 0) CHECK(gultall_raw(4, (uint64_t)r, step, 0) == 0);
                step = (step >> 1) & ~(PAGE - 1);
            }
            if (step == PAGE) CHECK(gultall_reserve(PAGE) == base);
        }
        CHECK(gultall_handle_close(h) == 0);
        CHECK(control(8, 0, 1) == 0);
        CHECK(control(0, base, 128) == 0);
        return *(const volatile unsigned char *)base;
    }
    uint64_t offset = mode[0] == 'e' && mode[1] == 'o' ? 8 * PAGE : 0;
    int64_t base = map(h, PAGE, offset);
    CHECK(base > 0 && gultall_handle_close(h) == 0);
    if (mode[0] == 'e' && mode[1] == 'o') (void)control(8, 0, 1);
    if (mode[0] == 'w') *(volatile unsigned char *)base = 0;
    if (mode[0] == 'e' && mode[1] == 'x') ((void (*)(void))(uintptr_t)base)();
    if (mode[0] == 'i') CHECK(control(0, base, 1) == 0);
    if (mode[0] == 'o') CHECK(control(0, base, 2) == 0);
    return *(const volatile unsigned char *)base;
}
