#include "../lib/gultall.h"

#define PTR(p) ((uintptr_t)(p))

struct launch {
    gultall_pipe_ends gate, output, error;
    int64_t child;
};

static int64_t read_stream(uint64_t handle, char *bytes, uint64_t length) {
    gultall_fs_io_desc read = {sizeof read, 1, 0, handle, PTR(bytes), length, 0};
    return gultall_fs_read(PTR(&read));
}

static int check_stream(uint64_t handle, const char *expected, uint64_t length, unsigned stream) {
    char bytes[64];
    int64_t result = read_stream(handle, bytes, sizeof bytes);
    gultall_handle_close(handle);
    if (result != (int64_t)length)
        return 0;
    for (uint64_t i = 0; i < length; ++i)
        if (bytes[i] != expected[i]) return 0;
    if (stream == 1)
        return gultall_stdout_write(bytes, length) == result;
    return gultall_stderr_write(bytes, length) == result;
}

static int start(struct launch *child) {
    static const char name[] = "/tests/m46a_native";
    if (gultall_pipe_create(&child->gate) < 0 || gultall_pipe_create(&child->output) < 0
        || gultall_pipe_create(&child->error) < 0)
        return 0;
    gultall_arg argument = {PTR(name), sizeof name - 1};
    uint64_t grants[] = {child->gate.read, GULTALL_FS_READ};
    gultall_spawn_streams_desc spawn = {
        .base.base = {
            .size = sizeof spawn, .version = 4,
            .path = PTR(name), .path_bytes = sizeof name - 1,
            .arguments = PTR(&argument), .argument_count = 1,
            .grants = PTR(grants), .grant_count = 1,
        },
        .stdout_handle = child->output.write,
        .stderr_handle = child->error.write,
    };
    child->child = gultall_process_spawn(PTR(&spawn));
    gultall_handle_close(child->gate.read);
    gultall_handle_close(child->output.write);
    gultall_handle_close(child->error.write);
    return child->child > 0;
}

static int finish(struct launch *child) {
    gultall_wait_result result = {0};
    gultall_wait_desc wait = {sizeof wait, 1, 0, PTR(&child->child), 1, 0, PTR(&result), 0};
    int64_t waited = gultall_process_wait(PTR(&wait));
    gultall_handle_close(child->child);
    if (waited != 0 || result.kind != GULTALL_PROCESS_EXITED || result.status != 0)
        return 0;
    static const char out[] = "M46A native PIE stdout: PASS\n";
    static const char err[] = "M46A native PIE stderr: PASS\n";
    return check_stream(child->output.read, out, sizeof out - 1, 1)
        && check_stream(child->error.read, err, sizeof err - 1, 2);
}

int payload_main(const gultall_startup *startup) {
    (void)startup;
    struct launch children[2];
    for (unsigned i = 0; i < 2; ++i)
        if (!start(&children[i])) return 1;
    for (unsigned i = 0; i < 2; ++i) {
        char ready;
        if (read_stream(children[i].output.read, &ready, 1) != 1 || ready != 'R')
            return 2;
    }
    static const char witness = 'N';
    for (unsigned i = 0; i < 2; ++i) {
        gultall_fs_io_desc write = {
            sizeof write, 1, 0, children[i].gate.write, PTR(&witness), 1, 0
        };
        if (gultall_fs_write(PTR(&write)) != 1)
            return 3;
        gultall_handle_close(children[i].gate.write);
    }
    for (unsigned i = 0; i < 2; ++i)
        if (!finish(&children[i])) return 4;
    static const char passed[] = "M46A overlapping native launches: PASS\n";
    return gultall_stdout_write(passed, sizeof passed - 1) == sizeof passed - 1 ? 0 : 5;
}
