/* Adapted from Toybox 0.8.12 toys/posix/tee.c.
 * Copyright 2008 Rob Landley <rob@landley.net>
 * Distributed under the Toybox license. See ../LICENSE. */
#include "../../../payloads/commands/hosted/input.h"
#include <stdbool.h>
#include <stdlib.h>
#include <string.h>

int64_t hosted_command_open_append(const char *);
int64_t hosted_command_append(uint64_t, const void *, uint64_t);
int64_t hosted_command_close(uint64_t);

struct output {
    FILE *file;
    uint64_t append;
    const char *path;
    bool failed;
};

static bool write_output(struct output *output, const unsigned char *data, size_t length) {
    if (output->file)
        return fwrite(data, 1, length, output->file) == length && fflush(output->file) != EOF;
    while (length) {
        int64_t written = hosted_command_append(output->append, data, length);
        if (written <= 0) {
            errno = written < 0 ? (int)-written : EIO;
            return false;
        }
        length -= written;
        data += written;
    }
    return true;
}

int main(int argc, char **argv) {
    bool append = false;
    int option;
    while ((option = getopt(argc, argv, "+a")) != -1) {
        if (option != 'a')
            return 2;
        append = true;
    }

    bool interactive = isatty(STDIN_FILENO);
    hosted_input();
    struct output *outputs = calloc((size_t)(argc - optind) + 1, sizeof(*outputs));
    if (!outputs)
        err(1, "outputs");
    size_t count = 1;
    outputs[0] = (struct output){.file = stdout, .path = "stdout"};
    int status = 0;
    for (int i = optind; i < argc; ++i) {
        if (!strcmp(argv[i], "-"))
            continue;
        struct output out = {.path = argv[i]};
        if (append) {
            int64_t handle = hosted_command_open_append(out.path);
            if (handle < 0)
                errno = (int)-handle;
            else
                out.append = handle;
        } else {
            out.file = fopen(out.path, "wb");
        }
        if (!out.file && !out.append) {
            warn("%s", out.path);
            status = 1;
        } else {
            outputs[count++] = out;
        }
    }
    unsigned char data[8192];
    size_t length;
    while ((length = fread(data, 1, interactive ? 1 : sizeof(data), stdin))) {
        for (size_t i = 0; i < count; ++i) {
            struct output *out = &outputs[i];
            if (!out->failed && !write_output(out, data, length)) {
                warn("%s", out->path);
                out->failed = true;
                status = 1;
            }
        }
    }
    if (ferror(stdin)) {
        warn("stdin");
        status = 1;
    }
    for (size_t i = 1; i < count; ++i) {
        struct output *out = &outputs[i];
        int64_t result = out->file ? fclose(out->file) : hosted_command_close(out->append);
        if (result < 0 && !out->failed) {
            if (!out->file)
                errno = (int)-result;
            warn("%s", out->path);
            status = 1;
        }
    }
    free(outputs);
    return status;
}
