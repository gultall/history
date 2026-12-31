/* Adapted from Toybox 0.8.12 toys/posix/cut.c.
 * Copyright 2016 Rob Landley <rob@landley.net>
 * Distributed under the Toybox license. See ../LICENSE. */
#include "../../../payloads/commands/hosted/input.h"
#include <stdbool.h>
#include <stdlib.h>
#include <string.h>

struct range {
    size_t first, last;
};

static size_t index_arg(const char **text) {
    const char *start = *text;
    char *end;
    errno = 0;
    unsigned long value = strtoul(start, &end, 10);
    if (*start < '0' || *start > '9' || !value || errno)
        errx(2, "invalid selection: %s", start);
    *text = end;
    return value;
}

static int compare_range(const void *a, const void *b) {
    size_t first = ((const struct range *)a)->first;
    size_t second = ((const struct range *)b)->first;
    return (first > second) - (first < second);
}

static size_t parse_ranges(const char *list, struct range **ranges) {
    size_t count = 1;
    for (const char *at = list; *at; ++at)
        count += *at == ',';
    *ranges = calloc(count, sizeof(**ranges));
    if (!*ranges)
        err(1, "selection list");
    for (size_t i = 0; i < count; ++i) {
        size_t first = *list == '-' ? 1 : index_arg(&list);
        size_t last = first;
        if (*list == '-') {
            ++list;
            last = *list == ',' || !*list ? SIZE_MAX : index_arg(&list);
        }
        if (last < first || *list != (i + 1 < count ? ',' : '\0'))
            errx(2, "invalid selection at %s", list);
        (*ranges)[i] = (struct range){first, last};
        if (*list)
            ++list;
    }
    qsort(*ranges, count, sizeof(**ranges), compare_range);
    /* As in Toybox, sort and coalesce overlaps so selections keep input order. */
    size_t merged = 0;
    for (size_t i = 0; i < count; ++i) {
        struct range next = (*ranges)[i];
        if (!merged || next.first > (*ranges)[merged - 1].last) {
            (*ranges)[merged++] = next;
        } else if (next.last > (*ranges)[merged - 1].last) {
            (*ranges)[merged - 1].last = next.last;
        }
    }
    return merged;
}

static void cut_line(const char *line, size_t length, char mode, unsigned char delim,
                     bool suppress, const struct range *ranges, size_t count) {
    if (length && line[length - 1] == '\n')
        --length;
    if (mode == 'f' && !memchr(line, delim, length)) {
        if (suppress)
            return;
        if (fwrite(line, 1, length, stdout) != length || putchar('\n') == EOF)
            err(1, "stdout");
        return;
    }
    bool field_written = false;
    size_t index = 1, r = 0;
    for (size_t offset = 0; offset < length || (mode == 'f' && offset == length); ++index) {
        while (r < count && index > ranges[r].last)
            ++r;
        if (r == count)
            break;
        size_t span = 1;
        if (mode == 'c') {
            unsigned scalar;
            span = utf8_scalar((const unsigned char *)line + offset, length - offset, &scalar);
        } else if (mode == 'f') {
            const char *end = memchr(line + offset, delim, length - offset);
            span = end ? (size_t)(end - (line + offset)) : length - offset;
        }
        if (index >= ranges[r].first) {
            if ((field_written && putchar(delim) == EOF) ||
                fwrite(line + offset, 1, span, stdout) != span)
                err(1, "stdout");
            field_written = mode == 'f';
        }
        offset += span + (mode == 'f');
    }
    if (putchar('\n') == EOF)
        err(1, "stdout");
}

int main(int argc, char **argv) {
    char mode = 0, delim = '\t';
    const char *list = NULL;
    bool suppress = false, delimiter_set = false;
    int option;
    while ((option = getopt(argc, argv, "+b:c:f:d:s")) != -1) {
        switch (option) {
        case 'b': case 'c': case 'f':
            if (mode)
                errx(2, "choose one selection list");
            mode = (char)option;
            list = optarg;
            break;
        case 'd':
            if (!optarg[0] || optarg[1])
                errx(2, "delimiter must be one byte");
            delim = optarg[0];
            delimiter_set = true;
            break;
        case 's': suppress = true; break;
        default: return 2;
        }
    }
    if (!mode || (mode != 'f' && (suppress || delimiter_set)))
        errx(2, "choose -b, -c, or -f; -d and -s require -f");
    struct range *ranges;
    size_t count = parse_ranges(list, &ranges);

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
            cut_line(line, length, mode, (unsigned char)delim, suppress, ranges, count);
        if (!feof(input) && !ferror(input)) {
            warn("%s", path);
            status = 1;
        }
        status |= finish_input(input, path);
    } while (optind < argc);
    free(line);
    free(ranges);
    return finish_output(status);
}
