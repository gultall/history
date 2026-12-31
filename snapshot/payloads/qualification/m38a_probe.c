/* Native observation and sustained workload for an explicitly opted-in image. */
#include "../commands/common.h"
#include <stdatomic.h>

static int storage_backend(const char *path, uint64_t backend) {
    int64_t handle = open_path(path, GULTALL_FS_DIRECTORY, GULTALL_FS_METADATA);
    if (handle < 0) return 1;
    gultall_storage_info info;
    unsigned char mount[8];
    gultall_storage_desc desc = {56, 1, 0, (uint64_t)handle, PTR(&info), 0, 0};
    if (gultall_storage(PTR(&desc)) != 0 || info.backend != backend || info.allocated_bytes)
        return 2;
    uint64_t id = info.mount_id;
    desc.flags = GULTALL_STORAGE_MOUNT;
    desc.mount_path = PTR(mount);
    desc.capacity = sizeof(mount);
    if (gultall_storage(PTR(&desc)) != 0 || info.backend != backend ||
        info.mount_id != id || info.total_bytes || info.free_bytes ||
        info.path_bytes != user_strlen(path))
        return 3;
    for (uint64_t i = 0; i < info.path_bytes; ++i)
        if (mount[i] != (unsigned char)path[i]) return 4;
    return gultall_handle_close(handle) != 0;
}

static int report_errors(void) {
    int64_t handle = open_path("/sys/processes", 0, GULTALL_FS_READ);
    if (handle < 0) return 1;
    gultall_fs_io_desc desc = {56, 1, 0, (uint64_t)handle, 1, 1, 0};
    if (gultall_fs_read(PTR(&desc)) != -14) return 2;
    unsigned char first = 0;
    desc.buffer = PTR(&first);
    desc.offset = 1;
    if (gultall_fs_read(PTR(&desc)) != -29) return 3;
    desc.offset = 0;
    if (gultall_fs_read(PTR(&desc)) != 1 || first != '{') return 4;
    if (gultall_handle_close(handle) != 0) return 5;
    handle = open_path("/sys/iomem", 0, GULTALL_FS_READ);
    if (handle < 0 || gultall_handle_close(handle) != 0) return 6;
    if (open_path("/sys/iomem", 0, GULTALL_FS_WRITE) != -30) return 14;
    if (open_path("/sys/usb-hid-trace-start", 0, GULTALL_FS_METADATA) != -2) return 15;
    if (open_path("/sys/usb-hid-trace", 0, GULTALL_FS_METADATA) != -2) return 16;
    if (gultall_raw(57, 1, 1, 0) != -22) return 7;
    if (storage_backend("/sys", GULTALL_STORAGE_SYSFS)) return 8;
    if (storage_backend("/dev", GULTALL_STORAGE_DEVFS)) return 9;
    return 0;
}

static int workload(const char *path) {
    const uint64_t bytes = 8 * 1024 * 1024;
    int64_t memory = gultall_allocate(0, bytes, 3);
    if (memory < 0) return 10;
    volatile unsigned char *pages = (void *)(uint64_t)memory;
    for (uint64_t i = 0; i < bytes; i += 4096) pages[i] = (unsigned char)(i >> 12);
    int64_t handle = open_path(path, GULTALL_FS_CREATE, GULTALL_FS_READ | GULTALL_FS_WRITE);
    if (handle < 0) return 11;
    uint64_t now = gultall_monotonic_time();
    uint64_t end = now + 60 * 1000000000ULL;
    uint64_t next_io = now;
    gultall_fs_io_desc desc = {56, 1, 0, (uint64_t)handle, (uint64_t)memory, 16 * 1024, 0};
    while ((now = gultall_monotonic_time()) < end) {
        if (now >= next_io) {
            desc.offset = (desc.offset + desc.bytes) % (512 * 1024);
            if (gultall_fs_write(PTR(&desc)) != (int64_t)desc.bytes) return 12;
            if (gultall_fs_read(PTR(&desc)) != (int64_t)desc.bytes) return 13;
            next_io = now + 200000000;
        }
        __asm__ volatile("pause");
    }
    gultall_handle_close(handle);
    return gultall_release((uint64_t)memory, bytes) < 0;
}

static bool copy_report(const char *phase, const char *path) {
    int64_t h = open_path(path, 0, GULTALL_FS_READ);
    if (h < 0) {
        error("m38a_probe", path, h);
        return false;
    }
    bool ok = text(phase) && text(" ") && text(path) && text("\t");
    unsigned char bytes[512];
    gultall_fs_io_desc desc = {56, 1, 0, (uint64_t)h, PTR(bytes), sizeof(bytes), 0};
    while (ok) {
        int64_t n = gultall_fs_read(PTR(&desc));
        if (n <= 0) {
            if (n < 0) error("m38a_probe", path, n);
            ok = n == 0;
            break;
        }
        ok = put(bytes, (uint64_t)n);
    }
    return gultall_handle_close(h) == 0 && ok;
}

static bool capture_cpus(const char *phase) {
    if (!copy_report(phase, "/sys/cpu/summary") ||
        !copy_report(phase, "/sys/cpu/ungrouped")) return false;
    int64_t dir = open_path("/sys/cpu", GULTALL_FS_DIRECTORY, GULTALL_FS_ENUMERATE);
    if (dir < 0) return false;
    char path[24] = "/sys/cpu/";
    gultall_fs_entry_v2 entry;
    gultall_fs_enumerate_desc scan = {
        64, 2, 0, (uint64_t)dir, 0, PTR(path + 9), sizeof(path) - 10, PTR(&entry)
    };
    bool ok = true;
    for (;;) {
        int64_t n = gultall_fs_enumerate(PTR(&scan));
        if (n <= 0) {
            ok = n == 0;
            break;
        }
        scan.cookie = entry.base.next_cookie;
        path[9 + entry.base.name_bytes] = 0;
        if (entry.base.name_bytes > 4 && path[9] == 'c' && path[10] == 'o' &&
            path[11] == 'r' && path[12] == 'e' && !copy_report(phase, path)) {
            ok = false;
            break;
        }
    }
    return gultall_handle_close(dir) == 0 && ok && flush();
}

static atomic_bool stop_workers;
static void busy_worker(uint64_t ready) {
    if (gultall_semaphore_release(ready) < 0) gultall_thread_exit(1);
    while (!atomic_load_explicit(&stop_workers, memory_order_acquire))
        __asm__ volatile("pause");
    gultall_thread_exit(0);
}

static bool capture_load(uint64_t workers, const char *before, const char *after) {
    // xAPIC bounds the hardware population supported by this qualification image.
    uint64_t handles[256];
    atomic_store_explicit(&stop_workers, false, memory_order_relaxed);
    gultall_semaphore_desc semaphore = {40, 1, 0, 0, 256};
    int64_t ready = gultall_semaphore_create(PTR(&semaphore));
    if (ready < 0) return false;
    uint64_t created = 0;
    while (created < workers) {
        gultall_thread_desc desc = {48, 1, 0, PTR(busy_worker), (uint64_t)ready, 4096};
        int64_t thread = gultall_thread_create(PTR(&desc));
        if (thread < 0) break;
        handles[created++] = (uint64_t)thread;
    }
    bool ok = created == workers;
    for (uint64_t i = 0; ok && i < created; ++i)
        ok = gultall_semaphore_acquire(ready) == 0;
    if (ok) ok = capture_cpus(before);
    if (ok) {
        gultall_wait_result result = {0};
        gultall_wait_desc wait = {
            64, 1, 1, 0, 0, gultall_monotonic_time() + 5000000000ULL, PTR(&result), 0
        };
        ok = gultall_process_wait(PTR(&wait)) == -110 && capture_cpus(after);
    }
    atomic_store_explicit(&stop_workers, true, memory_order_release);
    for (uint64_t i = 0; i < created; ++i) {
        if (gultall_thread_join(handles[i]) != 0) ok = false;
        if (gultall_handle_close(handles[i]) != 0) ok = false;
    }
    return gultall_handle_close(ready) == 0 && ok;
}

static int measure(uint64_t workers) {
    if (!copy_report("memory", "/sys/summary")) return 20;
    if (!capture_load(0, "idle-before", "idle-after")) return 21;
    if (!capture_load(1, "single-before", "single-after")) return 22;
    if (!capture_load(workers, "distributed-before", "distributed-after")) return 23;
    return text("M38a CPU measurements complete\n") && flush() ? 0 : 24;
}

int payload_main(const gultall_startup *startup) {
    const char *const *args = (const void *)startup->argv;
    if (startup->argc == 2 && user_equal(args[1], "errors")) return report_errors();
    if (startup->argc == 2 && user_equal(args[1], "cancel-read")) {
        int64_t h = open_path("/sys/processes", 0, GULTALL_FS_READ);
        if (h < 0) return 25;
        unsigned char bytes[173];
        gultall_fs_io_desc desc = {56, 1, 0, (uint64_t)h, PTR(bytes), sizeof(bytes), 0};
        (void)gultall_fs_read(PTR(&desc));
        return 26; // Correct interruption retires the task in the syscall epilogue.
    }
    if (startup->argc == 3 && user_equal(args[1], "work")) return workload(args[2]);
    if (startup->argc == 3 && user_equal(args[1], "measure")) {
        uint64_t workers;
        if (!decimal(args[2], &workers) || workers == 0 || workers > 256)
            return usage("m38a_probe measure <online CPU count>");
        return measure(workers);
    }
    if (startup->argc == 3 && user_equal(args[1], "stale")) {
        uint64_t pid;
        return !decimal(args[2], &pid) || gultall_process_terminate(pid) != -116;
    }
    if (startup->argc == 3 && user_equal(args[1], "denied")) {
        uint64_t pid;
        return !decimal(args[2], &pid) || gultall_process_terminate(pid) != -13;
    }
    if (startup->argc == 3 && user_equal(args[1], "end")) {
        uint64_t pid;
        return !decimal(args[2], &pid) || gultall_process_terminate(pid) != 0;
    }
    return 2;
}
