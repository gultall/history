/* Adapted from Toybox 0.8.12 toys/other/xxd.c.
 * Copyright 2015 The Android Open Source Project
 * Distributed under the Toybox license. See ../LICENSE. */
#include "../../../payloads/commands/hosted/input.h"
#include <inttypes.h>
#include <stdbool.h>
#include <stdlib.h>

enum { MAX_COLUMNS = 256 };

static uint64_t number(const char *text, uint64_t low, uint64_t high) {
    char *end;
    errno = 0;
    unsigned long value = strtoul(text, &end, 0);
    if (errno || text[0] < '0' || text[0] > '9' || *end || value < low || value > high)
        errx(2, "invalid number: %s", text);
    return value;
}

int main(int argc, char **argv) {
    unsigned columns = 0, group = 2;
    uint64_t skip = 0, limit = UINT64_MAX;
    bool plain = false;
    int option;
    while ((option = getopt(argc, argv, "+c:g:l:ps:")) != -1) {
        switch (option) {
        case 'c': columns = number(optarg, 1, MAX_COLUMNS); break;
        case 'g': group = number(optarg, 0, MAX_COLUMNS); break;
        case 'l': limit = number(optarg, 0, UINT64_MAX); break;
        case 'p': plain = true; break;
        case 's': skip = number(optarg, 0, INT64_MAX); break;
        default: return 2;
        }
    }
    if (argc - optind > 1)
        errx(2, "expected at most one file");
    if (!columns)
        columns = plain ? 30 : 16;
    hosted_input();
    const char *path = optind < argc ? argv[optind] : "-";
    FILE *input = input_file(path);
    if (!input)
        err(1, "%s", path);
    unsigned char row[MAX_COLUMNS];
    bool sequential = skip && input == stdin && isatty(STDIN_FILENO);
    if (skip && !sequential && fseeko(input, (off_t)skip, SEEK_SET) < 0) {
        if (errno != ESPIPE)
            err(1, "%s", path);
        // mlibc latches the failed seek on the stream.
        clearerr(input);
        sequential = true;
    }
    if (sequential) {
        for (uint64_t left = skip; left;) {
            size_t length = fread(row, 1, left < sizeof(row) ? left : sizeof(row), input);
            if (!length)
                return finish_input(input, path);
            left -= length;
        }
    }
    uint64_t offset = skip;
    while (limit) {
        size_t length = fread(row, 1, limit < columns ? limit : columns, input);
        if (!length)
            break;
        if (!plain)
            printf("%08" PRIx64 ": ", offset);
        for (unsigned i = 0; i < (plain ? length : columns); ++i) {
            if (!plain && group && i && i % group == 0)
                putchar(' ');
            if (i < length)
                printf("%02x", (unsigned)row[i]);
            else
                fputs("  ", stdout);
        }
        if (!plain) {
            fputs("  ", stdout);
            for (size_t i = 0; i < length; ++i)
                putchar(row[i] >= ' ' && row[i] <= '~' ? row[i] : '.');
        }
        putchar('\n');
        if (ferror(stdout))
            err(1, "stdout");
        if (offset > UINT64_MAX - length)
            errx(1, "offset overflow");
        offset += length;
        limit -= length;
    }
    return finish_output(finish_input(input, path));
}
