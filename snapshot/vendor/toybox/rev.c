/* Toybox 0.8.12 toys/other/rev.c.
 * Copyright 2012 Elie De Brauwer <eliedebrauwer@gmail.com>
 */
#include "gultall.h"

static int64_t rev_lines(input *source, const char *name, size_t operands) {
    (void)name;
    (void)operands;
    user_buffer line = {0};
    int64_t result = 0;
    while (!output_failed && (result = input_line(source, &line, '\n')) > 0) {
        size_t length = line.length;
        if (line.data[length - 1] == '\n') --length;
        for (size_t i = 0; i < length / 2; ++i) {
            unsigned char byte = line.data[i];
            line.data[i] = line.data[length - i - 1];
            line.data[length - i - 1] = byte;
        }
        put(line.data, length);
        text("\n");
    }
    user_free(&line);
    return result;
}

int payload_main(const gultall_startup *startup) {
    return filter_inputs(startup, "rev", rev_lines);
}
