#include "../support.h"
#include <stdbool.h>

#define PTR(x) ((uint64_t)(x))
#define NOTE(message) gultall_stdout_write(message, sizeof(message) - 1)
#define CHECK(condition) do { if (!(condition)) { \
    NOTE("M39F assertion failed: " #condition "\n"); \
    gultall_exit_status(1); \
} } while (0)

static uint64_t str_len(const char *s) {
    uint64_t n = 0;
    while (s[n]) ++n;
    return n;
}

static bool str_eq(const char *a, const char *b) {
    while (*a && *a == *b) {
        ++a;
        ++b;
    }
    return *a == *b;
}

static int64_t open_file(const char *path, uint64_t flags, uint64_t rights) {
    gultall_fs_open_desc d = {sizeof d, 1, flags, PTR(path), str_len(path), rights};
    return gultall_fs_open(PTR(&d));
}

static void write_new_file(const char *path, const char *data, uint64_t len) {
    int64_t h = open_file(path, GULTALL_FS_CREATE, GULTALL_FS_WRITE);
    CHECK(h >= 0);
    gultall_fs_io_desc io = {sizeof io, 1, 0, (uint64_t)h, PTR(data), len, 0};
    CHECK(gultall_fs_write(PTR(&io)) == (int64_t)len);
    CHECK(gultall_handle_close((uint64_t)h) == 0);
}

static void remove_file(const char *path) {
    gultall_fs_path_desc d = {sizeof d, 1, 0, PTR(path), str_len(path)};
    CHECK(gultall_fs_remove(PTR(&d)) == 0);
}

static int64_t q_path(uint64_t op, uint64_t flags, const char *path) {
    gultall_fs_quarantine_desc d = {
        sizeof d, 1, flags, op, PTR(path), str_len(path)
    };
    return gultall_fs_quarantine(&d);
}

static int64_t q_handle(uint64_t op, uint64_t handle) {
    gultall_fs_quarantine_desc d = {
        sizeof d, 1, GULTALL_QUARANTINE_HANDLE, op, handle, 0
    };
    return gultall_fs_quarantine(&d);
}

static void sleep_ms(uint64_t ms) {
    gultall_wait_result res = {0};
    gultall_wait_desc w = {
        sizeof w, 1, 1, 0, 0, gultall_monotonic_time() + ms * 1000000ULL, PTR(&res), 0
    };
    gultall_process_wait(PTR(&w));
}

static int64_t spawn_args(const char *path, const char *const *argv, uint64_t argc) {
    gultall_arg args[8];
    CHECK(argc <= 8);
    for (uint64_t i = 0; i < argc; ++i) {
        args[i].address = PTR(argv[i]);
        args[i].bytes = str_len(argv[i]);
    }
    gultall_spawn_environment_desc d = {
        sizeof d, 2, 0, PTR(path), str_len(path), PTR(args), argc, 0, 0, 0, 0
    };
    return gultall_process_spawn(PTR(&d));
}

static void wait_child(uint64_t handle) {
    gultall_wait_result res = {0};
    gultall_wait_desc w = {
        sizeof w, 1, 0, PTR(&handle), 1, 0, PTR(&res), 0
    };
    CHECK(gultall_process_wait(PTR(&w)) == 0);
    CHECK(res.kind == 1 && res.status == 0);
    CHECK(gultall_handle_close(handle) == 0);
}

/* Exercise both orders of mark and launch acceptance, including a later M39d page fault. */
static void test_ordering(const char *bin, const char *ready, const char *go, const char *out) {
    /* 1. Start unmarked binary; wait until ready (launch accepted, .late not yet faulted). */
    const char *argv[] = {bin, ready, go, out};
    int64_t child = spawn_args(bin, argv, 4);
    CHECK(child >= 0);

    bool seen = false;
    for (unsigned tries = 0; tries < 500; ++tries) {
        int64_t h = open_file(ready, 0, GULTALL_FS_READ);
        if (h >= 0) {
            gultall_handle_close((uint64_t)h);
            seen = true;
            break;
        }
        sleep_ms(20);
    }
    CHECK(seen);

    /* 2. Mark binary AFTER launch acceptance while child is running. */
    CHECK(q_path(GULTALL_QUARANTINE_SET, 0, bin) == 0);
    CHECK(q_path(GULTALL_QUARANTINE_QUERY, 0, bin) == 1);

    /* 3. Fresh launch AFTER mark completes MUST be denied with EACCES (-13). */
    CHECK(spawn_args(bin, argv, 4) == -13);

    /* 4. Release already-accepted child to fault in its .late M39d segment. */
    write_new_file(go, "go\n", 3);
    wait_child((uint64_t)child);

    /* 5. Verify child faulted and wrote M39F-LATE-OK. */
    int64_t oh = open_file(out, 0, GULTALL_FS_READ);
    CHECK(oh >= 0);
    char buf[32] = {0};
    gultall_fs_io_desc io = {sizeof io, 1, 0, (uint64_t)oh, PTR(buf), sizeof buf - 1, 0};
    int64_t n = gultall_fs_read(PTR(&io));
    CHECK(n == 13);
    CHECK(str_eq(buf, "M39F-LATE-OK\n"));
    CHECK(gultall_handle_close((uint64_t)oh) == 0);

    /* 6. Clear mark and verify fresh launch succeeds again. */
    CHECK(q_path(GULTALL_QUARANTINE_CLEAR, 0, bin) == 0);
    CHECK(q_path(GULTALL_QUARANTINE_QUERY, 0, bin) == 0);
    remove_file(ready);
    remove_file(out);
    int64_t child2 = spawn_args(bin, argv, 4);
    CHECK(child2 >= 0);
    wait_child((uint64_t)child2);

    NOTE("M39F ordering and M39d page fault PASS\n");
}

/* Exercise syscall 62 edge cases, handle mode, and FS_QUARANTINE atomic create. */
static void test_api(const char *ext4_path, const char *ram_path) {
    /* Invalid flags/ops */
    gultall_fs_quarantine_desc bad = {
        sizeof bad, 1, GULTALL_QUARANTINE_NOFOLLOW | GULTALL_QUARANTINE_HANDLE,
        GULTALL_QUARANTINE_QUERY, 0, 0
    };
    CHECK(gultall_fs_quarantine(&bad) == -22);
    bad.flags = 0;
    bad.operation = 99;
    bad.target = PTR(ext4_path);
    bad.target_bytes = str_len(ext4_path);
    CHECK(gultall_fs_quarantine(&bad) == -22);

    /* Atomic FS_CREATE | FS_QUARANTINE on ramfs must fail with -95 without creating a file. */
    CHECK(open_file(ram_path, GULTALL_FS_CREATE | GULTALL_FS_QUARANTINE, GULTALL_FS_WRITE) == -95);
    CHECK(open_file(ram_path, 0, GULTALL_FS_READ) == -2);

    /* Atomic FS_CREATE | FS_QUARANTINE on ext4 creates a marked file immediately. */
    int64_t h = open_file(ext4_path, GULTALL_FS_CREATE | GULTALL_FS_QUARANTINE,
                          GULTALL_FS_WRITE | GULTALL_FS_METADATA);
    CHECK(h >= 0);
    CHECK(q_handle(GULTALL_QUARANTINE_QUERY, (uint64_t)h) == 1);
    /* Repeated authorized set & clear succeed. */
    CHECK(q_handle(GULTALL_QUARANTINE_SET, (uint64_t)h) == 0);
    CHECK(q_handle(GULTALL_QUARANTINE_CLEAR, (uint64_t)h) == 0);
    CHECK(q_handle(GULTALL_QUARANTINE_CLEAR, (uint64_t)h) == 0);
    CHECK(q_handle(GULTALL_QUARANTINE_QUERY, (uint64_t)h) == 0);
    CHECK(gultall_handle_close((uint64_t)h) == 0);
    remove_file(ext4_path);

    /* Backend-dependent lookup for an absent 256-byte component (R-M39f-02):
     * native ext4 directory lookup returns ENOENT (-2), while virtio-fs
     * lookup returns ENAMETOOLONG (-36). */
    char long_ext4[300];
    const char *ext_prefix = "/home/alice/";
    uint64_t p = 0;
    while (ext_prefix[p]) {
        long_ext4[p] = ext_prefix[p];
        ++p;
    }
    for (uint64_t i = 0; i < 256; ++i) long_ext4[p++] = 'a';
    long_ext4[p] = '\0';
    CHECK(q_path(GULTALL_QUARANTINE_QUERY, 0, long_ext4) == -2);

    char long_host[300];
    const char *host_prefix = "/mnt/host/";
    p = 0;
    while (host_prefix[p]) {
        long_host[p] = host_prefix[p];
        ++p;
    }
    for (uint64_t i = 0; i < 256; ++i) long_host[p++] = 'b';
    long_host[p] = '\0';
    CHECK(q_path(GULTALL_QUARANTINE_QUERY, 0, long_host) == -36);

    NOTE("M39F native API PASS\n");
}

/* Verify eager-staging ext4 launch denial on a sparse executable (size > sectors * 512). */
static void test_sparse(const char *path) {
    int64_t h = open_file(path, 0, GULTALL_FS_WRITE | GULTALL_FS_METADATA | GULTALL_FS_TRUNCATE);
    CHECK(h >= 0);
    gultall_fs_metadata meta = {0};
    gultall_fs_metadata_desc md = {sizeof md, 1, 0, (uint64_t)h, PTR(&meta)};
    CHECK(gultall_fs_stat(PTR(&md)) == 0);
    CHECK(meta.bytes > 0);
    gultall_fs_truncate_desc td = {sizeof td, 1, 0, (uint64_t)h, meta.bytes + 65536};
    CHECK(gultall_fs_truncate(PTR(&td)) == 0);
    CHECK(gultall_handle_close((uint64_t)h) == 0);

    CHECK(q_path(GULTALL_QUARANTINE_SET, 0, path) == 0);
    const char *argv[1] = {path};
    CHECK(spawn_args(path, argv, 1) == -13);

    CHECK(q_path(GULTALL_QUARANTINE_CLEAR, 0, path) == 0);
    int64_t child = spawn_args(path, argv, 1);
    CHECK(child >= 0);
    wait_child((uint64_t)child);
    NOTE("M39F eager sparse launch PASS\n");
}

/* Unlink last name of an open marked file; either close immediately or hold until killed. */
static void test_unlink_open(const char *path, bool hold, const char *ready_path) {
    int64_t h = open_file(path, 0, GULTALL_FS_READ | GULTALL_FS_METADATA);
    CHECK(h >= 0);
    CHECK(q_handle(GULTALL_QUARANTINE_QUERY, (uint64_t)h) == 1);
    remove_file(path);
    /* Still readable as data while open after unlink. */
    char buf[16] = {0};
    gultall_fs_io_desc io = {sizeof io, 1, 0, (uint64_t)h, PTR(buf), 4, 0};
    CHECK(gultall_fs_read(PTR(&io)) == 4);
    if (!hold) {
        CHECK(gultall_handle_close((uint64_t)h) == 0);
        NOTE("M39F unlink-open-close PASS\n");
        return;
    }
    write_new_file(ready_path, "held\n", 5);
    for (;;) {
        sleep_ms(100);
    }
}

int payload_main(const gultall_startup *startup) {
    const char *const *argv = (const char *const *)startup->argv;
    if (startup->argc < 2) return 2;
    if (str_eq(argv[1], "order")) {
        CHECK(startup->argc == 6);
        test_ordering(argv[2], argv[3], argv[4], argv[5]);
        return 0;
    }
    if (str_eq(argv[1], "api")) {
        CHECK(startup->argc == 4);
        test_api(argv[2], argv[3]);
        return 0;
    }
    if (str_eq(argv[1], "unlink-close")) {
        CHECK(startup->argc == 3);
        test_unlink_open(argv[2], false, 0);
        return 0;
    }
    if (str_eq(argv[1], "unlink-hold")) {
        CHECK(startup->argc == 4);
        test_unlink_open(argv[2], true, argv[3]);
        return 0;
    }
    if (str_eq(argv[1], "sparse")) {
        CHECK(startup->argc == 3);
        test_sparse(argv[2]);
        return 0;
    }
    return 2;
}
