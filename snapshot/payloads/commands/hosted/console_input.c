#include "../common.h"

static uint64_t input_handle;
#define GULTALL_COMMAND_STDIN_HANDLE input_handle
#include "../stdin.h"

int64_t __gultall_console_input(void);

/* Hosted tools share the native single-continuation seat-to-byte adapter. */
int64_t hosted_command_console_read(void *data, uint64_t size) {
    if (!input_handle) {
        int64_t handle = __gultall_console_input();
        if (handle < 0)
            return handle;
        input_handle = (uint64_t)handle;
    }
    return command_stdin(data, size);
}

int hosted_command_console_close(void *cookie) {
    (void)cookie;
    command_stdin_close();
    if (input_handle) {
        gultall_handle_close(input_handle);
        input_handle = 0;
    }
    return 0;
}

/* Keep hosted append on the native atomic append path until mlibc exposes
 * hosted-cursor append. The caller owns and closes the returned handle. */
int64_t hosted_command_open_append(const char *path) {
    return open_path(path, GULTALL_FS_APPEND | GULTALL_FS_CREATE_OR_OPEN,
                     GULTALL_FS_WRITE);
}

int64_t hosted_command_append(uint64_t handle, const void *data, uint64_t size) {
    return io(30, handle, (void *)data, size, 0);
}

int64_t hosted_command_close(uint64_t handle) {
    return gultall_handle_close(handle);
}
