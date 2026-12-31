/* Toybox 0.8.12 toys/posix/strings.c.
 * Copyright 2014 Kyung-su Kim <kaspyx@gmail.com>
 * Copyright 2014 Kyungwan Han <asura321@gmail.com>
 */
#include "gultall.h"

static void print_offset(uint64_t offset, unsigned base) {
    static const char digits[] = "0123456789abcdef";
    char buffer[24];
    size_t start = sizeof buffer - 1;
    buffer[start] = ' ';
    do {
        buffer[--start] = digits[offset % base];
        offset /= base;
    } while (offset);
    while (sizeof buffer - start < 8) buffer[--start] = ' ';
    put(buffer + start, sizeof buffer - start);
}

static int64_t do_strings(input *source, const char *name, size_t operands) {
    (void)operands;
    uint64_t threshold = option_number("length"), offset = 0;
    unsigned base = 0;
    if (flag("offset")) base = 10;
    if (flag("radix")) {
        const char *mode = command_get(&native_command_result, "radix")->value;
        if (!mode[0] || mode[1]) return -22;
        if (mode[0] == 'o') base = 8;
        else if (mode[0] == 'd') base = 10;
        else if (mode[0] == 'x') base = 16;
        else return -22;
    }
    if (!threshold) return -22;

    user_buffer prefix = {0};
    bool visible = false, show_name = flag("filename");
    static unsigned char buffer[4096];
    int64_t result;
    for (;;) {
        result = input_read(source, buffer, sizeof buffer);
        if (result <= 0 || output_failed) break;
        if ((uint64_t)result > UINT64_MAX - offset) { result = -75; break; }
        for (int64_t i = 0; i < result && !output_failed; ++i, ++offset) {
            unsigned char byte = buffer[i];
            if ((byte >= 32 && byte <= 126) || byte == '\t') {
                if (visible) put(&byte, 1);
                else {
                    if (!user_append(&prefix, &byte, 1)) { result = -12; goto done; }
                    if (prefix.length != threshold) continue;
                    if (show_name) { text(name); text(": "); }
                    if (base) print_offset(offset - (threshold - 1), base);
                    put(prefix.data, prefix.length);
                    visible = true;
                }
            } else {
                if (visible) text("\n");
                prefix.length = 0;
                visible = false;
            }
        }
    }
done:
    if (visible) text("\n");
    user_free(&prefix);
    return result < 0 ? result : 0;
}

int payload_main(const gultall_startup *startup) {
    return filter_inputs(startup, "strings", do_strings);
}
