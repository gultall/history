#define PAYLOAD_NORMAL
#include "fs_support.h"

static void verify(int condition, unsigned line) {
    if (condition) return;
    char message[] = "M25B FAIL line 000\n";
    for (unsigned i = 18; i-- > 15;) {
        message[i] = '0' + line % 10;
        line /= 10;
    }
    gultall_console_write(PTR(message), sizeof(message) - 1);
    gultall_exit_status(1);
}
#define CHECK(condition) verify((condition), __LINE__)

#define SHARE "/mnt/host"
#define SOURCE SHARE "/left/probe"
#define TARGET SHARE "/right/moved"
#define NATIVE_PRESSURE "/tmp/native-pressure"

static int64_t rename_bytes(const char *old, uint64_t old_count,
                            const char *new, uint64_t new_count) {
    gultall_fs_rename_desc rename = {
        56, 1, 0, PTR(old), old_count, PTR(new), new_count
    };
    return gultall_fs_rename(PTR(&rename));
}

#define RENAME(old, new) rename_bytes(old, sizeof(old) - 1, new, sizeof(new) - 1)

static gultall_fs_metadata metadata(int64_t handle) {
    gultall_fs_metadata output;
    gultall_fs_metadata_desc stat = {40, 1, 0, handle, PTR(&output)};
    CHECK(gultall_fs_stat(PTR(&stat)) == 0);
    return output;
}

// Lookups can be retried while deferred FORGET releases the retained host FDs.
static void check_after_pressure(const char *path, uint64_t len, uint64_t kind) {
    uint64_t start = gultall_monotonic_time();
    uint64_t flags = kind == GULTALL_FS_DIRECTORY_KIND ? GULTALL_FS_DIRECTORY : 0;
    int64_t handle;
    while ((handle = open_file(path, len, flags, GULTALL_FS_METADATA)) < 0) {
        CHECK(handle == -12 && gultall_monotonic_time() - start < 5000000000ULL);
    }
    CHECK(handle > 0);
    gultall_fs_metadata stat = metadata(handle);
    CHECK(stat.kind == kind && stat.bytes == 0);
    CHECK(gultall_handle_close(handle) == 0);
}

#define CHECK_AFTER_PRESSURE(path, kind) check_after_pressure(path, sizeof(path) - 1, kind)

static int pressure(void) {
    // These test inputs exceed the deliberately small daemon fd limit.
    int64_t handles[150];
    unsigned count = 0;
    for (; count < sizeof(handles) / sizeof(handles[0]); ++count) {
        char path[] = SHARE "/pressure-000";
        unsigned n = count;
        for (unsigned i = sizeof(path) - 1; i-- > sizeof(path) - 4;) {
            path[i] = '0' + n % 10;
            n /= 10;
        }
        int64_t opened = OPEN(path, 0, GULTALL_FS_METADATA);
        if (opened == -12) break;
        CHECK(opened > 0);
        handles[count] = opened;
    }
    CHECK(count > 0 && count < sizeof(handles) / sizeof(handles[0]));
    // A valid ENFILE reply can follow host publication for each create call.
    CHECK(OPEN(SHARE "/pressure-created", GULTALL_FS_CREATE, GULTALL_FS_METADATA) == -12);
    CHECK(PATH(28, SHARE "/pressure-mkdir", 0) == -12);
    CHECK(OPEN(SHARE "/pressure-open-directory",
               GULTALL_FS_CREATE | GULTALL_FS_DIRECTORY, GULTALL_FS_METADATA) == -12);

    // Daemon descriptor pressure leaves native creation and its errors independent.
    int64_t native = OPEN(NATIVE_PRESSURE, GULTALL_FS_CREATE, GULTALL_FS_METADATA);
    CHECK(native > 0);
    CHECK(OPEN(NATIVE_PRESSURE, GULTALL_FS_CREATE, GULTALL_FS_METADATA) == -17);
    int64_t alias = OPEN(NATIVE_PRESSURE, 0, GULTALL_FS_METADATA);
    CHECK(alias > 0 && metadata(alias).inode == metadata(native).inode);
    CHECK(gultall_handle_close(alias) == 0 && gultall_handle_close(native) == 0);
    CHECK(PATH(34, NATIVE_PRESSURE, 0) == 0);
    CHECK(OPEN(NATIVE_PRESSURE, GULTALL_FS_CREATE, GULTALL_FS_ENUMERATE) == -22);
    CHECK(OPEN(NATIVE_PRESSURE, 0, GULTALL_FS_METADATA) == -2);

    for (unsigned i = 0; i < count; ++i) CHECK(gultall_handle_close(handles[i]) == 0);

    CHECK_AFTER_PRESSURE(SHARE "/pressure-000", GULTALL_FS_FILE_KIND);
    CHECK_AFTER_PRESSURE(SHARE "/pressure-created", GULTALL_FS_FILE_KIND);
    CHECK_AFTER_PRESSURE(SHARE "/pressure-mkdir", GULTALL_FS_DIRECTORY_KIND);
    CHECK_AFTER_PRESSURE(SHARE "/pressure-open-directory", GULTALL_FS_DIRECTORY_KIND);
    REPORT("M25B FD PRESSURE PASS\n");
    return 0;
}

static void check_enumeration(void) {
    int64_t dir = OPEN(SHARE, 2, 4 | 8);
    CHECK(dir > 0);
    char name[64];
    gultall_fs_entry entry = {.inode = 999};
    gultall_fs_enumerate_desc list = {64, 1, 0, dir, 2, PTR(name), 0, PTR(&entry)};
    CHECK(gultall_fs_enumerate(PTR(&list)) == -34 && entry.inode == 999);
    list.capacity = sizeof(name);
    CHECK(gultall_fs_enumerate(PTR(&list)) == 1 && entry.next_cookie > 2);
    uint64_t cookie = entry.next_cookie;
    // A reserved but nonresident page passes interval validation and faults
    // during copyout. Try each output independently on the same open.
    int64_t hole = gultall_reserve(4096);
    CHECK(hole > 0);
    list.cookie = cookie;
    for (unsigned i = 0; i < 4; ++i) {
        list.buffer = hole;
        entry.inode = 999;
        CHECK(gultall_fs_enumerate(PTR(&list)) == -14 && entry.inode == 999);
        list.buffer = PTR(name);
        list.result = hole;
        for (unsigned j = 0; j < sizeof(name); ++j) name[j] = '!';
        CHECK(gultall_fs_enumerate(PTR(&list)) == -14);
        for (unsigned j = 0; j < sizeof(name); ++j) CHECK(name[j] == '!');
        list.result = PTR(&entry);
    }
    CHECK(gultall_release(hole, 4096) == 0);
    list.cookie = cookie + 1;
    CHECK(gultall_fs_enumerate(PTR(&list)) == -22 && entry.inode == 999);
    list.cookie = cookie;
    CHECK(gultall_fs_enumerate(PTR(&list)) == 1 && entry.next_cookie == cookie + 1);

    int64_t other_dir = OPEN(SHARE, 2, GULTALL_FS_ENUMERATE);
    CHECK(other_dir > 0);
    list.handle = other_dir;
    list.cookie = cookie;
    CHECK(gultall_fs_enumerate(PTR(&list)) == -22);
    list.handle = dir;
    int64_t result;
    while ((result = gultall_fs_enumerate(PTR(&list))) == 1) {
        CHECK(entry.next_cookie > list.cookie);
        list.cookie = entry.next_cookie;
    }
    CHECK(result == 0);
    CHECK(gultall_handle_close(dir) == 0 && gultall_handle_close(other_dir) == 0);
}

int payload_main(const gultall_startup *startup) {
    if (startup->argc > 1) return pressure();
    CHECK(PATH(28, SHARE "/left", 0) == 0);
    CHECK(PATH(28, SHARE "/right", 0) == 0);
    CHECK(PATH(28, SHARE "/left", 0) == -17);
    CHECK(PATH(34, SHARE, 1) == -16);
    CHECK(OPEN(SHARE "/escape", 0, GULTALL_FS_READ) == -95);
    check_enumeration();

    const char prefix[] = SHARE "/";
    char long_path[sizeof(prefix) - 1 + 256];
    for (unsigned i = 0; i < sizeof(long_path); ++i) {
        long_path[i] = i < sizeof(prefix) - 1 ? prefix[i] : 'x';
    }
    CHECK(open_file(long_path, sizeof(long_path) - 1, 0, GULTALL_FS_METADATA) == -2);
    CHECK(open_file(long_path, sizeof(long_path), 0, GULTALL_FS_METADATA) == -36);
    CHECK(path_call(28, long_path, sizeof(long_path), 0) == -36);

    int64_t file = OPEN(SOURCE, 1, 1 | 2 | 8 | 16);
    CHECK(file > 0);
    CHECK(OPEN(SOURCE, 1, GULTALL_FS_WRITE) == -17);
    unsigned char block[1152];
    for (unsigned i = 0; i < sizeof(block); ++i) block[i] = (unsigned char)(i % 251);
    gultall_fs_io_desc io = {56, 1, 0, file, PTR(block), sizeof(block), 0};
    CHECK(gultall_fs_write(PTR(&io)) == sizeof(block));
    CHECK(metadata(file).bytes == sizeof(block));
    CHECK(gultall_fs_read(PTR(&io)) == sizeof(block));
    CHECK(OPEN(SHARE "/left/probe/..", 2, GULTALL_FS_ENUMERATE) == -20);
    CHECK(PATH(34, SHARE "/left", 1) == -39);
    CHECK(RENAME(SOURCE, "/tmp/cross") == -18);
    int64_t old = OPEN(TARGET, 1, GULTALL_FS_METADATA);
    CHECK(old > 0);
    CHECK(RENAME(SOURCE, TARGET) == 0);
    CHECK(OPEN(SOURCE, 0, 1) == -2);
    int64_t alias = OPEN(TARGET, 0, 1 | 8);
    CHECK(alias > 0);
    CHECK(metadata(file).inode == metadata(alias).inode);
    CHECK(metadata(old).inode != metadata(alias).inode && metadata(old).bytes == 0);
    CHECK(PATH(34, TARGET, 0) == 0);
    CHECK(OPEN(TARGET, 0, 1) == -2);
    for (unsigned i = 0; i < sizeof(block); ++i) block[i] = 255;
    CHECK(gultall_fs_read(PTR(&io)) == sizeof(block));
    for (unsigned i = 0; i < sizeof(block); ++i) CHECK(block[i] == (unsigned char)(i % 251));
    gultall_fs_truncate_desc trunc = {40, 1, 0, file, 1300};
    CHECK(gultall_fs_truncate(PTR(&trunc)) == 0);
    io.offset = sizeof(block);
    io.bytes = 200;
    CHECK(gultall_fs_read(PTR(&io)) == 148);
    for (unsigned i = 0; i < 148; ++i) CHECK(block[i] == 0);
    CHECK(gultall_handle_close(alias) == 0 && gultall_handle_close(old) == 0);
    CHECK(gultall_handle_close(file) == 0);

    CHECK(PATH(35, SHARE "/left", 0) == 0);
    char name[64];
    gultall_fs_buffer_desc cwd = {40, 1, 0, PTR(name), sizeof(name)};
    CHECK(gultall_fs_getcwd(PTR(&cwd)) == sizeof(SHARE "/left") - 1);
    CHECK(RENAME(SHARE "/left", SHARE "/moved") == 0);
    CHECK(gultall_fs_getcwd(PTR(&cwd)) == -2);
    CHECK(RENAME(SHARE "/escape", SHARE "/left") == 0);
    CHECK(gultall_fs_getcwd(PTR(&cwd)) == -2);
    CHECK(OPEN(SHARE "/left", 2, GULTALL_FS_ENUMERATE) == -95);
    CHECK(RENAME(SHARE "/left", SHARE "/escape") == 0);
    CHECK(PATH(35, "..", 0) == 0);
    CHECK(gultall_fs_getcwd(PTR(&cwd)) == sizeof(SHARE) - 1);
    CHECK(PATH(35, "..", 0) == 0);
    CHECK(gultall_fs_getcwd(PTR(&cwd)) == sizeof("/mnt") - 1);

    CHECK(PATH(28, SHARE "/moved/child", 0) == 0);
    CHECK(PATH(35, SHARE "/moved/child", 0) == 0);
    CHECK(gultall_fs_getcwd(PTR(&cwd)) == sizeof(SHARE "/moved/child") - 1);
    CHECK(RENAME(SHARE "/moved", SHARE "/ancestor") == 0);
    CHECK(RENAME(SHARE "/escape", SHARE "/moved") == 0);
    CHECK(gultall_fs_getcwd(PTR(&cwd)) == -2);
    CHECK(OPEN(SHARE "/moved/child", 2, GULTALL_FS_ENUMERATE) == -95);
    CHECK(RENAME(SHARE "/moved", SHARE "/escape") == 0);
    CHECK(RENAME(SHARE "/ancestor", SHARE "/moved") == 0);
    CHECK(gultall_fs_getcwd(PTR(&cwd)) == sizeof(SHARE "/moved/child") - 1);
    CHECK(PATH(35, "/mnt", 0) == 0);
    CHECK(PATH(34, SHARE "/moved/child", 1) == 0);

    CHECK(PATH(34, SHARE "/moved", 1) == 0);
    CHECK(PATH(34, SHARE "/right", 1) == 0);

    int64_t deny = OPEN(SHARE "/deny", 0, GULTALL_FS_READ);
    CHECK(deny > 0);
    io.handle = deny;
    io.bytes = 1;
    io.offset = 0;
    CHECK(gultall_fs_read(PTR(&io)) == -13);
    CHECK(gultall_handle_close(deny) == 0);

    CHECK(RENAME(SHARE "/for-guest", SHARE "/renamed-by-guest") == 0);
    CHECK(OPEN(SHARE "/for-guest", 0, 1) == -2);
    CHECK(PATH(34, SHARE "/remove-by-guest", 0) == 0);
    REPORT("M25B NATIVE ABI PASS\n");
    return 0;
}
