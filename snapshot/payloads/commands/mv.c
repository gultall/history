#include "common.h"

static int64_t entry_metadata(const char *path, gultall_fs_metadata *info) {
    int64_t handle = open_path(path, GULTALL_FS_NOFOLLOW, GULTALL_FS_METADATA);
    if (handle < 0) return handle;
    int64_t result = metadata(handle, info);
    gultall_handle_close(handle);
    return result;
}

/* A looping final link can be replaced. Errors resolving its parents still
 * propagate, and the rename itself checks mutation authority. */
static int64_t replaceable_loop(const char *target) {
    gultall_fs_metadata info;
    int64_t result = entry_metadata(target, &info);
    if (result < 0) return result;
    return info.kind == GULTALL_FS_SYMLINK_KIND ? 0 : -40;
}

static bool same_file(const gultall_fs_metadata *a, const gultall_fs_metadata *b) {
    return a->instance == b->instance && a->inode == b->inode;
}

static int64_t open_regular(const char *path, uint64_t rights, const gultall_fs_metadata *expected) {
    int64_t handle = open_path(path, 0, rights | GULTALL_FS_METADATA);
    if (handle < 0) return handle;
    gultall_fs_metadata actual;
    int64_t result = metadata(handle, &actual);
    if (result == 0 && (actual.kind != GULTALL_FS_FILE_KIND || !same_file(&actual, expected)))
        result = -116;
    if (result == 0) return handle;
    gultall_handle_close(handle);
    return result;
}

static int copy_then_remove(const char *source, const char *target) {
    gultall_fs_metadata original, destination;
    int64_t result = entry_metadata(source, &original);
    if (result < 0) return error("mv", source, result);
    if (original.kind != GULTALL_FS_FILE_KIND) return error("mv", source, -18);
    int64_t input = open_regular(source, GULTALL_FS_READ, &original);
    if (input < 0) return error("mv", source, input);
    int64_t q = quarantine_query_handle(input);
    if (q < 0 && q != -95) {
        gultall_handle_close(input);
        return error("mv", source, q);
    }
    bool quarantined = q == 1;

    const uint64_t rights = GULTALL_FS_WRITE | GULTALL_FS_TRUNCATE;
    const char *failed = target;
    int64_t output;
    bool existing = false;
    result = entry_metadata(target, &destination);
    if (result == -2) {
        uint64_t flags = GULTALL_FS_CREATE | (quarantined ? GULTALL_FS_QUARANTINE : 0);
        output = open_path(target, flags, rights | GULTALL_FS_METADATA);
    } else if (result < 0) {
        output = result;
    } else if (destination.kind != GULTALL_FS_FILE_KIND || same_file(&original, &destination)) {
        output = destination.kind == GULTALL_FS_DIRECTORY_KIND ? -21 : -22;
    } else {
        output = open_regular(target, rights, &destination);
        existing = output >= 0;
    }
    if (output < 0) {
        result = output;
    } else if (quarantined && existing) {
        result = quarantine_set_handle(output);
        if (result == 0) result = truncate_file(output);
    } else {
        result = truncate_file(output);
    }
    static unsigned char buffer[4096];
    uint64_t offset = 0;
    while (result == 0) {
        int64_t count = io(29, input, buffer, sizeof buffer, offset);
        if (count <= 0) {
            result = count;
            failed = source;
            break;
        }
        int64_t written = io(30, output, buffer, (uint64_t)count, offset);
        if (written != count) {
            result = written < 0 ? written : -5;
            break;
        }
        offset += (uint64_t)count;
    }
    if (result == 0) {
        gultall_fs_metadata copy, current;
        failed = target;
        result = metadata(output, &copy);
        if (result == 0) result = entry_metadata(target, &current);
        if (result == 0 && !same_file(&copy, &current)) result = -116;
        if (result == 0) {
            failed = source;
            result = entry_metadata(source, &current);
            if (result == 0 && !same_file(&original, &current)) result = -116;
            if (result == 0) result = path_call(34, source, 0);
        }
    }
    if (output >= 0) gultall_handle_close(output);
    gultall_handle_close(input);
    return result < 0 ? error("mv", failed, result) : 0;
}

int payload_main(const gultall_startup *startup) {
    const char **argv = (void *)startup->argv;
    path_operand source = parse_path_operand(argv[1]);
    path_operand destination = parse_path_operand(argv[2]);
    const char *target = destination.spelling;
    if (!source.end) return error("mv", source.spelling, source.bytes ? -22 : -2);
    user_buffer path = {0};
    int64_t directory = probe_directory(target);
    if (directory >= 0) {
        if (!user_append(&path, target, destination.bytes) ||
            (!destination.requires_directory && !user_append(&path, "/", 1)) ||
            !user_append(&path, source.spelling + source.basename, source.end - source.basename) ||
            !user_append(&path, "", 1)) {
            user_free(&path);
            return error("mv", target, -12);
        }
        target = (const char *)path.data;
    } else {
        if (destination.requires_directory) return error("mv", target, directory);
        if (directory == -40) directory = replaceable_loop(target);
        if (directory < 0 && directory != -2 && directory != -20)
            return error("mv", target, directory);
    }

    gultall_fs_rename_desc operation = {
        sizeof operation, 1, source.requires_directory ? GULTALL_FS_RENAME_SOURCE_DIRECTORY : 0,
        PTR(source.spelling), source.end, PTR(target), user_strlen(target)
    };
    int64_t result = gultall_fs_rename(PTR(&operation));
    int status;
    if (result == -18 && !source.requires_directory)
        status = copy_then_remove(source.spelling, target);
    else
        status = result < 0 ? error("mv", target, result) : 0;
    user_free(&path);
    return status;
}
