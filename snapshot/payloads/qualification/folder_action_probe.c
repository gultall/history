#include "../support.h"
#include <stdbool.h>

#define PTR(x) ((uint64_t)(x))
#define CHECK(test) do { if (!(test)) { \
    static const char why[] = "M39G failed: " #test "\n"; \
    gultall_stdout_write(why, sizeof why - 1); \
    gultall_exit_status(1); \
} } while (0)

static uint64_t length(const char *s) {
    uint64_t n = 0;
    while (s[n]) ++n;
    return n;
}

static int64_t open_file(const char *path, uint64_t flags, uint64_t rights) {
    gultall_fs_open_desc d = {sizeof d, 1, flags, PTR(path), length(path), rights};
    return gultall_fs_open(PTR(&d));
}

#ifdef FOLDER_ACTION_RECORDER
/* Child records a NUL-delimited byte stream through a relative path, so the
 * witness also proves the requested startup working directory. */
int payload_main(const gultall_startup *startup) {
    int64_t file = open_file("recorded", GULTALL_FS_CREATE, GULTALL_FS_WRITE);
    CHECK(file > 0);
    const char *const *args = (const char *const *)startup->argv;
    uint64_t offset = 0;
    for (uint64_t i = 1; i < startup->argc; ++i) {
        uint64_t count = length(args[i]) + 1;
        gultall_fs_io_desc io = {sizeof io, 1, 0, (uint64_t)file, PTR(args[i]), count, offset};
        CHECK(gultall_fs_write(PTR(&io)) == (int64_t)count);
        offset += count;
    }
    CHECK(gultall_handle_close((uint64_t)file) == 0);
    return 0;
}
#else

static void wait_child(uint64_t handle) {
    gultall_wait_result result = {0};
    gultall_wait_desc wait = {
        sizeof wait, 1, 0, PTR(&handle), 1, 0, PTR(&result), 0
    };
    CHECK(gultall_process_wait(PTR(&wait)) == 0);
    CHECK(result.kind == 1 && result.status == 0);
    CHECK(gultall_handle_close(handle) == 0);
}

static int probe(const char *path, bool memory_pressure, uint64_t expected_media) {
    int64_t opened = open_file(path, GULTALL_FS_DIRECTORY, GULTALL_FS_METADATA);
    CHECK(opened > 0);
    uint64_t directory = (uint64_t)opened;
    char folder[512];
    gultall_fs_directory_path_desc location = {
        {sizeof location, 2, 0, PTR(folder), sizeof folder}, directory,
    };
    CHECK(gultall_fs_getcwd(PTR(&location)) > 0);
    /* R-M39g-03: Call 36 v2 negative contracts. */
    location.base.flags = 1;
    CHECK(gultall_fs_getcwd(PTR(&location)) == -95);
    location.base.flags = 0;
    location.base.size = sizeof(gultall_fs_buffer_desc);
    CHECK(gultall_fs_getcwd(PTR(&location)) == -22);
    location.base.size = sizeof location;

    uint64_t kind = GULTALL_MEDIA_UNKNOWN;
    gultall_storage_desc media = {
        sizeof media, 1, GULTALL_STORAGE_MEDIA, directory, PTR(&kind), 0, 0,
    };
    CHECK(gultall_storage(PTR(&media)) == 0 && kind == expected_media);
    /* R-M39g-03: Call 50 media negative contracts. */
    media.flags = GULTALL_STORAGE_MOUNT | GULTALL_STORAGE_MEDIA;
    CHECK(gultall_storage(PTR(&media)) == -22);
    media.flags = GULTALL_STORAGE_MEDIA;
    media.mount_path = PTR(folder);
    CHECK(gultall_storage(PTR(&media)) == -22);
    media.mount_path = 0;
    media.capacity = sizeof folder;
    CHECK(gultall_storage(PTR(&media)) == -22);
    media.capacity = 0;
    media.flags = 4;
    CHECK(gultall_storage(PTR(&media)) == -95);
    media.flags = GULTALL_STORAGE_MEDIA;

    /* R-M39g-02: Call 50 media output spanning writable and unmapped pages
     * must fail with EFAULT (-14) and leave the writable prefix untouched. */
    {
        int64_t page1 = gultall_reserve(4096);
        int64_t page2 = gultall_reserve(4096);
        CHECK(page1 > 0 && page2 == page1 + 4096);
        CHECK(gultall_allocate((uint64_t)page1, 4096, 3) == page1);
        uint8_t *tail = (uint8_t *)(uint64_t)(page1 + 4092);
        tail[0] = 0xAA;
        tail[1] = 0xBB;
        tail[2] = 0xCC;
        tail[3] = 0xDD;
        media.result = PTR(tail);
        CHECK(gultall_storage(PTR(&media)) == -14);
        CHECK(tail[0] == 0xAA && tail[1] == 0xBB && tail[2] == 0xCC && tail[3] == 0xDD);
        CHECK(gultall_release((uint64_t)page1, 4096) == 0);
        CHECK(gultall_release((uint64_t)page2, 4096) == 0);
        media.result = PTR(&kind);
    }

    const char manifest[] = ".folder.jsonc";
    gultall_fs_open_child_desc read_manifest = {
        {sizeof read_manifest, 4, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW,
         PTR(manifest), sizeof manifest - 1, GULTALL_FS_READ}, directory,
    };
    int64_t child_file = gultall_fs_open(PTR(&read_manifest));
    CHECK(child_file > 0);
    CHECK(gultall_handle_close((uint64_t)child_file) == 0);
    /* R-M39g-03: Call 27 v4 empty path returns ENOENT (-2); disallowed
     * non-empty direct-child names return EINVAL (-22). */
    read_manifest.base.path_bytes = 0;
    CHECK(gultall_fs_open(PTR(&read_manifest)) == -2);
    const char *bad_names[] = {".", "..", "a/b"};
    for (uint64_t i = 0; i < sizeof bad_names / sizeof bad_names[0]; ++i) {
        read_manifest.base.path = PTR(bad_names[i]);
        read_manifest.base.path_bytes = length(bad_names[i]);
        CHECK(gultall_fs_open(PTR(&read_manifest)) == -22);
    }

    gultall_fs_quarantine_desc mark = {
        sizeof mark, 1, GULTALL_QUARANTINE_HANDLE, GULTALL_QUARANTINE_QUERY,
        directory, 0,
    };
    const char executable[] = "/bin/true";
    gultall_spawn_folder_desc launch = {
        {sizeof launch, 7, 0, PTR(executable), sizeof executable - 1, 0, 0, 0, 0, 0, 0},
        directory,
    };
    CHECK(gultall_fs_quarantine(&mark) == 0);
    mark.operation = GULTALL_QUARANTINE_SET;
    CHECK(gultall_fs_quarantine(&mark) == 0);
    CHECK(gultall_process_spawn(PTR(&launch)) == -13);
    mark.operation = GULTALL_QUARANTINE_CLEAR;
    CHECK(gultall_fs_quarantine(&mark) == 0);
    int64_t child = gultall_process_spawn(PTR(&launch));
    CHECK(child > 0);
    wait_child((uint64_t)child);
    if (memory_pressure) {
        const uint64_t chunk = 64ULL << 20;
        /* The qualification VM has 1 GiB. Reserve enough slots to reach
         * backing exhaustion even if most of that RAM is initially free. */
        uint64_t allocations[24];
        uint64_t used = 0;
        for (; used < sizeof allocations / sizeof allocations[0]; ++used) {
            int64_t mapping = gultall_reserve(chunk);
            CHECK(mapping > 0);
            int64_t result = gultall_allocate((uint64_t)mapping, chunk, 3);
            if (result == -12) {
                CHECK(gultall_release((uint64_t)mapping, chunk) == 0);
                break;
            }
            CHECK(result == mapping);
            allocations[used] = (uint64_t)mapping;
        }
        CHECK(used > 0 && used < sizeof allocations / sizeof allocations[0]);
        char *data = (char *)allocations[0];
        for (uint64_t i = 0; i < chunk; ++i) data[i] = 'x';
        gultall_arg argument = {PTR(data), chunk};
        launch.base.arguments = PTR(&argument);
        launch.base.argument_count = 1;
        int64_t exhausted = gultall_process_spawn(PTR(&launch));
        while (used) CHECK(gultall_release(allocations[--used], chunk) == 0);
        CHECK(exhausted == -12);
        launch.base.arguments = 0;
        launch.base.argument_count = 0;
        child = gultall_process_spawn(PTR(&launch));
        CHECK(child > 0);
        wait_child((uint64_t)child);
    }
    CHECK(gultall_handle_close(directory) == 0);
    return 0;
}

static void write_witness(const char *name, const char *text) {
    int64_t file = open_file(name, GULTALL_FS_CREATE, GULTALL_FS_WRITE);
    CHECK(file > 0);
    uint64_t count = length(text);
    gultall_fs_io_desc io = {sizeof io, 1, 0, (uint64_t)file, PTR(text), count, 0};
    CHECK(gultall_fs_write(PTR(&io)) == (int64_t)count);
    CHECK(gultall_handle_close((uint64_t)file) == 0);
}

static int check_absent_streams(void) {
    gultall_input_event ev;
    CHECK(gultall_stdin_is_console() == -13);
    CHECK(gultall_stdin_read(&ev, sizeof ev) == -13);
    CHECK(gultall_stdout_write("x", 1) == -13);
    CHECK(gultall_stderr_write("x", 1) == -13);
    write_witness("absent-stream-ok", "ok\n");
    return 0;
}

static int check_background_streams(void) {
    gultall_input_event ev;
    CHECK(gultall_stdin_is_console() == 1);
    CHECK(gultall_stdin_read(&ev, sizeof ev) == -13);
    CHECK(gultall_stdout_write("bg-out\n", 7) == 7);
    CHECK(gultall_stderr_write("bg-err\n", 7) == 7);
    write_witness("bg-stream-ok", "ok\n");
    return 0;
}

int payload_main(const gultall_startup *startup) {
    const char *const *args = (const char *const *)startup->argv;
    CHECK(startup->argc >= 2);
    CHECK(args[1][0] == '-' && args[1][1] && !args[1][2]);
    if (startup->argc == 2) {
        if (args[1][1] == 'a') return check_absent_streams();
        if (args[1][1] == 'b') return check_background_streams();
    }
    if (startup->argc == 3 && (args[1][1] == 'p' || args[1][1] == 'm' || args[1][1] == 'r')) {
        uint64_t expected = args[1][1] == 'r' ? GULTALL_MEDIA_REMOVABLE : GULTALL_MEDIA_FIXED;
        return probe(args[2], args[1][1] == 'm', expected);
    }
    CHECK(false);
    return 1;
}
#endif
