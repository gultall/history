#ifndef GULTALL_HOSTED_NATIVE_FILE_H
#define GULTALL_HOSTED_NATIVE_FILE_H

#include "../../lib/gultall.h"
#include <errno.h>
#include <stdbool.h>
#include <stdio.h>
#include <string.h>

static inline int64_t native_status(int64_t result) {
    if (result < 0) {
        errno = (int)-result;
        return -1;
    }
    return result;
}

static inline int64_t native_open(const char *path, uint64_t flags, uint64_t rights) {
    gultall_fs_open_desc request = {
        sizeof(request), 1, flags, (uintptr_t)path, strlen(path), rights,
    };
    return native_status(gultall_fs_open((uintptr_t)&request));
}

static inline int64_t native_open_acl(const char *path, uint64_t flags, uint64_t rights,
                                      const unsigned char *policy, size_t policy_bytes) {
    gultall_fs_open_acl_desc request = {
        {sizeof(request), 3, flags, (uintptr_t)path, strlen(path), rights},
        0, (uintptr_t)policy, policy_bytes,
    };
    return native_status(gultall_fs_open_acl(&request));
}

static inline int64_t native_acl_inspect_handle(uint64_t handle, unsigned char *buffer, size_t bytes) {
    gultall_fs_acl_desc request = {
        sizeof(request), 1, GULTALL_ACL_HANDLE | GULTALL_ACL_TYPED, GULTALL_ACL_INSPECT,
        handle, 0, (uintptr_t)buffer, bytes,
    };
    return native_status(gultall_fs_acl(&request));
}

static inline int native_acl_set_access_handle(uint64_t handle, const unsigned char *policy,
                                               size_t bytes) {
    gultall_fs_acl_desc request = {
        sizeof(request), 1, GULTALL_ACL_HANDLE | GULTALL_ACL_TYPED, GULTALL_ACL_SET_ACCESS,
        handle, 0, (uintptr_t)policy, bytes,
    };
    return native_status(gultall_fs_acl(&request));
}

static inline int64_t native_create_child(uint64_t parent, const char *leaf, bool directory) {
    gultall_fs_open_hosted_desc request = {
        {sizeof(request), 6,
         GULTALL_FS_HOSTED_CURSOR | GULTALL_FS_CREATE |
             (directory ? GULTALL_FS_DIRECTORY : 0),
         (uintptr_t)leaf, strlen(leaf), directory ? 0 : GULTALL_FS_WRITE},
        parent,
    };
    return native_status(gultall_fs_open((uintptr_t)&request));
}

static inline int native_stat(uint64_t handle, gultall_fs_metadata *metadata) {
    gultall_fs_metadata_desc request = {sizeof(request), 1, 0, handle, (uintptr_t)metadata};
    return native_status(gultall_fs_stat((uintptr_t)&request));
}

static inline int native_remove(uint64_t handle) {
    gultall_fs_remove_handle_desc request = {sizeof(request), 3, 0, 0, 0, handle};
    return native_status(gultall_fs_remove((uintptr_t)&request));
}

/* The caller owns the handle and keeps it pinned after fclose, so it can
 * conditionally publish or roll back the exact object. */
struct native_stream {
    uint64_t handle;
    uint64_t offset;
};

static inline ssize_t native_transfer(struct native_stream *stream, void *data,
                                      size_t size, bool writing) {
    gultall_fs_io_desc request = {
        sizeof(request), 1, 0, stream->handle, (uintptr_t)data, size, stream->offset,
    };
    int64_t transferred = native_status(
        writing ? gultall_fs_write((uintptr_t)&request) : gultall_fs_read((uintptr_t)&request));
    if (transferred > 0)
        stream->offset += transferred;
    return transferred;
}

static inline ssize_t native_reader(void *cookie, char *data, size_t size) {
    return native_transfer(cookie, data, size, false);
}

static inline ssize_t native_writer(void *cookie, const char *data, size_t size) {
    return native_transfer(cookie, (void *)data, size, true);
}

static inline FILE *native_input(struct native_stream *stream) {
    FILE *file = fopencookie(stream, "r", (cookie_io_functions_t){.read = native_reader});
    if (file)
        setvbuf(file, NULL, _IOFBF, BUFSIZ);
    return file;
}

static inline FILE *native_output(struct native_stream *stream) {
    FILE *file = fopencookie(stream, "w", (cookie_io_functions_t){.write = native_writer});
    if (file)
        setvbuf(file, NULL, _IOFBF, BUFSIZ);
    return file;
}

static inline int native_publish(const char *stage, gultall_fs_metadata source,
                                 const char *path, const gultall_fs_metadata *target) {
    uint64_t flags = GULTALL_FS_RENAME_MATCH_SOURCE;
    flags |= target ? GULTALL_FS_RENAME_MATCH_DEST | GULTALL_FS_RENAME_PRESERVE_DEST_ACL
                    : GULTALL_FS_RENAME_NO_REPLACE;
    gultall_fs_rename_expected_desc request = {
        sizeof(request), 2, flags,
        (uintptr_t)stage, strlen(stage), (uintptr_t)path, strlen(path),
        source.instance, source.inode,
        target ? target->instance : 0, target ? target->inode : 0,
    };
    return native_status(gultall_fs_rename((uintptr_t)&request));
}

#endif
