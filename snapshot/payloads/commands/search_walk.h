#ifndef GULTALL_SEARCH_WALK_H
#define GULTALL_SEARCH_WALK_H

#include "common.h"

typedef struct {
    uint64_t handle, cookie, path_bytes, inode, instance;
} search_directory;

/* The callback borrows the pathname (including its terminating NUL) and the
 * observed metadata. A negative result is diagnosed as a local path error.
 * Each open description retains its own enumeration cookie until ascent. */
typedef int64_t (*search_visit)(void *, const char *, const gultall_fs_metadata *);
typedef void (*search_error)(void *, const char *, int64_t);
typedef int64_t (*search_check)(void *);

typedef struct {
    search_visit visit;
    search_error error;
    search_check check;
} search_callbacks;

/* Return the first traversal error, or a negative check result when the
 * consumer stops the walk. Every exit closes the open ancestor descriptions. */
static inline int64_t search_walk_with(const char *root, void *context,
                                       search_callbacks callbacks) {
    user_buffer path = {0}, stack = {0}, name = {0};
    int64_t failure = 0;
    path_operand operand = parse_path_operand(root);
    if (!user_append(&path, root, operand.bytes) || !user_append(&path, "", 1) ||
        !user_grow(&name, 4096)) {
        callbacks.error(context, root, -12);
        failure = -12;
        goto done;
    }

    for (bool first = true;; first = false) {
        int64_t stopped = callbacks.check(context);
        if (stopped < 0) {
            failure = stopped;
            break;
        }
        const char *current = (const char *)path.data;
        /* Count to the final component while retaining the user's spelling for
         * output. DIRECTORY + NOFOLLOW checks the same entry without opening a
         * final symlink target. All-separator paths still resolve to root. */
        uint64_t count = first && operand.end ? operand.end : path.length - 1;
        bool directory = first && operand.requires_directory;
        int64_t handle = 0;
        if (!directory)
            handle = open_counted_path(current, count, GULTALL_FS_NOFOLLOW, GULTALL_FS_METADATA);
        if (directory || handle == -21)
            handle = open_counted_path(current, count, GULTALL_FS_NOFOLLOW | GULTALL_FS_DIRECTORY,
                                       GULTALL_FS_METADATA | GULTALL_FS_ENUMERATE);
        int64_t status = handle;
        gultall_fs_metadata info;
        if (handle >= 0) status = metadata(handle, &info);
        if (status >= 0) status = callbacks.visit(context, current, &info);
        if (status >= 0 && info.kind == GULTALL_FS_DIRECTORY_KIND) {
            const search_directory *ancestors = (const void *)stack.data;
            for (uint64_t i = 0; i < stack.length / sizeof *ancestors; ++i) {
                if (info.inode == ancestors[i].inode && info.instance == ancestors[i].instance) {
                    status = -40;
                    break;
                }
            }
            if (status >= 0) {
                search_directory frame = {handle, 0, path.length - 1, info.inode, info.instance};
                if (user_append(&stack, &frame, sizeof frame)) handle = -1;
                else status = -12;
            }
        }
        if (handle >= 0) gultall_handle_close(handle);
        if (status < 0) {
            callbacks.error(context, current, status);
            if (!failure) failure = status;
        }

        bool child = false;
        while (stack.length) {
            stopped = callbacks.check(context);
            if (stopped < 0) {
                failure = stopped;
                goto done;
            }
            search_directory *frame = (void *)(stack.data + stack.length - sizeof *frame);
            path.length = frame->path_bytes + 1;
            path.data[frame->path_bytes] = 0;
            gultall_fs_entry entry;
            gultall_fs_enumerate_desc read = {
                sizeof read, 1, 0, frame->handle, frame->cookie,
                PTR(name.data), name.capacity, PTR(&entry)
            };
            status = gultall_fs_enumerate(PTR(&read));
            if (status == -34) {
                if (name.capacity <= UINT64_MAX / 2 && user_grow(&name, name.capacity * 2)) continue;
                status = -12;
            }
            if (status <= 0) {
                if (status < 0) {
                    callbacks.error(context, (const char *)path.data, status);
                    if (!failure) failure = status;
                }
                gultall_handle_close(frame->handle);
                stack.length -= sizeof *frame;
                continue;
            }
            frame->cookie = entry.next_cookie;
            if (name.data[0] == '.' && (entry.name_bytes == 1 ||
                (entry.name_bytes == 2 && name.data[1] == '.'))) continue;
            --path.length;
            if ((!path.length || path.data[path.length - 1] == '/' ||
                 user_append(&path, "/", 1)) &&
                user_append(&path, name.data, entry.name_bytes) &&
                user_append(&path, "", 1)) {
                child = true;
                break;
            }
            path.data[frame->path_bytes] = 0;
            callbacks.error(context, (const char *)path.data, -12);
            if (!failure) failure = -12;
        }
        if (!child) break;
    }

done:
    while (stack.length) {
        stack.length -= sizeof(search_directory);
        search_directory *frame = (void *)(stack.data + stack.length);
        gultall_handle_close(frame->handle);
    }
    user_free(&name);
    user_free(&stack);
    user_free(&path);
    return failure;
}

typedef struct {
    const char *command;
    void *context;
    search_visit visit;
} command_walk;

static inline int64_t command_visit(void *opaque, const char *path,
                                    const gultall_fs_metadata *info) {
    command_walk *walk = opaque;
    return walk->visit(walk->context, path, info);
}

static inline void command_error(void *opaque, const char *path, int64_t code) {
    const command_walk *walk = opaque;
    error(walk->command, path, code);
}

static inline int64_t command_check(void *opaque) {
    (void)opaque;
    return output_failed ? -5 : 0;
}

static inline bool search_walk(const char *command, const char *root, void *context,
                               search_visit visit) {
    command_walk walk = {command, context, visit};
    search_callbacks callbacks = {command_visit, command_error, command_check};
    return search_walk_with(root, &walk, callbacks) == 0 && !output_failed;
}

#endif
