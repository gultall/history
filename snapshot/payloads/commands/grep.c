#define GULTALL_COMMAND_FAILURE_STATUS 2
#include "search_walk.h"
#include "stdin.h"

typedef struct {
    const unsigned char *pattern;
    uint64_t length;
    user_buffer table, line;
    bool recursive, list, ignore_case, prefix, matched;
} grep_search;

static inline unsigned char fold_byte(unsigned char byte, bool ignore_case) {
    return ignore_case && byte >= 'A' && byte <= 'Z' ? (unsigned char)(byte + ('a' - 'A')) : byte;
}

static void print_match(grep_search *search, const char *path) {
    search->matched = true;
    if (search->list) {
        text(path);
    } else {
        if (search->prefix) {
            text(path);
            text(":");
        }
        put(search->line.data, search->line.length);
    }
    text("\n");
}

static int64_t search_file(grep_search *search, uint64_t handle, const char *path) {
    const uint64_t *fallback = (const void *)search->table.data;
    uint64_t offset = 0, prefix = 0;
    bool hit = !search->length, pending = false;
    search->line.length = 0;
    static unsigned char block[4096];
    while (!output_failed) {
        int64_t count = handle ? io(29, handle, block, sizeof block, offset)
                               : command_stdin(block, sizeof block);
        if (count < 0) return count;
        if (!count) {
            if (pending && hit) print_match(search, path);
            return 0;
        }
        offset += count;
        for (int64_t i = 0; i < count; ++i) {
            unsigned char byte = block[i];
            if (byte == '\n') {
                if (hit) print_match(search, path);
                if (hit && search->list) return 0;
                search->line.length = 0;
                prefix = 0;
                hit = !search->length;
                pending = false;
                continue;
            }
            pending = true;
            if (!hit) {
                unsigned char candidate = fold_byte(byte, search->ignore_case);
                while (prefix && candidate != fold_byte(search->pattern[prefix], search->ignore_case))
                    prefix = fallback[prefix - 1];
                if (candidate == fold_byte(search->pattern[prefix], search->ignore_case)) ++prefix;
                hit = prefix == search->length;
            }
            if (hit && search->list) {
                print_match(search, path);
                return 0;
            }
            if (!search->list && !user_append(&search->line, &byte, 1)) return -12;
        }
    }
    return -5;
}

static int64_t visit(void *context, const char *path, const gultall_fs_metadata *observed) {
    if (observed && observed->kind != GULTALL_FS_FILE_KIND) return 0;
    int64_t handle = open_path(path, 0, GULTALL_FS_READ | GULTALL_FS_METADATA);
    if (handle < 0) return handle;
    gultall_fs_metadata opened;
    int64_t result = metadata(handle, &opened);
    if (result >= 0) {
        if (opened.kind != GULTALL_FS_FILE_KIND) result = -22;
        else if (observed && (observed->inode != opened.inode ||
                              observed->instance != opened.instance)) result = -116;
        else result = search_file(context, handle, path);
    }
    gultall_handle_close(handle);
    return result;
}

int payload_main(const gultall_startup *startup) {
    const char **argv = (void *)startup->argv;
    grep_search search = {
        .pattern = (const unsigned char *)argv[1],
        .length = user_strlen(argv[1]),
        .recursive = command_get(&native_command_result, "recursive")->count != 0,
        .list = command_get(&native_command_result, "list")->count != 0,
        .ignore_case = command_get(&native_command_result, "ignore-case")->count != 0,
    };
    if (search.recursive && startup->argc == 2)
        return usage("grep [-F] [-i] -r [-l] [--] PATTERN PATH...");
    search.prefix = search.recursive || startup->argc > 3;
    if (search.length) {
        if (search.length > UINT64_MAX / sizeof(uint64_t) ||
            !user_grow(&search.table, search.length * sizeof(uint64_t))) {
            error("grep", "pattern allocation", -12);
            return 2;
        }
        uint64_t *fallback = (void *)search.table.data;
        fallback[0] = 0;
        for (uint64_t i = 1, prefix = 0; i < search.length; ++i) {
            unsigned char current = fold_byte(search.pattern[i], search.ignore_case);
            while (prefix && current != fold_byte(search.pattern[prefix], search.ignore_case))
                prefix = fallback[prefix - 1];
            if (current == fold_byte(search.pattern[prefix], search.ignore_case)) ++prefix;
            fallback[i] = prefix;
        }
    }
    bool failed = false;
    for (uint64_t i = 2; !output_failed; ++i) {
        const char *operand = i < startup->argc ? argv[i] : "-";
        if (search.recursive) {
            if (!search_walk("grep", operand, &search, visit)) failed = true;
        } else {
            int64_t result = user_equal(operand,"-") ? search_file(&search,0,operand)
                                                       : visit(&search,operand,0);
            if (result < 0) {
                error("grep", operand, result);
                failed = true;
            }
        }
        if (i+1 >= startup->argc) break;
    }
    command_stdin_close();
    user_free(&search.line);
    user_free(&search.table);
    if (!flush() || failed) return 2;
    return search.matched ? 0 : 1;
}
