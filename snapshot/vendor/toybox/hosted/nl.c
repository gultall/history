/* Adapted from Toybox 0.8.12 toys/posix/nl.c.
 * Copyright 2013 CE Strake <strake888@gmail.com>
 * Distributed under the Toybox license. See ../LICENSE. */
#include "../../../payloads/commands/hosted/input.h"
#include <limits.h>
#include <stdlib.h>
#include <string.h>

static long number(const char *text, long low, long high) {
    char *end;
    errno = 0;
    long value = strtol(text, &end, 10);
    if (errno || end == text || *end || value < low || value > high)
        errx(2, "invalid number: %s", text);
    return value;
}

int main(int argc, char **argv) {
    const char *separator = "\t", *format = "%*ld";
    char mode = 't';
    int width = 6, option;
    long next = 1;
    while ((option = getopt(argc, argv, "+b:n:s:v:w:")) != -1) {
        switch (option) {
        case 'b':
            if (!optarg[0] || optarg[1] || !strchr("atn", optarg[0]))
                errx(2, "invalid numbering mode: %s", optarg);
            mode = optarg[0];
            break;
        case 'n':
            if (!strcmp(optarg, "ln")) format = "%-*ld";
            else if (!strcmp(optarg, "rn")) format = "%*ld";
            else if (!strcmp(optarg, "rz")) format = "%0*ld";
            else errx(2, "invalid number style: %s", optarg);
            break;
        case 's': separator = optarg; break;
        case 'v': next = number(optarg, LONG_MIN, LONG_MAX); break;
        case 'w': width = (int)number(optarg, 1, INT_MAX); break;
        default: return 2;
        }
    }

    hosted_input();
    char *line = NULL;
    size_t capacity = 0;
    int status = 0, exhausted = 0;
    do {
        const char *path = optind < argc ? argv[optind++] : "-";
        FILE *input = input_file(path);
        if (!input) {
            warn("%s", path);
            status = 1;
            continue;
        }
        ssize_t length;
        while ((length = getline(&line, &capacity, input)) >= 0) {
            if (mode == 'a' || (mode == 't' && line[0] != '\n')) {
                if (exhausted)
                    errx(1, "line number overflow");
                printf(format, width, next);
                fputs(separator, stdout);
                if (next == LONG_MAX) exhausted = 1;
                else ++next;
            } else {
                printf("%*s%*s", width, "", (int)strlen(separator), "");
            }
            if (fwrite(line, 1, length, stdout) != (size_t)length)
                err(1, "stdout");
        }
        if (!feof(input) && !ferror(input)) {
            warn("%s", path);
            status = 1;
        }
        status |= finish_input(input, path);
    } while (optind < argc);
    free(line);
    return finish_output(status);
}
