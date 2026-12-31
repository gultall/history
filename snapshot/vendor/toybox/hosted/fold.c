/* Adapted from Toybox 0.8.12 toys/posix/fold.c.
 * Copyright 2023 Rob Landley <rob@landley.net>
 * Distributed under the Toybox license. See ../LICENSE. */
#include "../../../payloads/commands/hosted/input.h"
#include <stdbool.h>
#include <stdlib.h>
#include <wchar.h>
#include <wctype.h>

static void fold_line(const unsigned char *line, size_t length, size_t width,
                      bool bytes, bool spaces) {
    size_t start = 0, offset = 0, column = 0, space = 0;
    while (offset < length) {
        unsigned scalar = line[offset];
        size_t step = bytes ? 1 : utf8_scalar(line + offset, length - offset, &scalar);
        size_t advance = 1;
        if (scalar == '\n' || (!bytes && scalar == '\r')) {
            column = 0;
            offset += step;
            space = 0;
            continue;
        }
        if (!bytes) {
            if (scalar == '\t') {
                advance = 8 - column % 8;
            } else if (scalar == '\b') {
                if (column)
                    --column;
                advance = 0;
            } else {
                int columns = wcwidth((wchar_t)scalar);
                advance = columns > 0 ? (size_t)columns : 0;
            }
        }
        if (advance && column && (advance > width || column > width - advance)) {
            size_t wrap = spaces && space > start ? space : offset;
            if (fwrite(line + start, 1, wrap - start, stdout) != wrap - start ||
                putchar('\n') == EOF)
                err(1, "stdout");
            start = offset = wrap;
            column = space = 0;
            continue;
        }
        offset += step;
        column += advance;
        if (spaces && iswspace((wint_t)scalar))
            space = offset;
    }
    if (fwrite(line + start, 1, length - start, stdout) != length - start)
        err(1, "stdout");
}

int main(int argc, char **argv) {
    bool bytes = false, spaces = false;
    size_t width = 80;
    int option;
    while ((option = getopt(argc, argv, "+bsw:")) != -1) {
        switch (option) {
        case 'b': bytes = true; break;
        case 's': spaces = true; break;
        case 'w': {
            char *end;
            errno = 0;
            unsigned long value = strtoul(optarg, &end, 10);
            if (errno || optarg[0] < '0' || optarg[0] > '9' || *end || !value)
                errx(2, "invalid width: %s", optarg);
            width = value;
            break;
        }
        default: return 2;
        }
    }

    hosted_input();
    char *line = NULL;
    size_t capacity = 0;
    int status = 0;
    do {
        const char *path = optind < argc ? argv[optind++] : "-";
        FILE *input = input_file(path);
        if (!input) {
            warn("%s", path);
            status = 1;
            continue;
        }
        ssize_t length;
        while ((length = getline(&line, &capacity, input)) >= 0)
            fold_line((unsigned char *)line, length, width, bytes, spaces);
        if (!feof(input) && !ferror(input)) {
            warn("%s", path);
            status = 1;
        }
        status |= finish_input(input, path);
    } while (optind < argc);
    free(line);
    return finish_output(status);
}
