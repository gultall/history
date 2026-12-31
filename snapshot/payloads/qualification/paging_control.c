#include "gultall.h"
#include <stdbool.h>

#define PTR(x) ((uint64_t)(x))
#define NOTE(message) gultall_stdout_write(message, sizeof(message) - 1)
#define CHECK(condition) do { if (!(condition)) { \
    NOTE("M39D assertion failed: " #condition "\n"); \
    gultall_exit_status(1); \
} } while (0)

#ifdef PAGING_EXT4
static const char live[] = "/data/home/alice/paging-dir/image";
static const char replacement[] = "/data/home/alice/paging-dir/new";
#else
static const char live[] = "/tmp/m39d/image";
static const char replacement[] = "/mnt/host/paging-new";
#endif
static const char remote[] = "/mnt/host/paging-old";

static uint64_t length(const char *path) {
    uint64_t len = 0;
    while (path[len])
        ++len;
    return len;
}

static int64_t launch(const char *path, const char *mode,
                      const gultall_attachment *grants, uint64_t count) {
    gultall_arg args[] = {{PTR(path), length(path)}, {PTR(mode), 1}};
    gultall_spawn_environment_desc launch = {
        sizeof launch, 2, 0, PTR(path), length(path), PTR(args), 2, PTR(grants), count, 0, 0,
    };
    return gultall_process_spawn(PTR(&launch));
}

static void wait_for(int64_t child, uint64_t kind, uint64_t status, uint64_t detail) {
    CHECK(child > 0);
    gultall_wait_result result;
    gultall_wait_desc wait = {sizeof wait, 1, 0, PTR(&child), 1, 0, PTR(&result), 0};
    CHECK(gultall_process_wait(PTR(&wait)) == 0);
    CHECK(result.kind == kind && result.status == status && result.detail == detail);
    CHECK(gultall_handle_close(child) == 0);
}

static void remove_image(const char *path) {
    gultall_fs_path_desc remove = {sizeof remove, 1, 0, PTR(path), length(path)};
    CHECK(gultall_fs_remove(PTR(&remove)) == 0);
}

static void replace_image(void) {
#ifdef PAGING_EXT4
    gultall_fs_rename_desc rename = {sizeof rename, 1, 0, PTR(replacement),
                                       sizeof replacement - 1, PTR(live), sizeof live - 1};
    CHECK(gultall_fs_rename(PTR(&rename)) == 0);
#else
    remove_image(live);
    gultall_fs_open_desc open_source = {
        sizeof open_source, 1, 0, PTR(replacement), sizeof replacement - 1,
        GULTALL_FS_READ,
    };
    gultall_fs_open_desc open_target = {
        sizeof open_target, 1, GULTALL_FS_CREATE, PTR(live), sizeof live - 1,
        GULTALL_FS_WRITE,
    };
    int64_t source = gultall_fs_open(PTR(&open_source));
    int64_t target = gultall_fs_open(PTR(&open_target));
    CHECK(source > 0 && target > 0);
    unsigned char bytes[512];
    uint64_t offset = 0;
    for (;;) {
        gultall_fs_io_desc read = {sizeof read, 1, 0, source, PTR(bytes), sizeof bytes, offset};
        int64_t count = gultall_fs_read(PTR(&read));
        CHECK(count >= 0);
        if (count == 0)
            break;
        gultall_fs_io_desc write = {sizeof write, 1, 0, target, PTR(bytes), count, offset};
        CHECK(gultall_fs_write(PTR(&write)) == count);
        offset += count;
    }
    CHECK(gultall_handle_close(source) == 0 && gultall_handle_close(target) == 0);
#endif
}

int payload_main(const gultall_startup *startup) {
    const char *const *args = (const char *const *)startup->argv;
    bool cancel_page_in = startup->argc > 1 && args[1][0] == 'v';
    bool inject = cancel_page_in || (startup->argc > 1 && args[1][0] == 'f');
    const gultall_semaphore_desc sem = {sizeof sem, 1, 0, 0, 2};
    int64_t ready = gultall_semaphore_create(PTR(&sem));
    int64_t run_old = gultall_semaphore_create(PTR(&sem));
    int64_t run_fault = gultall_semaphore_create(PTR(&sem));
    CHECK(ready > 0 && run_old > 0 && run_fault > 0);
    gultall_attachment old_grants[] = {{ready, 6}, {run_old, 6}};
    gultall_attachment fault_grants[] = {{ready, 6}, {run_fault, 6}};
    gultall_fs_open_desc open = {sizeof open, 1, 0, PTR(live), sizeof live - 1,
                                    GULTALL_FS_WRITE | GULTALL_FS_TRUNCATE};
    int64_t file = gultall_fs_open(PTR(&open));
    CHECK(file > 0);
    int64_t old = launch(live, "n", old_grants, 2);
    CHECK(old > 0 && gultall_semaphore_acquire(ready) == 0);
    int64_t old_fault = launch(live, "w", fault_grants, 2);
    CHECK(old_fault > 0 && gultall_semaphore_acquire(ready) == 0);
    NOTE("M39D old images ready before source mutation\n");

    gultall_fs_truncate_desc truncate = {sizeof truncate, 1, 0, file, 4097};
    gultall_fs_io_desc write = {sizeof write, 1, 0, file, PTR("changed"), 7, 0};
#ifdef PAGING_EXT4
    // An open acquired before launch must still obey the inode-wide lease.
    CHECK(gultall_fs_truncate(PTR(&truncate)) == -26);
    CHECK(gultall_fs_write(PTR(&write)) == -26);
    open.flags = GULTALL_FS_APPEND;
    open.rights = GULTALL_FS_WRITE;
    int64_t append = gultall_fs_open(PTR(&open));
    CHECK(append > 0);
    write.handle = append;
    CHECK(gultall_fs_write(PTR(&write)) == -26 && gultall_handle_close(append) == 0);
    NOTE("M39D ext4 denies truncate, overwrite and append while mapped\n");
#else
    CHECK(gultall_fs_truncate(PTR(&truncate)) == 0);
    CHECK(gultall_fs_write(PTR(&write)) == 7);
#endif
    replace_image();
    CHECK(gultall_handle_close(file) == 0);
    NOTE("M39D changed and replaced source before releasing child\n");
#ifdef PAGING_EXT4
    if (startup->argc > 1 && args[1][0] == 'c') {
        // The host cuts power with both children still owning the unlinked inode.
        (void)gultall_semaphore_acquire(ready);
        return 84;
    }
#endif
    // Release the faulting child first and wait for its user-visible completion
    // before launching the replacement child and releasing the pinned old child.
    // Keeping `old` alive while the replacement runs also guarantees distinct
    // address-space roots across consecutive completions.
    CHECK(gultall_semaphore_release(run_fault) == 0);
    wait_for(old_fault, GULTALL_PROCESS_FAULTED, 0, 14);
    wait_for(launch(live, "n", 0, 0), GULTALL_PROCESS_EXITED, 23, 0);
    CHECK(gultall_semaphore_release(run_old) == 0);
    wait_for(old, GULTALL_PROCESS_EXITED, 17, 0);
    NOTE("M39D old 17 and fresh 23\n");
#ifdef PAGING_EXT4
    wait_for(launch(live, "t", 0, 0), GULTALL_PROCESS_EXITED, 23, 0);
    NOTE("M39D two threads read the same lazy ext4 page\n");
    wait_for(launch(live, "p", 0, 0), GULTALL_PROCESS_EXITED, 23, 0);
    NOTE("M39D pipe read populated untouched lazy ext4 page\n");
#endif
    CHECK(gultall_handle_close(ready) == 0 && gultall_handle_close(run_old) == 0 &&
          gultall_handle_close(run_fault) == 0);

    wait_for(launch(live, "w", 0, 0), GULTALL_PROCESS_FAULTED, 0, 14);
    wait_for(launch(live, "x", 0, 0), GULTALL_PROCESS_FAULTED, 0, 14);
    if (inject)
        wait_for(launch(live, "f", 0, 0), GULTALL_PROCESS_OUT_OF_MEMORY, 0, 0);
    else
        wait_for(launch(live, "f", 0, 0), GULTALL_PROCESS_EXITED, 31, 0);
#ifdef PAGING_EXT4
    if (inject)
        wait_for(launch(live, "i", 0, 0), GULTALL_PROCESS_FAULTED, 0, 14);
    else
        wait_for(launch(live, "i", 0, 0), GULTALL_PROCESS_EXITED, 37, 0);
    if (cancel_page_in) {
        wait_for(launch(live, "v", 0, 0), GULTALL_PROCESS_TERMINATED, 0, 2);
        NOTE("M40A executable page-in cancelled with termination completion\n");
    }
    open.flags = 0;
    file = gultall_fs_open(PTR(&open));
    CHECK(file > 0);
    write.handle = file;
    write.bytes = 1;
    write.buffer = PTR("\177");
    // A crashing child's asynchronous digest worker holds the inode lease only
    // until hashing finishes; retry ETXTBSY briefly to verify timely release.
    int64_t wrote = -26;
    for (unsigned attempt = 0; attempt < 100 && wrote == -26; ++attempt) {
        wrote = gultall_fs_write(PTR(&write));
        if (wrote == -26) {
            uint64_t now = gultall_monotonic_time();
            gultall_wait_result unused;
            gultall_wait_desc pause = {
                sizeof pause, 1, 1, 0, 0, now + 20000000ULL, PTR(&unused), 0,
            };
            (void)gultall_process_wait(PTR(&pause));
        }
    }
    CHECK(wrote == 1 && gultall_handle_close(file) == 0);
    NOTE("M39D ext4 write succeeds after the final completion\n");
#endif
    remove_image(live);

    // The same ELF must run through ordinary spawn over real virtio-fs.
    wait_for(launch(remote, "f", 0, 0), GULTALL_PROCESS_EXITED, 31, 0);
    NOTE("M39D permissions, cleanup, and virtio-fs execution PASS\n");
    return 0;
}
