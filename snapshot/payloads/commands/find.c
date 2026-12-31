#include "search_walk.h"

typedef struct {
    const unsigned char *pattern;
    uint64_t kind;
} find_filter;

/* Read one glob atom. An unclosed bracket is a literal '['. */
static bool match_byte(const unsigned char **atom, unsigned char byte) {
    const unsigned char *p = *atom;
    if (*p == '[') {
        const unsigned char *at = p + 1;
        bool negate = *at == '!';
        if (negate) ++at;
        bool hit = false;
        do {
            if (!*at) break;
            if (*at == '\\' && at[1]) ++at;
            unsigned char lo = *at++, hi = lo;
            if (*at == '-' && at[1] && at[1] != ']') {
                ++at;
                if (*at == '\\' && at[1]) ++at;
                hi = *at++;
            }
            hit |= byte >= lo && byte <= hi;
        } while (*at && *at != ']');
        if (*at == ']') {
            *atom = at + 1;
            return hit != negate;
        }
    }
    if (*p == '?') {
        *atom = p + 1;
        return true;
    }
    if (*p == '\\' && p[1]) ++p;
    *atom = p + 1;
    return *p == byte;
}

static bool name_matches(const unsigned char *pattern, const unsigned char *name, uint64_t length) {
    const unsigned char *star = 0, *retry = 0;
    const unsigned char *end = name + length;
    while (name != end) {
        if (*pattern == '*') {
            star = ++pattern;
            retry = name;
        } else if (*pattern && match_byte(&pattern, *name)) {
            ++name;
        } else if (star) {
            pattern = star;
            name = ++retry;
        } else {
            return false;
        }
    }
    while (*pattern == '*') ++pattern;
    return !*pattern;
}

static bool matches(const find_filter *filter, const char *path, uint64_t kind) {
    path_operand operand = parse_path_operand(path);
    const unsigned char *name = (const unsigned char *)path + operand.basename;
    uint64_t length = operand.end ? operand.end - operand.basename : 1;
    return (!filter->kind || kind == filter->kind) &&
           (!filter->pattern || name_matches(filter->pattern, name, length));
}

#ifdef GULTALL_FIND_WINDOW
/* Private bridge. All borrowed strings are NUL-terminated. Callbacks execute
 * synchronously on the search worker and borrow each matched path only until
 * return. A consumer failure stops traversal before the next filesystem step. */
typedef struct {
    void *context;
    find_filter filter;
    void (*match)(void *, const char *, uint64_t, uint64_t);
    search_check check;
} window_walk;

static int64_t window_visit(void *opaque, const char *path, const gultall_fs_metadata *info) {
    window_walk *walk = opaque;
    if (matches(&walk->filter, path, info->kind))
        walk->match(walk->context, path, user_strlen(path), info->kind);
    return 0;
}

static void window_error(void *opaque, const char *path, int64_t code) {
    (void)opaque;
    (void)path;
    (void)code;
}

static int64_t window_check(void *opaque) {
    window_walk *walk = opaque;
    return walk->check(walk->context);
}

int64_t find_window_walk(const char *root, const unsigned char *pattern, void *context,
                         void (*match)(void *, const char *, uint64_t, uint64_t),
                         search_check check) {
    window_walk walk = {context, {pattern, 0}, match, check};
    search_callbacks callbacks = {window_visit, window_error, window_check};
    return search_walk_with(root, &walk, callbacks);
}
#else
static int64_t report_match(void *context, const char *path, const gultall_fs_metadata *info) {
    const find_filter *filter = context;
    if (matches(filter, path, info->kind)) {
        text(path);
        text("\n");
    }
    return 0;
}

int payload_main(const gultall_startup *startup) {
    const char **argv = (void *)startup->argv;
    find_filter filter = {0};
    const char *syntax = "find ROOT [-name PATTERN] [-type f|d]";
    if (startup->argc % 2) return usage(syntax);
    for (uint64_t i = 2; i < startup->argc; i += 2) {
        if (user_equal(argv[i], "-name") && !filter.pattern) {
            filter.pattern = (const unsigned char *)argv[i + 1];
        } else if (user_equal(argv[i], "-type") && !filter.kind) {
            if (user_equal(argv[i + 1], "f")) filter.kind = GULTALL_FS_FILE_KIND;
            else if (user_equal(argv[i + 1], "d")) filter.kind = GULTALL_FS_DIRECTORY_KIND;
            else return usage(syntax);
        } else {
            return usage(syntax);
        }
    }
    return finish(search_walk("find", argv[1], &filter, report_match) ? 0 : 1);
}
#endif
