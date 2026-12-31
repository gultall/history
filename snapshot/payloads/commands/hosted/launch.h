#ifndef GULTALL_HOSTED_LAUNCH_H
#define GULTALL_HOSTED_LAUNCH_H

#include "input.h"
#include <spawn.h>
#include <signal.h>
#include <sys/wait.h>

extern char **environ;

static inline int run_command(char **argv, int *wait_status) {
    pid_t pid;
    int error = posix_spawnp(&pid, argv[0], NULL, NULL, argv, environ);
    if (error)
        return error;
    while (waitpid(pid, wait_status, 0) < 0) {
        if (errno != EINTR)
            return errno;
    }
    return 0;
}

static inline int command_status(int status) {
    if (WIFEXITED(status))
        return WEXITSTATUS(status);
    return WIFSIGNALED(status) ? 128 + WTERMSIG(status) : 125;
}

#endif
