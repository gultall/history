#include "common.h"

static int invalid(const char *operand, const char *reason) {
    user_log log = {.diagnostic = true};
    (void)(diagnostic_text(&log, "test: ") && diagnostic_text(&log, operand) &&
           diagnostic_text(&log, ": ") && diagnostic_text(&log, reason) &&
           diagnostic_text(&log, "\n") && user_log_flush(&log));
    return 2;
}

static bool integer(const char *text, int64_t *value) {
    bool negative = *text == '-';
    if (negative || *text == '+')
        ++text;
    uint64_t magnitude;
    if (!decimal(text, &magnitude) || magnitude > (uint64_t)INT64_MAX + negative)
        return false;
    *value = negative && magnitude ? -(int64_t)(magnitude - 1) - 1 : (int64_t)magnitude;
    return true;
}

static int file_error(const char *path, int64_t code, bool access) {
    if (code == -2 || code == -20 || (access && (code == -1 || code == -13 || code == -30)))
        return 1;
    error("test", path, code);
    return 2;
}

static int file_test(char op, const char *path) {
    if (!*path)
        return 1;
    if (op == 'e' || op == 'r' || op == 'w' || op == 'x') {
        uint64_t mask = op == 'r' ? 1 : op == 'w' ? 2 : op == 'x' ? 4 : 0;
        int64_t result = gultall_fs_access(path, user_strlen(path), mask);
        return result == 0 ? 0 : file_error(path, result, mask != 0);
    }
    uint64_t flags = op == 'L' ? GULTALL_FS_NOFOLLOW : 0;
    int64_t handle = open_path(path, flags, GULTALL_FS_METADATA);
    if (handle == -21)
        handle = open_path(path, flags | GULTALL_FS_DIRECTORY, GULTALL_FS_METADATA);
    if (handle < 0)
        return file_error(path, handle, false);
    gultall_fs_metadata_v2 metadata;
    gultall_fs_metadata_desc request = {sizeof request, 2, 0, handle, PTR(&metadata)};
    int64_t result = gultall_fs_stat(PTR(&request));
    gultall_handle_close(handle);
    if (result < 0)
        return file_error(path, result, false);
    switch (op) {
    case 'd': return metadata.base.kind != GULTALL_FS_DIRECTORY_KIND;
    case 'f': return metadata.base.kind != GULTALL_FS_FILE_KIND;
    case 'L': return metadata.base.kind != GULTALL_FS_SYMLINK_KIND;
    default: return metadata.base.kind != GULTALL_FS_FILE_KIND || !metadata.base.bytes;
    }
}

static int binary(const char *left, const char *op, const char *right) {
    if (user_equal(op, "="))
        return !user_equal(left, right);
    if (user_equal(op, "!="))
        return user_equal(left, right);

    static const char *const operators[] = {"-eq", "-ne", "-lt", "-le", "-gt", "-ge"};
    unsigned index = 0;
    while (index < sizeof operators / sizeof *operators && !user_equal(op, operators[index]))
        ++index;
    if (index == sizeof operators / sizeof *operators)
        return invalid(op, "unknown binary operator");
    int64_t a, b;
    if (!integer(left, &a))
        return invalid(left, "expected a signed 64-bit decimal integer");
    if (!integer(right, &b))
        return invalid(right, "expected a signed 64-bit decimal integer");
    const bool results[] = {a == b, a != b, a < b, a <= b, a > b, a >= b};
    return !results[index];
}

int payload_main(const gultall_startup *startup) {
    const char *const *args = (const void *)startup->argv;
    if (startup->argc == 0)
        return 1;
    uint64_t count = startup->argc - 1;
    ++args;
    bool negate = false;
    // Three arguments with a binary operator in the middle take precedence
    // over negation, so a literal left operand of "!" is unambiguous.
    if ((count == 2 || count == 4 ||
         (count == 3 && args[1][0] == '-' && args[1][1] && !args[1][2])) &&
        user_equal(args[0], "!")) {
        negate = true;
        --count;
        ++args;
    }
    int result;
    switch (count) {
    case 0: result = 1; break;
    case 1: result = !args[0][0]; break;
    case 2: {
        const char *op = args[0];
        if (op[0] != '-' || !op[1] || op[2])
            return invalid(op, "unknown unary operator");
        switch (op[1]) {
        case 'n': result = !args[1][0]; break;
        case 'z': result = !!args[1][0]; break;
        case 'e': case 'd': case 'f': case 'L': case 's': case 'r': case 'w': case 'x':
            result = file_test(op[1], args[1]);
            break;
        default: return invalid(op, "unknown unary operator");
        }
        break;
    }
    case 3: result = binary(args[0], args[1], args[2]); break;
    default: return usage("test [!] EXPRESSION (see man test)");
    }
    return negate && result < 2 ? !result : result;
}
