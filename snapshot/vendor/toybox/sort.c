/* Toybox 0.8.12 toys/posix/sort.c, portable whole-record ordering paths.
 * Copyright 2004, 2008 Rob Landley <rob@landley.net>
 */
#define GULTALL_COMMAND_FAILURE_STATUS 2
#include "gultall.h"

typedef struct { size_t at, size; } record;
typedef struct {
    const unsigned char *bytes;
    bool reverse, unique, quiet, check, numeric, fold, blanks, stable;
} order;

typedef struct { const unsigned char *digits; size_t size; bool negative; } integer;

static integer parse_integer(const unsigned char *bytes, size_t size) {
    size_t start = 0, end;
    while (start < size && ascii_space(bytes[start])) ++start;
    bool negative = start < size && bytes[start] == '-';
    if (start < size && (negative || bytes[start] == '+')) ++start;
    while (start < size && bytes[start] == '0') ++start;
    for (end = start; end < size && bytes[end] >= '0' && bytes[end] <= '9'; ++end) {}
    return (integer){bytes + start, end - start, negative && end != start};
}

static int numeric_compare(const unsigned char *a, size_t as, const unsigned char *b, size_t bs) {
    integer left = parse_integer(a, as), right = parse_integer(b, bs);
    if (left.negative != right.negative) return left.negative ? -1 : 1;
    int result = left.size == right.size ?
        bytes_compare(left.digits, left.size, right.digits, right.size, false) :
        (left.size > right.size ? 1 : -1);
    return left.negative ? -result : result;
}

static void trim(const unsigned char **data, size_t *size) {
    while (*size && ascii_space((*data)[0])) { ++*data; --*size; }
    while (*size && ascii_space((*data)[*size - 1])) --*size;
}

static int compare(const order *options, record left, record right) {
    const unsigned char *a = options->bytes + left.at, *b = options->bytes + right.at;
    size_t as = left.size, bs = right.size;
    if (options->blanks) { trim(&a, &as); trim(&b, &bs); }
    int result = options->numeric ? numeric_compare(a, as, b, bs) :
                 bytes_compare(a, as, b, bs, options->fold);
    if (!result && !options->stable && !options->unique)
        result = bytes_compare(options->bytes + left.at, left.size,
                               options->bytes + right.at, right.size, false);
    return options->reverse ? -result : result;
}

// Sort in place using a heap. Use input position for stable ties.
static int compare_sort(const order *options, record left, record right) {
    int result = compare(options, left, right);
    if (result) return result;
    return (left.at > right.at) - (left.at < right.at);
}

static void sift(record *records, size_t root, size_t count, const order *options) {
    while (root < count / 2) {
        size_t child = root * 2 + 1;
        if (child + 1 < count && compare_sort(options, records[child], records[child + 1]) < 0)
            ++child;
        if (compare_sort(options, records[root], records[child]) >= 0) break;
        record swap = records[root];
        records[root] = records[child];
        records[child] = swap;
        root = child;
    }
}

static void sort_records(record *records, size_t count, const order *options) {
    for (size_t i = count / 2; i > 0; --i) sift(records, i - 1, count, options);
    while (count > 1) {
        record swap = records[--count];
        records[count] = records[0];
        records[0] = swap;
        sift(records, 0, count, options);
    }
}

typedef struct { user_buffer data, index, line; order options; unsigned char delimiter; } sort;

static int64_t collect(sort *state, const char *name) {
    static input source;
    int64_t result = input_open(&source, name);
    if (result < 0) return result;
    while ((result = input_line(&source, &state->line, state->delimiter)) > 0) {
        size_t length = state->line.length;
        if (state->line.data[length - 1] == state->delimiter) --length;
        record next = {state->data.length, length};
        // A sentinel keeps each record's original position distinct, including empty records.
        if (!user_append(&state->data, state->line.data, length) ||
            !user_append(&state->data, &state->delimiter, 1) ||
            !user_append(&state->index, &next, sizeof next)) { result = -12; break; }
    }
    input_close(&source);
    return result;
}

static int render(sort *state, const char *output_name) {
    record *records = (void *)state->index.data;
    size_t count = state->index.length / sizeof *records;
    order *options = &state->options;
    options->bytes = state->data.data;
    if (options->check) {
        for (size_t i = 1; i < count; ++i) {
            int cmp = compare(options, records[i - 1], records[i]);
            if (cmp > 0 || (!cmp && options->unique)) {
                if (!options->quiet) error("sort", "input out of order", -22);
                return 1;
            }
        }
        return 0;
    }
    sort_records(records, count, options);
    sink out;
    int64_t result = sink_open(&out, output_name, 0);
    if (result < 0) { error("sort", output_name, result); return 2; }
    size_t previous = 0;
    for (size_t i = 0; i < count; ++i) {
        if (i && options->unique && !compare(options, records[previous], records[i])) continue;
        record next = records[i];
        result = sink_write(&out, options->bytes + next.at, next.size + 1);
        if (result < 0) break;
        previous = i;
    }
    sink_close(&out);
    if (result < 0) { error("sort", output_name ? output_name : "-", result); return 2; }
    return flush() ? 0 : 2;
}

int payload_main(const gultall_startup *startup) {
    const char *const *argv = (const void *)startup->argv;
    sort state = {
        .options = {
            .reverse = flag("reverse"), .unique = flag("unique"),
            .check = flag("check") || flag("quiet-check"), .quiet = flag("quiet-check"),
            .numeric = flag("numeric"), .fold = flag("ignore-case"), .blanks = flag("blanks"),
            .stable = flag("stable"),
        },
        .delimiter = flag("zero") ? 0 : '\n',
    };
    int status = 0;
    for (uint64_t i = 1; i < startup->argc || i == 1; ++i) {
        const char *name = i < startup->argc ? argv[i] : "-";
        int64_t result = collect(&state, name);
        if (result < 0) {
            error("sort", name, result);
            status = 2;
            break;
        }
    }
    if (!status) status = render(&state, command_get(&native_command_result, "output")->value);
    command_stdin_close();
    user_free(&state.data);
    user_free(&state.index);
    user_free(&state.line);
    return status;
}
