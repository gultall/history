#include <spawn.h>
#include <stddef.h>
#include <stdio.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

extern char **environ;

struct hosted_child {
    int input[2], output[2], diagnostic[2];
    pid_t pid;
};

static int read_stream(int fd, char *data, size_t capacity) {
    size_t used = 0;
    while (used < capacity - 1) {
        ssize_t count = read(fd, data + used, capacity - used - 1);
        if (count < 0)
            return -1;
        if (!count)
            break;
        used += count;
    }
    data[used] = 0;
    return (int)used;
}

static int read_exact(int fd, char *data, size_t expected) {
    size_t used = 0;
    while (used < expected) {
        ssize_t count = read(fd, data + used, expected - used);
        if (count <= 0)
            return -1;
        used += count;
    }
    data[used] = 0;
    return 0;
}

static int spawn_child(struct hosted_child *child, const char *path) {
    if (pipe(child->input) || pipe(child->output) || pipe(child->diagnostic))
        return 1;

    posix_spawn_file_actions_t actions;
    if (posix_spawn_file_actions_init(&actions))
        return 2;
    int error = posix_spawn_file_actions_adddup2(&actions, child->input[0], 5);
    if (!error)
        error = posix_spawn_file_actions_adddup2(&actions, child->output[1], STDOUT_FILENO);
    if (!error)
        error = posix_spawn_file_actions_adddup2(&actions, child->diagnostic[1], STDERR_FILENO);
    const int fds[] = {
        child->input[0], child->input[1],
        child->output[0], child->output[1],
        child->diagnostic[0], child->diagnostic[1],
    };
    for (size_t i = 0; !error && i < sizeof(fds) / sizeof(*fds); ++i) {
        if (fds[i] != 5 && fds[i] != STDOUT_FILENO && fds[i] != STDERR_FILENO)
            error = posix_spawn_file_actions_addclose(&actions, fds[i]);
    }
    if (error) {
        posix_spawn_file_actions_destroy(&actions);
        return 3;
    }

    char *const argv[] = {(char *)path, NULL};
    error = posix_spawn(&child->pid, path, &actions, NULL, argv, environ);
    posix_spawn_file_actions_destroy(&actions);
    close(child->input[0]);
    close(child->output[1]);
    close(child->diagnostic[1]);
    return error ? 4 : 0;
}

static int run_missing(const char *path) {
    struct hosted_child child;
    int error = spawn_child(&child, path);
    if (error)
        return error;
    close(child.input[1]);

    char out[128], err[512];
    int stdout_count = read_stream(child.output[0], out, sizeof(out));
    close(child.output[0]);
    int stderr_count = read_stream(child.diagnostic[0], err, sizeof(err));
    close(child.diagnostic[0]);
    int status;
    if (waitpid(child.pid, &status, 0) != child.pid || !WIFEXITED(status)
            || stdout_count < 0 || stderr_count < 0)
        return 6;
    return WEXITSTATUS(status) == 127 && stdout_count == 0
        && strstr(err, "libm46a_hosted_missing.so") != NULL
        && strstr(err, "Cannot locate requested shared object") != NULL ? 0 : 7;
}

static int run_overlapping(const char *first_path, const char *second_path) {
    struct hosted_child children[2];
    const char *paths[2] = {first_path, second_path};
    for (unsigned i = 0; i < 2; ++i) {
        int error = spawn_child(&children[i], paths[i]);
        if (error)
            return error;
        if (write(children[i].input[1], "C", 1) != 1)
            return 5;
    }
    const char expected_prefix[] = "M46A constructor stdout\nR";
    for (unsigned i = 0; i < 2; ++i) {
        char prefix[64];
        if (read_exact(children[i].output[0], prefix, sizeof(expected_prefix) - 1)
                || strcmp(prefix, expected_prefix))
            return 8;
    }
    for (unsigned i = 0; i < 2; ++i) {
        if (write(children[i].input[1], "M", 1) != 1)
            return 5;
        close(children[i].input[1]);
    }
    for (unsigned i = 0; i < 2; ++i) {
        char out[128], err[512];
        int stdout_count = read_stream(children[i].output[0], out, sizeof(out));
        close(children[i].output[0]);
        int stderr_count = read_stream(children[i].diagnostic[0], err, sizeof(err));
        close(children[i].diagnostic[0]);
        int status;
        if (waitpid(children[i].pid, &status, 0) != children[i].pid || !WIFEXITED(status)
                || stdout_count < 0 || stderr_count < 0)
            return 6;
        if (WEXITSTATUS(status) || strcmp(out, "M46A main stdout\n")
                || strcmp(err, "M46A main stderr\n"))
            return 9;
    }
    return 0;
}

int main(int argc, char **argv) {
    if (argc != 4)
        return 1;
    int error = run_overlapping(argv[1], argv[2]);
    if (error) {
        printf("M46A overlapping hosted descriptors failed: %d\n", error);
        return error;
    }
    error = run_missing(argv[3]);
    if (error) {
        printf("M46A redirected loader failure failed: %d\n", error);
        return error;
    }
    puts("M46A hosted descriptors and loader stderr: PASS (overlapping=2)");
    return 0;
}
