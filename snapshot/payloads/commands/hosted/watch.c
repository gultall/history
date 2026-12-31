#include "launch.h"
#include <math.h>
#include <stdbool.h>
#include <time.h>

int main(int argc, char **argv) {
    struct timespec interval = {2, 0};
    int option;
    while ((option = getopt(argc, argv, "+n:")) != -1) {
        if (option != 'n')
            return 2;
        char *end;
        errno = 0;
        double seconds = strtod(optarg, &end);
        if (errno || end == optarg || *end || !isfinite(seconds) || seconds < 0.000000001 ||
            seconds >= 0x1p63)
            errx(2, "invalid interval: %s", optarg);
        interval.tv_sec = (time_t)seconds;
        interval.tv_nsec = (long)((seconds - interval.tv_sec) * 1000000000);
    }
    if (optind == argc)
        errx(2, "usage: watch [-n SECONDS] COMMAND [ARG...]");
    bool terminal = isatty(STDOUT_FILENO);
    for (;;) {
        if (terminal) {
            if (fputs("\033[H\033[2J", stdout) == EOF || fflush(stdout) == EOF)
                err(1, "stdout");
        }
        int status, result = run_command(argv + optind, &status);
        if (result) {
            errno = result;
            err(result == ENOENT ? 127 : 126, "%s", argv[optind]);
        }
        if (WIFSIGNALED(status) && WTERMSIG(status) == SIGINT)
            return command_status(status);
        struct timespec remaining = interval;
        while (nanosleep(&remaining, &remaining) < 0) {
            if (errno != EINTR)
                err(1, "sleep");
        }
    }
}
