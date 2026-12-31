#include "input.h"
#include "native_file.h"
#include <inttypes.h>

struct lines {
    FILE *file;
    char *line;
    size_t capacity, size;
    bool available, failed;
};

static bool next(struct lines *lines) {
    ssize_t size = getline(&lines->line, &lines->capacity, lines->file);
    lines->available = size >= 0;
    if (!lines->available && !feof(lines->file))
        lines->failed = true;
    lines->size = size >= 0 ? (size_t)size : 0;
    return lines->available;
}

static bool starts(const struct lines *lines, const char *prefix) {
    size_t size = strlen(prefix);
    return lines->available && lines->size >= size && !memcmp(lines->line, prefix, size);
}

static bool number(const char **at, uint64_t *out) {
    const char *p = *at;
    uint64_t value = 0;
    if (*p < '0' || *p > '9')
        return false;
    do {
        unsigned digit = *p++ - '0';
        if (value > (UINT64_MAX - digit) / 10)
            return false;
        value = value * 10 + digit;
    } while (*p >= '0' && *p <= '9');
    *out = value;
    *at = p;
    return true;
}

struct range {
    uint64_t offset, count;
};

static bool range(const char **at, struct range *range) {
    range->count = 1;
    if (!number(at, &range->offset))
        return false;
    if (**at == ',') {
        ++*at;
        if (!number(at, &range->count))
            return false;
    }
    if (range->count) {
        if (!range->offset)
            return false;
        range->offset--;
    }
    return range->offset <= UINT64_MAX - range->count;
}

static bool emit(FILE *output, const char *line, size_t size) {
    return !output || fwrite(line, 1, size, output) == size;
}

static bool hunk(struct lines *patch, struct lines *old, FILE *output,
                 uint64_t *old_at, uint64_t *new_at, bool reverse) {
    const char *p = patch->line + 4;
    struct range before, after;
    if (memchr(patch->line, 0, patch->size) ||
        !range(&p, &before) || strncmp(p, " +", 2))
        return false;
    p += 2;
    if (!range(&p, &after) || strncmp(p, " @@", 3))
        return false;
    if (reverse) {
        struct range swap = before;
        before = after;
        after = swap;
    }
    if (before.offset < *old_at || after.offset < *new_at ||
        before.offset - *old_at != after.offset - *new_at)
        return false;
    while (*old_at < before.offset) {
        if (!old->file || !next(old) || !emit(output, old->line, old->size))
            return false;
        ++*old_at;
        ++*new_at;
    }

    char *body = NULL;
    size_t body_capacity = 0;
    bool ok = false;
    next(patch);
    while (before.count || after.count) {
        if (!patch->available || patch->size < 2 || patch->line[patch->size - 1] != '\n')
            goto done;
        char kind = patch->line[0];
        if (reverse && (kind == '-' || kind == '+'))
            kind = kind == '-' ? '+' : '-';
        if (kind != ' ' && kind != '+' && kind != '-')
            goto done;
        if ((kind != '+' && !before.count) || (kind != '-' && !after.count))
            goto done;

        /* Keep the hunk line while checking for diff's EOF annotation.
         * Reuse the preceding lookahead buffer for the next input line. */
        char *swap = patch->line;
        patch->line = body;
        body = swap;
        size_t capacity = patch->capacity;
        patch->capacity = body_capacity;
        body_capacity = capacity;
        size_t length = patch->size - 1;
        next(patch);
        if (starts(patch, "\\ No newline at end of file") &&
            (patch->size == sizeof("\\ No newline at end of file") - 1 ||
             (patch->size == sizeof("\\ No newline at end of file") &&
              patch->line[patch->size - 1] == '\n'))) {
            length--;
            next(patch);
        }
        if (kind != '+') {
            if (!old->file || !next(old) || old->size != length || memcmp(old->line, body + 1, length))
                goto done;
            before.count--;
            ++*old_at;
        }
        if (kind != '-') {
            if (!emit(output, body + 1, length))
                goto done;
            after.count--;
            ++*new_at;
        }
    }
    ok = true;
done:
    free(body);
    return ok;
}

static char *name(const struct lines *patch) {
    const char *start = patch->line + 4;
    size_t length = patch->size - 4;
    if (memchr(start, 0, length))
        return NULL;
    const char *tab = memchr(start, '\t', length);
    if (tab)
        length = (size_t)(tab - start);
    else if (length && start[length - 1] == '\n')
        length--;
    return length ? strndup(start, length) : NULL;
}

static bool allowed_path(const char *name) {
    if (!*name || *name == '/')
        return false;
    for (const char *p = name; *p;) {
        size_t length = strcspn(p, "/");
        if (length == 2 && !memcmp(p, "..", 2))
            return false;
        p += length;
        if (*p == '/')
            p++;
    }
    return true;
}

static char *target_path(const char *path, const char *root) {
    const char *leaf = strrchr(path, '/');
    size_t length = leaf ? (size_t)(leaf - path) : 0;
    char *parent = leaf ? (length ? strndup(path, length) : strdup("/")) : strdup(".");
    leaf = leaf ? leaf + 1 : path;
    if (!parent)
        return NULL;
    if (!*leaf || !strcmp(leaf, ".") || !strcmp(leaf, "..")) {
        free(parent);
        errno = EINVAL;
        return NULL;
    }
    char *directory = realpath(parent, NULL);
    free(parent);
    if (!directory)
        return NULL;
    if (root && strcmp(root, "/")) {
        size_t size = strlen(root);
        if (strncmp(directory, root, size) || (directory[size] && directory[size] != '/')) {
            free(directory);
            errno = EACCES;
            return NULL;
        }
    }
    char *resolved;
    if (asprintf(&resolved, "%s%s%s", directory, strcmp(directory, "/") ? "/" : "", leaf) < 0)
        resolved = NULL;
    free(directory);
    return resolved;
}

static int64_t stage_file(const char *path, char **temporary, bool private_stage) {
    static const unsigned char private_policy[4] = {1 | 2 | 8, 0, 0, 0};
    const char *leaf = strrchr(path, '/');
    int prefix = (int)(leaf - path + 1);
    uint64_t tick = gultall_monotonic_time();
    for (uint64_t attempt = 0; ; attempt++) {
        if (asprintf(temporary, "%.*s.gultall-patch-%" PRIx64 "-%" PRIx64,
                     prefix, path, tick, attempt) < 0) {
            *temporary = NULL;
            return -1;
        }
        int64_t handle = private_stage
            ? native_open_acl(*temporary, GULTALL_FS_CREATE | GULTALL_FS_STAGE,
                              GULTALL_FS_WRITE | GULTALL_FS_METADATA,
                              private_policy, sizeof(private_policy))
            : native_open(*temporary, GULTALL_FS_CREATE | GULTALL_FS_STAGE,
                          GULTALL_FS_WRITE | GULTALL_FS_METADATA);
        if (handle >= 0 || errno != EEXIST)
            return handle;
        free(*temporary);
    }
}

static bool apply(struct lines *patch, const char *target, bool reverse, bool check,
                  bool adding, bool removing, bool single) {
    int64_t original = -1, staged = -1;
    struct lines old = {0};
    struct native_stream input, output;
    FILE *destination = NULL;
    char *stage = NULL;
    gultall_fs_metadata before, after;
    bool success = false;
    if (!adding) {
        uint64_t rights = check ? GULTALL_FS_READ
                                : (GULTALL_FS_READ | GULTALL_FS_WRITE | GULTALL_FS_METADATA);
        original = native_open(target, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW, rights);
        if (original < 0 || (!check && native_stat(original, &before)))
            goto failure;
        input = (struct native_stream){(uint64_t)original, 0};
        old.file = native_input(&input);
        if (!old.file)
            goto failure;
    } else if (check) {
        int64_t exists = native_open(target, GULTALL_FS_NOFOLLOW, 0);
        if (exists >= 0) {
            gultall_handle_close(exists);
            errno = EEXIST;
        }
        if (errno != ENOENT)
            goto failure;
    }
    if (!check && !removing) {
        staged = stage_file(target, &stage, !adding);
        if (staged < 0 || native_stat(staged, &after))
            goto failure;
        output = (struct native_stream){(uint64_t)staged, 0};
        destination = native_output(&output);
        if (!destination)
            goto failure;
    }

    uint64_t old_at = 0, new_at = 0;
    bool seen = false;
    while (starts(patch, "@@ -")) {
        seen = true;
        if (!hunk(patch, &old, destination, &old_at, &new_at, reverse)) {
            warnx("%s: invalid hunk, context mismatch, or write failure near line %" PRIu64,
                  target, old_at + 1);
            goto done;
        }
    }
    if (!seen || patch->failed ||
        (patch->available && !starts(patch, "--- ") && !starts(patch, "diff ") &&
         !starts(patch, "Index: ") && !starts(patch, "\n"))) {
        warnx("%s: incomplete or unexpected unified diff", target);
        goto done;
    }
    if (single) {
        while (patch->available && !starts(patch, "--- ") && !starts(patch, "@@"))
            next(patch);
        if (patch->available || patch->failed) {
            warnx("an explicit target requires a single file diff");
            goto done;
        }
    }
    if (old.file) {
        while (next(&old)) {
            if (removing) {
                warnx("%s: deletion did not cover the complete file", target);
                goto done;
            }
            if (!emit(destination, old.line, old.size))
                goto failure;
        }
        if (old.failed)
            goto failure;
    }
    if (removing && new_at) {
        warnx("%s: deletion produced output", target);
        goto done;
    }
    if (destination) {
        int result = fclose(destination);
        destination = NULL;
        if (result)
            goto failure;
    }
    if (!check && (removing ? native_remove(original)
                            : native_publish(stage, after, target, adding ? NULL : &before)))
        goto failure;
    success = true;
    goto done;
failure:
    warn("%s", target);
done:
    if (destination)
        fclose(destination);
    if (old.file)
        fclose(old.file);
    if (original >= 0)
        gultall_handle_close(original);
    if (staged >= 0) {
        if (!success && native_remove(staged))
            warn("cannot remove incomplete %s", stage);
        gultall_handle_close(staged);
    }
    free(stage);
    free(old.line);
    return success;
}

int main(int argc, char **argv) {
    bool reverse = false, check = false;
    const char *file = "-";
    uint64_t strip = 0;
    int option;
    while ((option = getopt(argc, argv, "+CRi:p:")) != -1) {
        switch (option) {
        case 'C': check = true; break;
        case 'R': reverse = true; break;
        case 'i': file = optarg; break;
        case 'p': {
            const char *text = optarg;
            if (!number(&text, &strip) || *text)
                errx(2, "invalid path strip count: %s", optarg);
            break;
        }
        default: return 2;
        }
    }
    if (argc - optind > 1)
        errx(2, "usage: patch [-CR] [-p count] [-i patchfile] [target]");
    hosted_input();
    struct lines patch = {.file = input_file(file)};
    if (!patch.file)
        err(2, "%s", file);
    const char *explicit = optind < argc ? argv[optind] : NULL;
    char *root = explicit ? NULL : realpath(".", NULL);
    if (!explicit && !root)
        err(2, "current directory");
    bool seen = false, ok = true;
    next(&patch);
    while (patch.available && ok) {
        if (!starts(&patch, "--- ")) {
            if (starts(&patch, "@@")) {
                ok = false;
                break;
            }
            next(&patch);
            continue;
        }
        char *old = name(&patch);
        char *new = next(&patch) && starts(&patch, "+++ ") ? name(&patch) : NULL;
        if (reverse) {
            char *swap = old;
            old = new;
            new = swap;
        }
        if (!old || !new) {
            free(old);
            free(new);
            ok = false;
            break;
        }
        bool adding = !strcmp(old, "/dev/null"), removing = !strcmp(new, "/dev/null");
        const char *selected = adding ? new : old;
        if (!explicit) {
            /* Strip forward slash separated prefixes, after excluding absolute
             * paths and parent components even when they would be stripped. */
            if (!allowed_path(selected))
                selected = "";
            for (uint64_t i = 0; i < strip && *selected; i++) {
                const char *slash = strchr(selected, '/');
                selected = slash ? slash + 1 : "";
                while (*selected == '/')
                    selected++;
            }
        }
        char *target = target_path(explicit ? explicit : selected, root);
        if (!target)
            warn("invalid patch target: %s", explicit ? explicit : selected);
        next(&patch);
        ok = target && !(adding && removing) &&
             apply(&patch, target, reverse, check, adding, removing, explicit != NULL);
        free(target);
        free(old);
        free(new);
        seen = true;
    }
    if (!seen || !ok || patch.failed)
        warnx("patch: unified diff was not fully applied");
    free(root);
    free(patch.line);
    return finish_input(patch.file, file) || patch.failed || !seen || !ok;
}
