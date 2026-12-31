#ifndef M41C_HOSTED_INPUT_H
#define M41C_HOSTED_INPUT_H

#include <errno.h>
#include "diagnostic.h"
#include <stdint.h>
#include <stdio.h>
#include <unistd.h>

int64_t hosted_command_console_read(void *, uint64_t);
int hosted_command_console_close(void *);

static inline ssize_t console_cookie_read(void *cookie, char *data, size_t size) {
    (void)cookie;
    int64_t result = hosted_command_console_read(data, size);
    if (result < 0) {
        errno = (int)-result;
        return -1;
    }
    return result;
}

static inline void hosted_input(void) {
    if (isatty(STDIN_FILENO)) {
        stdin = fopencookie(NULL, "r", (cookie_io_functions_t){.read = console_cookie_read,
                                                        .close = hosted_command_console_close});
        if (!stdin)
            err(1, "console input");
    }
}

static inline FILE *input_file(const char *path) {
    return path[0] == '-' && !path[1] ? stdin : fopen(path, "rb");
}

static inline int finish_input(FILE *input, const char *path) {
    int failed = ferror(input);
    if (input != stdin && fclose(input) == EOF)
        failed = 1;
    if (failed)
        warn("%s", path);
    return failed;
}

static inline int finish_output(int status) {
    if (fflush(stdout) == EOF || ferror(stdout)) {
        warn("stdout");
        return 1;
    }
    return status;
}

/* Decode one UTF-8 scalar. Treat a malformed byte as one replacement
 * character, so selectors and display widths make forward progress. */
static inline size_t utf8_scalar(const unsigned char *p, size_t left, unsigned *scalar) {
    unsigned lead = *p;
    *scalar = lead;
    if (lead < 0x80)
        return 1;
    *scalar = 0xfffd;
    unsigned count = lead < 0xc2 ? 0 : lead < 0xe0 ? 2 : lead < 0xf0 ? 3 : lead < 0xf5 ? 4 : 0;
    if (!count || count > left)
        return 1;
    unsigned value = lead & (0x7f >> count);
    for (unsigned i = 1; i < count; ++i) {
        if ((p[i] & 0xc0) != 0x80)
            return 1;
        value = (value << 6) | (p[i] & 0x3f);
    }
    if ((count == 3 && value < 0x800) || (count == 4 && value < 0x10000) ||
        (value >= 0xd800 && value <= 0xdfff) || value > 0x10ffff)
        return 1;
    *scalar = value;
    return count;
}

#endif
