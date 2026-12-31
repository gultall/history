#include "launch.h"
#include <stdbool.h>
#include <time.h>

int main(int argc, char **argv) {
    bool portable = false;
    int option;
    while ((option = getopt(argc, argv, "+p")) != -1) {
        if (option != 'p')
            return 2;
        portable = true;
    }
    if (optind == argc)
        errx(2, "usage: time [-p] COMMAND [ARG...]");

    struct timespec start, end;
    if (clock_gettime(CLOCK_MONOTONIC, &start) < 0)
        err(125, "monotonic clock");
    int status, result = run_command(argv + optind, &status);
    if (result) {
        errno = result;
        err(result == ENOENT ? 127 : 126, "%s", argv[optind]);
    }
    if (clock_gettime(CLOCK_MONOTONIC, &end) < 0)
        err(125, "monotonic clock");
    time_t seconds = end.tv_sec - start.tv_sec;
    long nanos = end.tv_nsec - start.tv_nsec;
    if (nanos < 0) {
        --seconds;
        nanos += 1000000000L;
    }
    if (fprintf(stderr, "%s %lld.%03ld%s\n", portable ? "real" : "elapsed",
                (long long)seconds, nanos / 1000000L, portable ? "" : " s") < 0 ||
        fflush(stderr) == EOF)
        return 125;
    return command_status(status);
}
