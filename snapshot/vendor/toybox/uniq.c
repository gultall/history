/* Toybox 0.8.12 toys/posix/uniq.c.
 * Copyright 2012 Georgi Chorbadzhiyski <georgi@unixsol.org>
 */
#include "gultall.h"

typedef struct { uint64_t fields, chars, width; bool fold; } comparison;

static size_t skip(const user_buffer *line, const comparison *options) {
    size_t at = 0;
    for (uint64_t fields = options->fields; fields && at < line->length; --fields) {
        while (at < line->length && ascii_space(line->data[at])) ++at;
        while (at < line->length && !ascii_space(line->data[at])) ++at;
    }
    size_t remaining = line->length - at;
    return at + (options->chars < remaining ? options->chars : remaining);
}

static bool same(const user_buffer *a, const user_buffer *b, const comparison *options) {
    size_t x = skip(a, options), y = skip(b, options);
    size_t left = a->length - x, right = b->length - y;
    if (options->width && left > options->width) left = options->width;
    if (options->width && right > options->width) right = options->width;
    return !bytes_compare(a->data + x, left, b->data + y, right, options->fold);
}

static int64_t print_line(sink *out, const user_buffer *line, uint64_t count) {
    if (count > 1 ? flag("unique") : flag("duplicates")) return 0;
    if (flag("count")) {
        char buffer[21];
        size_t start = sizeof buffer - 1;
        buffer[start] = ' ';
        do {
            buffer[--start] = '0' + count % 10;
            count /= 10;
        } while (count);
        while (sizeof buffer - start < 8) buffer[--start] = ' ';
        int64_t result = sink_write(out, buffer + start, sizeof buffer - start);
        if (result < 0) return result;
    }
    int64_t result = sink_write(out, line->data, line->length);
    if (!result && flag("zero")) result = sink_write(out, "", 1);
    return result;
}

int payload_main(const gultall_startup *startup) {
    const char *const *argv = (const void *)startup->argv;
    const char *name = startup->argc > 1 ? argv[1] : "-";
    const char *output_name = startup->argc > 2 ? argv[2] : "-";
    static input source;
    int64_t result = input_open(&source, name);
    if (result < 0) return error("uniq", name, result);

    sink out;
    result = sink_open(&out, output_name, source.file.handle);
    if (result < 0) {
        input_close(&source);
        return error("uniq", output_name, result);
    }
    comparison options = {option_number("fields"), option_number("skip"),
                          option_number("width"), flag("ignore-case")};
    unsigned char delimiter = flag("zero") ? 0 : '\n';
    user_buffer previous = {0}, current = {0};
    uint64_t count = 0;
    const char *failed = name;
    while ((result = input_line(&source, &current, delimiter)) > 0) {
        if (!delimiter && !current.data[current.length - 1]) --current.length;
        if (count && same(&previous, &current, &options)) {
            if (count == UINT64_MAX) { result = -75; break; }
            ++count;
            continue;
        }
        if (count && (result = print_line(&out, &previous, count)) < 0) {
            failed = output_name;
            break;
        }
        user_buffer swap = previous;
        previous = current;
        current = swap;
        count = 1;
    }
    if (!result && count && (result = print_line(&out, &previous, count)) < 0)
        failed = output_name;
    user_free(&previous);
    user_free(&current);
    input_close(&source);
    command_stdin_close();
    sink_close(&out);
    return finish(result < 0 ? error("uniq", failed, result) : 0);
}
