#include "input.h"
#include <stdbool.h>

int main(int argc, char **argv) {
    bool newline = true;
    int option;
    while ((option = getopt(argc, argv, "+n")) != -1) {
        if (option != 'n')
            return 2;
        newline = false;
    }
    if (optind == argc || (!newline && argc - optind != 1))
        errx(2, "usage: readlink [-n] LINK...");

    char *target = NULL;
    size_t capacity = 128;
    int status = 0;
    for (; optind < argc; ++optind) {
        const char *path = argv[optind];
        for (;;) {
            char *replacement = realloc(target, capacity);
            if (!replacement)
                err(1, "link target");
            target = replacement;
            ssize_t length = readlink(path, target, capacity);
            if (length < 0) {
                warn("%s", path);
                status = 1;
                break;
            }
            if ((size_t)length < capacity) {
                if (fwrite(target, 1, length, stdout) != (size_t)length ||
                    (newline && putchar('\n') == EOF))
                    err(1, "stdout");
                break;
            }
            if (capacity > SIZE_MAX / 2)
                errx(1, "link target size overflow");
            capacity *= 2;
        }
    }
    free(target);
    return finish_output(status);
}
