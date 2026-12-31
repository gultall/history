#include "input.h"

int main(int argc, char **argv) {
    if (getopt(argc, argv, "+") != -1)
        return 2;
    if (optind == argc)
        errx(2, "usage: realpath PATH...");
    int status = 0;
    for (; optind < argc; ++optind) {
        char *path = realpath(argv[optind], NULL);
        if (!path) {
            warn("%s", argv[optind]);
            status = 1;
            continue;
        }
        if (puts(path) == EOF)
            err(1, "stdout");
        free(path);
    }
    return finish_output(status);
}
