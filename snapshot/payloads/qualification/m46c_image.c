#include "../support.h"
#include <stdatomic.h>
#include <stdbool.h>

#define PTR(p) ((uintptr_t)(p))
#define NOTE(text) gultall_stdout_write(text, sizeof(text) - 1)
#define CHECK(condition) do { if (!(condition)) { \
    NOTE("M46C assertion: " #condition "\n"); \
    gultall_exit_status(1); \
} } while (0)

#ifdef IMAGE_VALUE

__attribute__((section(".late"), aligned(4096)))
static const unsigned char page[4096] = {[0] = IMAGE_VALUE, [4095] = IMAGE_VALUE + 1};
static volatile unsigned private_state;
enum { active_workers = 4 };
static atomic_uint spun;
static atomic_bool finished;

THREAD_ENTRY(stay_active) {
    (void)argument;
    atomic_fetch_add_explicit(&spun, 1, memory_order_acq_rel);
    const uint64_t deadline = gultall_monotonic_time() + 20000000000ULL;
    unsigned spins = 0;
    while (!atomic_load_explicit(&finished, memory_order_acquire)) {
        if ((++spins & 4095) == 0)
            CHECK(gultall_monotonic_time() < deadline);
        pause_cpu();
    }
    return 0;
}

int payload_main(const gultall_startup *startup) {
    CHECK(gultall_raw(0x16d, 0, 0, IMAGE_PROBE_VA) == -13);
    const volatile unsigned char *bytes = page;
    CHECK(bytes[0] == IMAGE_VALUE && bytes[4095] == IMAGE_VALUE + 1);
    CHECK(private_state == 0);
    if (startup->grant_count == 0)
        return IMAGE_VALUE;
    const char *const *args = (void *)startup->argv;
    const unsigned marker = (unsigned)args[1][0];
    private_state = marker;
    int64_t workers[active_workers] = {0};
    if (marker == 'a') {
        for (unsigned i = 0; i < active_workers; ++i) {
            gultall_thread_desc thread = {sizeof thread, 1, 0, PTR(stay_active_entry), 0, 16384};
            workers[i] = gultall_thread_create(PTR(&thread));
            CHECK(workers[i] > 0);
        }
        while (atomic_load_explicit(&spun, memory_order_acquire) < active_workers)
            pause_cpu();
    }
    CHECK(gultall_semaphore_release(gultall_grant(startup, 0)) == 0);
    CHECK(gultall_semaphore_acquire(gultall_grant(startup, 1)) == 0);
    CHECK(bytes[0] == IMAGE_VALUE && bytes[4095] == IMAGE_VALUE + 1);
    CHECK(private_state == marker);
    if (marker == 'a') {
        atomic_store_explicit(&finished, true, memory_order_release);
        for (unsigned i = 0; i < active_workers; ++i)
            CHECK(gultall_thread_join(workers[i]) == 0 &&
                  gultall_handle_close(workers[i]) == 0);
    }
    return IMAGE_VALUE;
}

#else

static const char live[] = "/data/home/user/m46c-live";
static const char next[] = "/data/home/user/m46c-next";

static int64_t launch(const char *marker, const gultall_attachment *grants) {
    const gultall_arg args[] = {{PTR(live), sizeof live - 1}, {PTR(marker), 1}};
    gultall_spawn_environment_desc request = {
        sizeof request, 2, 0, PTR(live), sizeof live - 1, PTR(args), 2, PTR(grants),
        grants == 0 ? 0 : 2, 0, 0,
    };
    int64_t child = gultall_process_spawn(PTR(&request));
    if (child < 0) {
        unsigned error = (unsigned)-child;
        char line[] = "M46C spawn errno=000\n";
        line[17] = '0' + error / 100 % 10;
        line[18] = '0' + error / 10 % 10;
        line[19] = '0' + error % 10;
        gultall_stdout_write(line, sizeof line - 1);
    }
    CHECK(child > 0);
    return child;
}

static void complete(int64_t child, uint64_t status) {
    gultall_wait_result result;
    gultall_wait_desc wait = {sizeof wait, 1, 0, PTR(&child), 1, 0, PTR(&result), 0};
    CHECK(gultall_process_wait(PTR(&wait)) == 0);
    CHECK(result.kind == GULTALL_PROCESS_EXITED && result.status == status);
    CHECK(gultall_handle_close(child) == 0);
}

struct image_identity {
    uint64_t mount, inode;
};

static struct image_identity protect_clean_library_page(void) {
    static const char library[] = "/lib/libgultall_ui.so.1";
    char path[128];
    gultall_image_map_result image = {
        .size = sizeof image, .version = 1, .path = PTR(path), .path_capacity = sizeof path,
    };
    CHECK(gultall_image_map(PTR(library), sizeof library - 1, 0, 0, PTR(&image)) == 0);
    // The first load segment has two complete read-only file pages.
    volatile unsigned char *bytes = (void *)(uintptr_t)image.load_bias;
    unsigned char first = bytes[0], last = bytes[4095];
    CHECK(first == 0x7f);
    CHECK(gultall_mprotect(PTR(bytes), 4096, GULTALL_PROT_NONE, 0) == 0);
    CHECK(gultall_mprotect(PTR(bytes), 4096, GULTALL_PROT_READ, 0) == 0);
    CHECK(bytes[0] == first && bytes[4095] == last);
    CHECK(gultall_munmap(image.base, image.span_bytes) == 0);
    return (struct image_identity){image.fs_instance, image.inode};
}

int payload_main(const gultall_startup *startup) {
    if (startup->argc > 1)
        CHECK(gultall_nanosleep(20000000000ULL) == 0);
    struct image_identity library = protect_clean_library_page();
    gultall_semaphore_desc semaphore = {sizeof semaphore, 1, 0, 0, 2};
    int64_t ready = gultall_semaphore_create(PTR(&semaphore));
    int64_t resume = gultall_semaphore_create(PTR(&semaphore));
    CHECK(ready > 0 && resume > 0);
    gultall_attachment grants[] = {{ready, 6}, {resume, 6}};
    int64_t a = launch("a", grants);
    int64_t b = launch("b", grants);
    CHECK(gultall_semaphore_acquire(ready) == 0);
    CHECK(gultall_semaphore_acquire(ready) == 0);
    gultall_fs_rename_desc rename = {
        sizeof rename, 1, 0, PTR(next), sizeof next - 1, PTR(live), sizeof live - 1,
    };
    CHECK(gultall_fs_rename(PTR(&rename)) == 0);
    int64_t scratch = gultall_mmap(0, 4096, GULTALL_PROT_READ | GULTALL_PROT_WRITE,
                                     GULTALL_MAP_PRIVATE | GULTALL_MAP_ANONYMOUS,
                                     UINT64_MAX, 0);
    CHECK(scratch > 0 && gultall_munmap((uint64_t)scratch, 4096) == 0);
    CHECK(gultall_raw(0x16d, UINT64_MAX, UINT64_MAX, 0) == 0);
    CHECK(gultall_raw(0x16d, library.mount, library.inode, IMAGE_PROBE_VA) >= 2);
    CHECK(gultall_raw(0x16d, UINT64_MAX, UINT64_MAX, IMAGE_PROBE_VA) == 0);
    complete(launch("n", 0), 23);
    CHECK(gultall_semaphore_release(resume) == 0);
    CHECK(gultall_semaphore_release(resume) == 0);
    complete(a, 17);
    complete(b, 17);
    gultall_fs_path_desc remove = {sizeof remove, 1, 0, PTR(live), sizeof live - 1};
    CHECK(gultall_fs_remove(PTR(&remove)) == 0);
    CHECK(gultall_handle_close(ready) == 0 && gultall_handle_close(resume) == 0);
    NOTE("M46C replacement, old refault and private state PASS\n");
    return 0;
}

#endif
