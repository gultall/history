#include <sys/gultall.h>
#include "native.h"
#include "gultall.h"

#include <errno.h>
#include <limits.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <time.h>

/* Native syscall numbers and wire structures come from the C SDK. Keep
 * signed native errors out of pointers, byte counts and libc's errno. */
static int error(int64_t result) {
    return result < 0 ? (int)-result : 0;
}

int pd_thread_create(void (*entry)(void), void *argument, size_t stack_size, uint64_t *handle) {
    gultall_thread_desc req = {
        sizeof(req), 1, 0, (uintptr_t)entry, (uintptr_t)argument, stack_size,
    };
    int64_t result = gultall_thread_create((uintptr_t)&req);
    if (result < 0)
        return error(result);
    *handle = result;
    return 0;
}

int pd_thread_join(uint64_t handle) {
    return error(gultall_thread_join(handle));
}

void pd_thread_close(uint64_t handle) {
    gultall_handle_close(handle);
}

void pd_thread_exit(void) {
    gultall_thread_exit(0);
}

int pd_read_link(const char *path, void *buffer, size_t capacity, ssize_t *count) {
    if (!capacity)
        return EINVAL;
    gultall_fs_open_desc desc = {
        sizeof(desc), 1, GULTALL_FS_NOFOLLOW, (uintptr_t)path, strlen(path),
        GULTALL_FS_METADATA,
    };
    int64_t handle = gultall_fs_open((uintptr_t)&desc);
    if (handle == -EISDIR)
        return EINVAL;
    if (handle < 0)
        return error(handle);

    int64_t result = gultall_fs_read_link_prefix(handle, buffer, capacity);
    gultall_handle_close(handle);
    if (result < 0)
        return error(result);
    *count = result;
    return 0;
}

int pd_symlink(const char *target, const char *path) {
    gultall_fs_symlink_desc req = {
        sizeof(req), 1, 0, (uintptr_t)target, strlen(target), (uintptr_t)path, strlen(path),
    };
    return error(gultall_fs_symlink((uintptr_t)&req));
}

int pd_rename(const char *old_path, const char *new_path) {
    gultall_fs_rename_desc req = {
        sizeof(req), 1, 0, (uintptr_t)old_path, strlen(old_path),
        (uintptr_t)new_path, strlen(new_path),
    };
    return error(gultall_fs_rename((uintptr_t)&req));
}

int pd_getcwd(char *buffer, size_t capacity) {
    if (!capacity)
        return EINVAL;
    gultall_fs_buffer_desc req = {sizeof(req), 1, 0, (uintptr_t)buffer, capacity - 1};
    int64_t result = gultall_fs_getcwd((uintptr_t)&req);
    if (result < 0)
        return error(result);
    buffer[result] = 0;
    return 0;
}

int pd_chdir(const char *path) {
    gultall_fs_path_desc req = {sizeof(req), 1, 0, (uintptr_t)path, strlen(path)};
    return error(gultall_fs_chdir((uintptr_t)&req));
}

int pd_realpath(const char *path, char *out, char **result) {
    if (!path)
        return EINVAL;
    size_t length = strlen(path);
    if (out) {
        int64_t count = gultall_fs_resolve_path(path, length, out, PATH_MAX - 1);
        if (count < 0)
            return count == -ERANGE ? ENAMETOOLONG : error(count);
        out[count] = 0;
        *result = out;
        return 0;
    }

    char *buffer = NULL;
    for (size_t capacity = 128; ; capacity *= 2) {
        char *next = realloc(buffer, capacity);
        if (!next) {
            free(buffer);
            return ENOMEM;
        }
        buffer = next;
        int64_t count = gultall_fs_resolve_path(path, length, buffer, capacity - 1);
        if (count >= 0) {
            buffer[count] = 0;
            *result = buffer;
            return 0;
        }
        if (count != -ERANGE || capacity > SIZE_MAX / 2) {
            free(buffer);
            return count == -ERANGE ? ENAMETOOLONG : error(count);
        }
    }
}

void pd_log(const char *message) {
    size_t left = strlen(message);
    while (left) {
        ssize_t n;
        if (pd_write(2, message, left, &n) || n <= 0)
            return;
        message += n;
        left -= n;
    }
}

uint64_t gultall_native_process_id(void) {
    return gultall_process_id();
}
