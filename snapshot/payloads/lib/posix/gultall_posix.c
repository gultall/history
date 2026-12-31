#include "gultall_posix.h"
#include "../../user_memory.h"

#define PTR(value) ((uint64_t)(value))

static int64_t open_handle(const char *path, uint64_t flags, uint64_t rights) {
    gultall_fs_open_desc desc = {sizeof desc, 1, flags, PTR(path), user_strlen(path), rights};
    return gultall_fs_open(PTR(&desc));
}

static int64_t stat_handle(uint64_t handle, gultall_fs_metadata *out) {
    gultall_fs_metadata_desc desc = {sizeof desc, 1, 0, handle, PTR(out)};
    return gultall_fs_stat(PTR(&desc));
}

int64_t gultall_posix_open(const char *path, unsigned mode, gultall_posix_file *out) {
    uint64_t rights;
    switch (mode) {
    case GULTALL_POSIX_RDONLY: rights = GULTALL_FS_READ; break;
    case GULTALL_POSIX_WRONLY: rights = GULTALL_FS_WRITE; break;
    case GULTALL_POSIX_RDWR: rights = GULTALL_FS_READ | GULTALL_FS_WRITE; break;
    default: return -22;
    }
    int64_t handle = open_handle(path, 0, rights | GULTALL_FS_METADATA);
    if (handle < 0) return handle;

    gultall_fs_metadata data;
    int64_t result = stat_handle(handle, &data);
    if (!result && data.kind != GULTALL_FS_FILE_KIND) result = -95;
    if (result < 0) {
        gultall_handle_close(handle);
        return result;
    }
    *out = (gultall_posix_file){(uint64_t)handle, 0};
    return 0;
}

static int64_t close_handle(uint64_t *handle) {
    if (!*handle) return -9;
    int64_t result = gultall_handle_close(*handle);
    *handle = 0;
    return result;
}

int64_t gultall_posix_close(gultall_posix_file *file) {
    return close_handle(&file->handle);
}

static int64_t transfer(gultall_posix_file *file, uint64_t buffer, size_t size, bool writing) {
    gultall_fs_io_desc desc = {sizeof desc, 1, 0, file->handle, buffer, size, file->offset};
    int64_t result = writing ? gultall_fs_write(PTR(&desc)) : gultall_fs_read(PTR(&desc));
    if (result > 0) file->offset += result;
    return result;
}

int64_t gultall_posix_read(gultall_posix_file *file, void *buffer, size_t size) {
    return transfer(file, PTR(buffer), size, false);
}

int64_t gultall_posix_write(gultall_posix_file *file, const void *buffer, size_t size) {
    return transfer(file, PTR(buffer), size, true);
}

int64_t gultall_posix_mmap(const void *addr, size_t length, unsigned prot, unsigned mode,
                            const gultall_posix_file *file, uint64_t offset) {
    return gultall_mmap(PTR(addr), length, prot, mode, file ? file->handle : 0, offset);
}

int64_t gultall_posix_munmap(const void *addr, size_t length) {
    return gultall_munmap(PTR(addr), length);
}

int64_t gultall_posix_msync(const void *addr, size_t length, unsigned flags) {
    return gultall_msync(PTR(addr), length, flags);
}

int64_t gultall_posix_stat_path(const char *path, gultall_posix_stat *out) {
    int64_t handle = open_handle(path, 0, GULTALL_FS_METADATA);
    if (handle == -21) handle = open_handle(path, GULTALL_FS_DIRECTORY, GULTALL_FS_METADATA);
    if (handle < 0) return handle;

    gultall_fs_metadata data;
    int64_t result = stat_handle(handle, &data);
    gultall_handle_close(handle);
    if (result < 0) return result;
    *out = (gultall_posix_stat){data.instance, data.inode, data.kind, data.bytes};
    return 0;
}

int64_t gultall_posix_getcwd(char *buffer, size_t size) {
    if (!size) return -22;
    gultall_fs_buffer_desc desc = {sizeof desc, 1, 0, PTR(buffer), size - 1};
    int64_t result = gultall_fs_getcwd(PTR(&desc));
    if (result >= 0) buffer[result] = 0;
    return result;
}

int64_t gultall_posix_unlink(const char *path) {
    gultall_fs_path_desc desc = {sizeof desc, 1, 0, PTR(path), user_strlen(path)};
    return gultall_fs_remove(PTR(&desc));
}

int64_t gultall_posix_stream_read(void *buffer, size_t size) {
    return gultall_stdin_read(buffer, size);
}

int64_t gultall_posix_stream_write(unsigned stream, const void *buffer, size_t size) {
    if (stream == GULTALL_POSIX_STDOUT) return gultall_stdout_write(buffer, size);
    if (stream == GULTALL_POSIX_STDERR) return gultall_stderr_write(buffer, size);
    return -9;
}

static void counted_strings(gultall_arg *out, const char *const *strings, size_t count) {
    for (size_t i = 0; i < count; ++i)
        out[i] = (gultall_arg){PTR(strings[i]), user_strlen(strings[i])};
}

int64_t gultall_posix_spawn(const char *path, const char *const *argv, size_t argc,
                         const char *const *env, size_t envc,
                         const gultall_posix_file *input, const gultall_posix_file *output,
                         const gultall_posix_file *diagnostic, gultall_posix_child *out) {
    if ((input && !input->handle) || (output && !output->handle)
        || (diagnostic && !diagnostic->handle)) return -9;
    if (argc > SIZE_MAX / sizeof(gultall_arg) || envc > SIZE_MAX / sizeof(gultall_arg) - argc)
        return -75;
    user_buffer storage = {0};
    if (!user_grow(&storage, (argc + envc) * sizeof(gultall_arg))) return -12;

    gultall_arg *args = (void *)storage.data;
    gultall_arg *environment = envc ? args + argc : NULL;
    counted_strings(args, argv, argc);
    counted_strings(environment, env, envc);
    gultall_spawn_streams_desc desc = {
        .base.base = {
            .size = sizeof desc, .version = 4, .path = PTR(path), .path_bytes = user_strlen(path),
            .arguments = PTR(args), .argument_count = argc,
            .environment = PTR(environment), .environment_count = envc,
        },
        .stdin_handle = input ? input->handle : GULTALL_STREAM_INHERIT_IF_AVAILABLE,
        .stdout_handle = output ? output->handle : GULTALL_STREAM_INHERIT_IF_AVAILABLE,
        .stderr_handle = diagnostic ? diagnostic->handle : GULTALL_STREAM_INHERIT_IF_AVAILABLE,
    };
    int64_t result = gultall_process_spawn(PTR(&desc));
    user_free(&storage);
    if (result < 0) return result;
    out->handle = result;
    return 0;
}

int64_t gultall_posix_wait(const gultall_posix_child *child, gultall_posix_completion *out) {
    gultall_wait_result value;
    gultall_wait_desc desc = {sizeof desc, 1, 0, PTR(&child->handle), 1, 0, PTR(&value), 0};
    int64_t result = gultall_process_wait(PTR(&desc));
    if (result < 0) return result;
    *out = (gultall_posix_completion){value.kind, value.status, value.detail};
    return 0;
}

int64_t gultall_posix_child_close(gultall_posix_child *child) {
    return close_handle(&child->handle);
}
