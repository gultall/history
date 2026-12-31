#include "native.h"
#include "gultall.h"

#include <errno.h>
#include <limits.h>
#include <signal.h>
#include <stdbool.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>

uint64_t pd_spawn_plan_directory(const struct pd_spawn_plan *);
int pd_spawn_plan_exports(struct pd_spawn_plan *, gultall_spawn_fd **, size_t *, uint64_t[3]);

struct child {
    struct child *next;
    pid_t pid;
    uint64_t completion;
    size_t refs;
};

static uint32_t child_lock;
static struct child *children;

pid_t pd_getpid(void) {
    return (pid_t)gultall_hosted_pid(0);
}

static void release_child(struct child *child) {
    if (__atomic_fetch_sub(&child->refs, 1, __ATOMIC_ACQ_REL) == 1) {
        if (child->completion)
            gultall_handle_close(child->completion);
        free(child);
    }
}

static int counted_vector(char *const input[], gultall_arg **output, uint64_t *count) {
    size_t n = 0;
    if (input) {
        while (input[n]) {
            if (n == SIZE_MAX / sizeof(gultall_arg))
                return E2BIG;
            ++n;
        }
    }
    gultall_arg *args = n ? calloc(n, sizeof(*args)) : NULL;
    if (n && !args)
        return ENOMEM;
    for (size_t i = 0; i < n; ++i)
        args[i] = (gultall_arg){(uintptr_t)input[i], strlen(input[i])};
    *output = args;
    *count = n;
    return 0;
}

static int64_t launch(gultall_spawn_hosted_desc *desc, const char *path, size_t length) {
    desc->base.base.base.path = (uintptr_t)path;
    desc->base.base.base.path_bytes = length;
    return gultall_process_spawn((uintptr_t)desc);
}

static int64_t launch_search(gultall_spawn_hosted_desc *desc, const char *file) {
    const char *path = getenv("PATH");
    if (!path)
        path = "/bin";
    size_t bytes = strlen(file);
    int64_t missing = -ENOENT;
    for (;;) {
        const char *end = strchr(path, ':');
        size_t directory = end ? (size_t)(end - path) : strlen(path);
        size_t size;
        if (__builtin_add_overflow(directory, bytes, &size) || size == SIZE_MAX)
            return -ENAMETOOLONG;
        char *candidate = malloc(size + 1);
        if (!candidate)
            return -ENOMEM;
        memcpy(candidate, path, directory);
        if (directory)
            candidate[directory++] = '/';
        memcpy(candidate + directory, file, bytes);
        int64_t result = launch(desc, candidate, directory + bytes);
        free(candidate);
        if (result == -EACCES)
            missing = result;
        else if (result != -ENOENT && result != -ENOTDIR)
            return result;
        if (!end)
            return missing;
        path = end + 1;
    }
}

int pd_spawn_run(struct pd_spawn_plan *plan, pid_t *pid, const char *path,
                 char *const argv[], char *const envp[], int search) {
    if (!path || !*path)
        return ENOENT;
    gultall_spawn_hosted_desc desc = {0};
    desc.base.base.base.size = sizeof(desc);
    desc.base.base.base.version = 8;
    desc.base.base.foreground = pd_spawn_plan_directory(plan);
    gultall_arg *arguments = NULL, *environment = NULL;
    gultall_spawn_fd *fds = NULL;
    uint64_t streams[3] = {0};
    size_t count;
    int e = counted_vector(argv, &arguments, &desc.base.base.base.argument_count);
    if (!e)
        e = counted_vector(envp, &environment, &desc.base.base.base.environment_count);
    if (!e)
        e = pd_spawn_plan_exports(plan, &fds, &count, streams);
    struct child *child = e ? NULL : calloc(1, sizeof(*child));
    if (!e && !child)
        e = ENOMEM;
    if (!e) {
        desc.base.base.base.arguments = (uintptr_t)arguments;
        desc.base.base.base.environment = (uintptr_t)environment;
        desc.base.stdin_handle = streams[0];
        desc.base.stdout_handle = streams[1];
        desc.base.stderr_handle = streams[2];
        desc.fds = (uintptr_t)fds;
        desc.fd_count = count;
        int64_t result = search && !strchr(path, '/')
            ? launch_search(&desc, path) : launch(&desc, path, strlen(path));
        if (result < 0)
            e = (int)-result;
        else {
            child->completion = result;
            child->refs = 1;
            // Spawn installs a WAIT handle before returning. Its immutable
            // identity remains available even if the child has already exited.
            int64_t identity = gultall_hosted_pid(child->completion);
            if (identity <= 0 || identity > INT_MAX)
                abort();
            child->pid = (pid_t)identity;
            pd_lock_word(&child_lock);
            if (pid)
                *pid = child->pid;
            child->next = children;
            children = child;
            pd_unlock_word(&child_lock);
        }
    }
    if (e)
        free(child);
    free(arguments);
    free(environment);
    free(fds);
    return e;
}

static int status_word(const gultall_wait_result *result) {
    if (result->kind == 1)
        return (result->status & 0xff) << 8;
    if (result->kind == 2) {
        switch (result->detail) {
        case 0: return SIGFPE;
        case 3: return SIGTRAP;
        case 6: return SIGILL;
        default: return SIGSEGV;
        }
    }
    return result->kind == 4 && result->detail == 3 ? SIGINT : SIGKILL;
}

int pd_waitpid(pid_t pid, int *status, int flags, pid_t *ret) {
    if (pid == 0 || pid < -1)
        return ENOSYS;
    if (flags & ~WNOHANG)
        return EINVAL;
    for (;;) {
        pd_lock_word(&child_lock);
        size_t count = 0;
        for (struct child *child = children; child; child = child->next) {
            if (pid == -1 || child->pid == pid)
                ++count;
        }
        if (!count) {
            pd_unlock_word(&child_lock);
            return ECHILD;
        }
        uint64_t *handles = calloc(count, sizeof(*handles));
        struct child **pins = calloc(count, sizeof(*pins));
        if (!handles || !pins) {
            pd_unlock_word(&child_lock);
            free(handles);
            free(pins);
            return ENOMEM;
        }
        size_t at = 0;
        for (struct child *child = children; child; child = child->next) {
            if (pid == -1 || child->pid == pid) {
                __atomic_fetch_add(&child->refs, 1, __ATOMIC_RELAXED);
                handles[at] = child->completion;
                pins[at++] = child;
            }
        }
        pd_unlock_word(&child_lock);

        gultall_wait_result done;
        // Wait-any refreshes its snapshot to observe children concurrently
        // launched by another thread. A single-pid wait stays event-driven.
        bool finite = (flags & WNOHANG) || pid == -1;
        uint64_t deadline = flags & WNOHANG ? 0 : finite ? gultall_monotonic_time() + 20000000 : 0;
        gultall_wait_desc desc = {
            sizeof(desc), 1, finite, (uintptr_t)handles, count, deadline, (uintptr_t)&done, 0,
        };
        int64_t result = gultall_process_wait((uintptr_t)&desc);
        bool reaped = false;
        if (!result) {
            struct child *finished = pins[done.index];
            pd_lock_word(&child_lock);
            struct child **link = &children;
            while (*link && *link != finished)
                link = &(*link)->next;
            if (*link) {
                *link = finished->next;
                reaped = true;
            }
            pd_unlock_word(&child_lock);
            if (reaped) {
                if (status)
                    *status = status_word(&done);
                *ret = finished->pid;
                release_child(finished); // registry reference
            }
        }
        for (size_t i = 0; i < count; ++i)
            release_child(pins[i]);
        free(handles);
        free(pins);
        if (reaped)
            return 0;
        if (!result)
            continue; // a concurrent waiter already reaped the selected child
        if (result != -ETIMEDOUT)
            return (int)-result;
        if (flags & WNOHANG) {
            *ret = 0;
            return 0;
        }
    }
}
