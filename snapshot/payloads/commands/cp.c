#include "common.h"

typedef struct {
    uint64_t source, target, cookie, source_length, target_length;
    gultall_fs_metadata src, dst;
} level;

static bool same(const gultall_fs_metadata *a, const gultall_fs_metadata *b) {
    return a->instance == b->instance && a->inode == b->inode;
}

/* Paths include their trailing NUL in length. Preserve prefixes when growing. */
static bool child(user_buffer *path, const char *name, uint64_t count) {
    if (path->length < 2) return false;
    --path->length;
    return (path->data[path->length - 1] == '/' || user_append(path, "/", 1)) &&
           user_append(path, name, count) && user_append(path, "", 1);
}

/* Walk resolved parents so .., mount points, and symlink aliases cannot
 * disguise a destination inside the source. Check before creating anything. */
static int64_t check_parent(const gultall_fs_metadata *source, const char *target) {
    path_operand p = parse_path_operand(target);
    user_buffer path = {0};
    int64_t result = -12;
    if (!(p.basename ? user_append(&path, target, p.basename) : user_append(&path, ".", 1)) ||
        !user_append(&path, "", 1)) goto done;
    gultall_fs_metadata previous = {0};
    for (;;) {
        int64_t dir = open_path((char *)path.data, GULTALL_FS_DIRECTORY, GULTALL_FS_METADATA);
        if (dir < 0) { result = dir; break; }
        gultall_fs_metadata current;
        result = metadata(dir, &current);
        gultall_handle_close(dir);
        if (result < 0) break;
        if (same(&current, source)) { result = -22; break; }
        if (same(&current, &previous)) break;
        previous = current;
        if (!child(&path, "..", 2)) { result = -12; break; }
    }
done:
    user_free(&path);
    return result;
}

/* Do not truncate until identity and quarantine checks succeed. Recursive
 * descent never follows a pre-existing destination symlink. */
static int64_t open_target(const char *name, bool directory, bool *mark_existing, bool recursive) {
    uint64_t flags = directory ? GULTALL_FS_DIRECTORY : 0;
    uint64_t rights = GULTALL_FS_METADATA;
    if (!directory) rights |= GULTALL_FS_WRITE | GULTALL_FS_TRUNCATE;
    uint64_t existing = flags;
    if (recursive) existing |= GULTALL_FS_NOFOLLOW | (directory ? 0 : GULTALL_FS_REGULAR);
    int64_t h = open_path(name, existing, rights);
    if (h != -2) return h;
    h = open_path(name, flags | GULTALL_FS_CREATE | (*mark_existing ? GULTALL_FS_QUARANTINE : 0), rights);
    if (h >= 0) *mark_existing = false;
    return h == -17 ? open_path(name, existing, rights) : h;
}

static unsigned char bytes[4096];

static int copy_file(uint64_t src, const char *source, const char *target, bool recursive) {
    gultall_fs_metadata a, b;
    int64_t r = metadata(src, &a);
    if (r < 0 || a.kind != GULTALL_FS_FILE_KIND) return error("cp", source, r < 0 ? r : -22);
    int64_t mark = quarantine_query_handle(src);
    if (mark < 0 && mark != -95) return error("cp", source, mark);
    bool mark_existing = mark == 1;
    int64_t dst = open_target(target, false, &mark_existing, recursive);
    if (dst < 0) return error("cp", target, dst);
    const char *failed = target;
    r = metadata(dst, &b);
    if (r < 0) goto done;
    if (b.kind != GULTALL_FS_FILE_KIND) { r = -22; goto done; }
    if (same(&a, &b)) { failed = "source and destination are the same file"; r = -22; goto done; }
    if (mark_existing && (r = quarantine_set_handle(dst)) < 0) goto done;
    r = truncate_file(dst);
    if (r < 0) goto done;
    uint64_t offset = 0;
    for (;;) {
        r = io(29, src, bytes, sizeof bytes, offset);
        if (r < 0) { failed = source; break; }
        if (!r) break;
        int64_t n = io(30, dst, bytes, r, offset);
        if (n != r) { r = n < 0 ? n : -5; break; }
        offset += r;
    }
done:
    gultall_handle_close(dst);
    return r < 0 ? error("cp", failed, r) : 0;
}

static int copy_link(uint64_t src, const char *source, const char *target) {
    /* Call 48 cannot create a marked link atomically. Refuse to strip it. */
    int64_t mark = quarantine_query_handle(src);
    if (mark != 0) return error("cp", source, mark < 0 ? mark : -95);
    int64_t n = gultall_fs_read_link(src, bytes, sizeof bytes);
    if (n < 0) return error("cp", source, n);
    gultall_fs_symlink_desc d = {sizeof d, 1, 0, PTR(bytes), n, PTR(target), user_strlen(target)};
    int64_t r = gultall_fs_symlink(PTR(&d));
    return r < 0 ? error("cp", target, r) : 0;
}

static int descend(user_buffer *stack, const user_buffer *from, const user_buffer *to) {
    const char *source = (char *)from->data, *target = (char *)to->data;
    int64_t src = open_path(source, GULTALL_FS_DIRECTORY | GULTALL_FS_NOFOLLOW,
                            GULTALL_FS_ENUMERATE | GULTALL_FS_METADATA);
    if (src < 0) return error("cp", source, src);
    level next = {.source = src, .source_length = from->length, .target_length = to->length};
    const char *failed = source;
    int64_t dst = -1, r = metadata(src, &next.src);
    if (r < 0) goto fail;
    int64_t mark = quarantine_query_handle(src);
    if (mark < 0 && mark != -95) { r = mark; goto fail; }
    failed = target;
    if (!stack->length) {
        r = check_parent(&next.src, target);
        if (r < 0) goto fail;
    }
    /* A directory moved into this walk must not make it recurse forever. */
    level *parents = (void *)stack->data;
    for (uint64_t i = 0; i < stack->length / sizeof(level); ++i) {
        if (same(&next.src, &parents[i].dst) || same(&next.src, &parents[i].src)) {
            r = -22;
            goto fail;
        }
    }
    bool mark_existing = mark == 1;
    dst = open_target(target, true, &mark_existing, true);
    if (dst < 0) { r = dst; goto fail; }
    next.target = dst;
    r = metadata(dst, &next.dst);
    if (r < 0) goto fail;
    if (same(&next.src, &next.dst)) { r = -22; goto fail; }
    if (mark_existing && (r = quarantine_set_handle(dst)) < 0) goto fail;
    if (user_append(stack, &next, sizeof next)) return 0;
    r = -12;
fail:
    if (dst >= 0) gultall_handle_close(dst);
    gultall_handle_close(src);
    return error("cp", failed, r);
}

static void pop(user_buffer *stack) {
    stack->length -= sizeof(level);
    level *top = (void *)(stack->data + stack->length);
    gultall_handle_close(top->source);
    gultall_handle_close(top->target);
}

/* Iterative depth-first walk. A level owns both handles until EOF or error. */
static int copy_tree(user_buffer *from, user_buffer *to) {
    user_buffer stack = {0};
    int status = descend(&stack, from, to);
    while (!status && stack.length) {
        level *top = (void *)(stack.data + stack.length - sizeof *top);
        from->length = top->source_length;
        to->length = top->target_length;
        from->data[from->length - 1] = to->data[to->length - 1] = 0;
        char name[256];
        gultall_fs_entry e;
        gultall_fs_enumerate_desc d = {sizeof d, 1, 0, top->source, top->cookie,
                                         PTR(name), sizeof name, PTR(&e)};
        int64_t r = gultall_fs_enumerate(PTR(&d));
        if (r < 0) { status = error("cp", (char *)from->data, r); break; }
        if (!r) { pop(&stack); continue; }
        top->cookie = e.next_cookie;
        if ((e.name_bytes == 1 && name[0] == '.') ||
            (e.name_bytes == 2 && name[0] == '.' && name[1] == '.')) continue;
        if (!child(from, name, e.name_bytes) || !child(to, name, e.name_bytes)) {
            status = error("cp", "path", -12);
            break;
        }
        if (e.kind == GULTALL_FS_DIRECTORY_KIND) {
            status = descend(&stack, from, to);
            continue;
        }
        const char *source = (char *)from->data, *target = (char *)to->data;
        bool link = e.kind == GULTALL_FS_SYMLINK_KIND;
        int64_t h = open_path(source, GULTALL_FS_NOFOLLOW | (link ? 0 : GULTALL_FS_REGULAR),
                              GULTALL_FS_METADATA | (link ? 0 : GULTALL_FS_READ));
        if (h < 0) { status = error("cp", source, h); break; }
        status = link ? copy_link(h, source, target) : copy_file(h, source, target, true);
        gultall_handle_close(h);
    }
    while (stack.length) pop(&stack);
    user_free(&stack);
    return status;
}

int payload_main(const gultall_startup *startup) {
    const char *const *args = (const void *)startup->argv;
    const char *source = args[1], *destination_path = args[2];
    bool recursive = command_get(&native_command_result, "recursive")->count ||
                     command_get(&native_command_result, "recursive-upper")->count;
    int64_t src = open_path(source, recursive ? GULTALL_FS_NOFOLLOW : 0,
                            GULTALL_FS_METADATA | (recursive ? 0 : GULTALL_FS_READ));
    if (src < 0 && src != -21) return error("cp", source, src);
    bool directory = src == -21;
    if (directory && !recursive) {
        user_log log = {.diagnostic = true};
        diagnostic_text(&log, "cp: -r not specified; omitting directory '");
        diagnostic_text(&log, source);
        diagnostic_text(&log, "'\n");
        user_log_flush(&log);
        return 1;
    }
    user_buffer from = {0}, to = {0};
    int status = 1;
    path_operand operand = parse_path_operand(source), dest = parse_path_operand(destination_path);
    if (!user_append(&from, source, operand.bytes + 1) ||
        !user_append(&to, destination_path, dest.bytes + 1)) goto nomem;
    int64_t dir = probe_directory(destination_path);
    if (dir >= 0) {
        if (operand.end == operand.basename) { error("cp", source, -22); goto done; }
        if (!child(&to, source + operand.basename, operand.end - operand.basename)) goto nomem;
    } else if ((dir != -2 && dir != -20) || (dest.requires_directory && !directory)) {
        error("cp", destination_path, dir);
        goto done;
    } else if (directory && dest.requires_directory) {
        to.length = dest.end + 1;
        to.data[dest.end] = 0;
    }
    const char *target = (char *)to.data;
    if (directory) {
        status = copy_tree(&from, &to);
    } else {
        if (recursive) {
            gultall_fs_metadata meta;
            int64_t r = metadata(src, &meta);
            if (r < 0) { error("cp", source, r); goto done; }
            if (meta.kind == GULTALL_FS_SYMLINK_KIND) {
                status = copy_link(src, source, target);
                goto done;
            }
            gultall_handle_close(src);
            src = open_path(source, GULTALL_FS_NOFOLLOW | GULTALL_FS_REGULAR,
                            GULTALL_FS_READ | GULTALL_FS_METADATA);
            if (src < 0) { error("cp", source, src); goto done; }
        }
        status = copy_file(src, source, target, recursive);
    }
    goto done;
nomem:
    error("cp", source, -12);
done:
    if (src >= 0) gultall_handle_close(src);
    user_free(&from);
    user_free(&to);
    return status;
}
