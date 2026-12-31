#include <errno.h>
#include <inttypes.h>
#include <pthread.h>
#include <spawn.h>
#include <stdio.h>
#include <sys/wait.h>
#include <unistd.h>
#include <sys/gultall.h>

#include "gultall.h"

#define PATH_ACCESS(path, mask) gultall_fs_access(path, sizeof(path) - 1, mask)

static int expect(const char *operation, int64_t actual, int64_t expected) {
    if (actual == expected)
        return 0;
    fprintf(stderr, "%s: expected %" PRId64 ", got %" PRId64 "\n",
            operation, expected, actual);
    return 1;
}

static void *thread_pid(void *out) {
    *(pid_t *)out = getpid();
    return NULL;
}

static int check_children(pid_t self) {
    pid_t children[2];
    char *env[] = {NULL};
    char *files[] = {"pid-first", "pid-second"};
    for (int i = 0; i < 2; ++i) {
        char *args[] = {"./native-access", files[i], NULL};
        if (posix_spawn(&children[i], args[0], NULL, NULL, args, env)
                || children[i] <= 0 || children[i] == self)
            return 1;
    }
    if (children[0] == children[1])
        return 1;
    for (int i = 0; i < 2; ++i) {
        int status;
        if (waitpid(i ? -1 : children[i], &status, 0) != children[i]
                || !WIFEXITED(status) || WEXITSTATUS(status) != 0)
            return 1;
        FILE *f = fopen(files[i], "r");
        pid_t reported;
        if (!f || fscanf(f, "%d", &reported) != 1 || fclose(f) || unlink(files[i])
                || expect("child getpid", reported, children[i]))
            return 1;
    }
    return expect("parent getpid", getpid(), self);
}

int main(int argc, char **argv) {
    pid_t self = getpid();
    if (self <= 0 || expect("repeated getpid", getpid(), self)
            || expect("hosted identity", gultall_hosted_pid(0), self)
            || expect("invalid completion", gultall_hosted_pid(UINT64_MAX), -EBADF))
        return 1;
    if (argc == 2) {
        FILE *f = fopen(argv[1], "w");
        return !f || fprintf(f, "%d\n", self) < 0 || fclose(f);
    }
    pthread_t thread;
    pid_t other = 0;
    if (pthread_create(&thread, NULL, thread_pid, &other)
            || pthread_join(thread, NULL) || expect("thread getpid", other, self)
            || check_children(self))
        return 1;
    uint64_t id = gultall_process_id();
    if (!id || id != gultall_process_id() || id != gultall_native_process_id()) {
        fputs("native process identity is zero or inconsistent\n", stderr);
        return 1;
    }
    if (expect("lookup", PATH_ACCESS("conftest", 0), 0)
            || expect("read and execute", PATH_ACCESS("conftest", 5), 0)
            || expect("read and write", PATH_ACCESS("conftest.c", 3), 0)
            || expect("execute denied", PATH_ACCESS("conftest.c", 4), -EACCES)
            || expect("failed initial link", PATH_ACCESS("failed-initial", 0), -ENOENT)
            || expect("empty path", PATH_ACCESS("", 0), -ENOENT)
            || expect("embedded NUL", PATH_ACCESS("conftest\0.c", 0), -EINVAL)
            || expect("invalid mask", PATH_ACCESS("conftest", 8), -EINVAL)
            || expect("invalid path address", gultall_fs_access(NULL, 1, 0), -EFAULT)
            || expect("oversize path", gultall_fs_access("x", UINT64_C(1) << 63, 0), -EOVERFLOW)
            || expect("nondirectory component", PATH_ACCESS("conftest/child", 0), -ENOTDIR))
        return 1;
    printf("M46D native pid %" PRIu64 "\n", id);
    return 0;
}
