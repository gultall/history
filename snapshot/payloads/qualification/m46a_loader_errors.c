#include <dlfcn.h>
#include <inttypes.h>
#include <link.h>
#include <pthread.h>
#include <spawn.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>

#include "../lib/gultall.h"

extern char **environ;

__attribute__((weak)) extern size_t __gultall_test_rtld_allocations(void);
__attribute__((weak)) extern void __gultall_test_rtld_tls_window_arm(int mode);
__attribute__((weak)) extern int __gultall_test_rtld_tls_window_state(void);
__attribute__((weak)) extern void __gultall_test_rtld_tls_window_release(void);

static int trace[6];
static unsigned position;

void m46a_record(int value) {
    if (position < sizeof trace / sizeof trace[0])
        trace[position] = value;
    ++position;
}

struct measurements {
    uint64_t resident;
    unsigned images;
    size_t allocations;
};

static int count_image(struct dl_phdr_info *info, size_t size, void *argument) {
    (void)info;
    (void)size;
    ++*(unsigned *)argument;
    return 0;
}

static bool measure(struct measurements *result) {
    result->allocations = __gultall_test_rtld_allocations
        ? __gultall_test_rtld_allocations() : 0;
    result->images = 0;
    if (dl_iterate_phdr(count_image, &result->images))
        return false;

    static const char path[] = "/sys/processes";
    gultall_fs_open_desc open = {
        sizeof(open), 1, 0, (uintptr_t)path, sizeof(path) - 1, GULTALL_FS_READ,
    };
    int64_t handle = gultall_fs_open((uintptr_t)&open);
    if (handle < 0)
        return false;

    char row[1024], chunk[512];
    gultall_fs_io_desc io = {
        sizeof(io), 1, 0, handle, (uintptr_t)chunk, sizeof(chunk), 0,
    };
    size_t used = 0;
    bool found = false, valid = true;
    int64_t count;
    while (valid && (count = gultall_fs_read((uintptr_t)&io)) > 0) {
        for (size_t i = 0; i < (size_t)count; ++i) {
            if (chunk[i] != '\n') {
                if (used == sizeof(row) - 1) {
                    valid = false;
                    break;
                }
                row[used++] = chunk[i];
                continue;
            }
            row[used] = 0;
            used = 0;
            if (!strstr(row, "\"name\":\"m46a_loader_errors\""))
                continue;
            const char key[] = "\"resident_bytes\":";
            char *number = strstr(row, key);
            if (found || !number) {
                valid = false;
                break;
            }
            char *end;
            number += sizeof(key) - 1;
            result->resident = strtoull(number, &end, 10);
            found = end != number && *end == ',';
            valid = found;
        }
    }
    bool closed = gultall_handle_close(handle) == 0;
    return valid && found && count == 0 && closed;
}

static bool equal_measurements(const struct measurements *a, const struct measurements *b,
                               const char *context) {
    if (a->images == b->images && a->allocations == b->allocations && a->resident == b->resident)
        return true;
    fprintf(stderr, "%s accounting mismatch: images=%u/%u allocs=%zu/%zu resident=%" PRIu64 "/%" PRIu64 "\n",
            context, b->images, a->images, b->allocations, a->allocations,
            b->resident, a->resident);
    return false;
}

static int rejects(const char *path, const char *diagnostic, const struct measurements *baseline) {
    struct measurements warmed = *baseline, after;
    for (int round = 0; round < 2; ++round) {
        dlerror();
        if (dlopen(path, RTLD_NOW))
            return 0;
        const char *error = dlerror();
        if (!error || !strstr(error, diagnostic)) {
            fprintf(stderr, "%s produced %s\n", path, error ? error : "<no diagnostic>");
            return 0;
        }
        if (dlerror() || !measure(&after))
            return 0;
        if (round == 0) {
            if (after.images != baseline->images || after.allocations != baseline->allocations) {
                fprintf(stderr, "%s warmup mismatch: images=%u/%u allocs=%zu/%zu\n",
                        path, after.images, baseline->images,
                        after.allocations, baseline->allocations);
                return 0;
            }
            warmed = after;
        } else if (!equal_measurements(&warmed, &after, path)) {
            return 0;
        }
    }
    return 1;
}

struct window_test {
    int mode;
    void *handle;
    int had_error;
    pthread_mutex_t lock;
    pthread_cond_t cond;
    int peer_go;
    int *(*tls_ptr)(void);
    int peer_ok;
};

static void *loader_worker(void *argument) {
    struct window_test *test = argument;
    dlerror();
    test->handle = dlopen("/lib/libm46a_tls_register.so", RTLD_NOW);
    test->had_error = dlerror() != NULL;
    return NULL;
}

static void *peer_worker(void *argument) {
    struct window_test *test = argument;
    pthread_mutex_lock(&test->lock);
    while (!test->peer_go)
        pthread_cond_wait(&test->cond, &test->lock);
    int *(*getter)(void) = test->tls_ptr;
    pthread_mutex_unlock(&test->lock);
    if (getter) {
        int *slot = getter();
        if (slot && *slot == 46) {
            *slot = 99;
            test->peer_ok = (*getter() == 99);
        }
    } else {
        test->peer_ok = 1;
    }
    return NULL;
}

static int exercise_tls_window(int mode) {
    struct window_test test = {
        .mode = mode,
        .lock = PTHREAD_MUTEX_INITIALIZER,
        .cond = PTHREAD_COND_INITIALIZER,
    };
    __gultall_test_rtld_tls_window_arm(mode);
    pthread_t loader, peer;
    if (pthread_create(&loader, NULL, loader_worker, &test))
        return 0;
    while (!__gultall_test_rtld_tls_window_state())
        gultall_nanosleep(100000);
    // Create a new thread while loaderStateLock is held and TLS slot is unpublished.
    if (pthread_create(&peer, NULL, peer_worker, &test)) {
        __gultall_test_rtld_tls_window_release();
        pthread_join(loader, NULL);
        return 0;
    }
    __gultall_test_rtld_tls_window_release();
    if (pthread_join(loader, NULL))
        return 0;

    int ok = 1;
    if (mode == 1) {
        int (*ctor_ok)(void) = test.handle ? dlsym(test.handle, "m46a_registration_ok") : NULL;
        int *(*getter)(void) = test.handle ? dlsym(test.handle, "m46a_registered_tls_ptr") : NULL;
        if (!test.handle || !ctor_ok || !ctor_ok() || !getter || *getter() != 46)
            ok = 0;
        pthread_mutex_lock(&test.lock);
        test.tls_ptr = ok ? getter : NULL;
        test.peer_go = 1;
        pthread_cond_signal(&test.cond);
        pthread_mutex_unlock(&test.lock);
        if (pthread_join(peer, NULL) || !test.peer_ok || (getter && *getter() != 46))
            ok = 0;
        if (test.handle && dlclose(test.handle))
            ok = 0;
    } else {
        if (test.handle || !test.had_error)
            ok = 0;
        pthread_mutex_lock(&test.lock);
        test.peer_go = 1;
        pthread_cond_signal(&test.cond);
        pthread_mutex_unlock(&test.lock);
        if (pthread_join(peer, NULL) || !test.peer_ok)
            ok = 0;
    }
    return ok;
}

static int read_pipe_all(int fd, char *buffer, size_t capacity) {
    size_t used = 0;
    while (used < capacity - 1) {
        ssize_t count = read(fd, buffer + used, capacity - used - 1);
        if (count < 0)
            return -1;
        if (!count)
            break;
        used += (size_t)count;
    }
    buffer[used] = 0;
    return (int)used;
}

static int check_origin_startup(const char *path, int expected_status,
                                const char *expected_out, const char *expected_err) {
    int out_pipe[2], err_pipe[2];
    if (pipe(out_pipe) || pipe(err_pipe))
        return 0;
    posix_spawn_file_actions_t actions;
    if (posix_spawn_file_actions_init(&actions)) {
        close(out_pipe[0]);
        close(out_pipe[1]);
        close(err_pipe[0]);
        close(err_pipe[1]);
        return 0;
    }
    int error = posix_spawn_file_actions_adddup2(&actions, out_pipe[1], STDOUT_FILENO);
    if (!error)
        error = posix_spawn_file_actions_adddup2(&actions, err_pipe[1], STDERR_FILENO);
    const int fds[] = {out_pipe[0], out_pipe[1], err_pipe[0], err_pipe[1]};
    for (size_t i = 0; !error && i < sizeof(fds) / sizeof(*fds); ++i) {
        if (fds[i] != STDOUT_FILENO && fds[i] != STDERR_FILENO)
            error = posix_spawn_file_actions_addclose(&actions, fds[i]);
    }
    pid_t pid = 0;
    char *const argv[] = {(char *)path, NULL};
    if (!error)
        error = posix_spawn(&pid, path, &actions, NULL, argv, environ);
    posix_spawn_file_actions_destroy(&actions);
    close(out_pipe[1]);
    close(err_pipe[1]);
    if (error) {
        close(out_pipe[0]);
        close(err_pipe[0]);
        return 0;
    }
    char out_buf[256], err_buf[512];
    int out_len = read_pipe_all(out_pipe[0], out_buf, sizeof(out_buf));
    close(out_pipe[0]);
    int err_len = read_pipe_all(err_pipe[0], err_buf, sizeof(err_buf));
    close(err_pipe[0]);
    int status = 0;
    if (waitpid(pid, &status, 0) != pid || !WIFEXITED(status)
            || WEXITSTATUS(status) != expected_status || out_len < 0 || err_len < 0) {
        fprintf(stderr, "origin startup %s status=%d out=%s err=%s\n",
                path, status, out_buf, err_buf);
        return 0;
    }
    if (expected_out && *expected_out) {
        if (!strstr(out_buf, expected_out)) {
            fprintf(stderr, "origin startup %s stdout mismatch: %s\n", path, out_buf);
            return 0;
        }
    } else if (out_len != 0) {
        fprintf(stderr, "origin startup %s unexpected stdout: %s\n", path, out_buf);
        return 0;
    }
    if (expected_err && *expected_err) {
        if (!strstr(err_buf, expected_err)) {
            fprintf(stderr, "origin startup %s stderr mismatch: %s\n", path, err_buf);
            return 0;
        }
    } else if (err_len != 0) {
        fprintf(stderr, "origin startup %s unexpected stderr: %s\n", path, err_buf);
        return 0;
    }
    return 1;
}

static int exercise_origin_candidates(void) {
    char saved_cwd[256];
    if (!getcwd(saved_cwd, sizeof(saved_cwd))) {
        fprintf(stderr, "origin check: getcwd failed\n");
        return 0;
    }
    if (chdir("/lib")) {
        fprintf(stderr, "origin check: chdir(/lib) failed\n");
        return 0;
    }

    int ok = 0;
    struct measurements baseline;
    if (!measure(&baseline) || !measure(&baseline)) {
        fprintf(stderr, "origin check: baseline measurement failed\n");
        goto cleanup;
    }

    // 1. Runtime dlopen checks: malformed, unsupported-tag, and execute-denied $ORIGIN
    //    candidates must stop lookup despite valid /lib/libm46a_native.so and report
    //    the failing candidate path through rollback.
    if (!rejects("/tests/m46a_origin/malformed/libm46a_origin_dep.so",
                 "/tests/m46a_origin/malformed/libm46a_native.so: Invalid shared object image",
                 &baseline))
        goto cleanup;
    if (!rejects("/tests/m46a_origin/unsupported/libm46a_origin_dep.so",
                 "/tests/m46a_origin/unsupported/libm46a_native.so: Unsupported ELF dynamic tag 0x000000000000000f",
                 &baseline))
        goto cleanup;
    if (!rejects("/tests/m46a_origin/denied/libm46a_origin_dep.so",
                 "/tests/m46a_origin/denied/libm46a_native.so: Shared object access denied",
                 &baseline))
        goto cleanup;

    // 2. Absent $ORIGIN candidate continues lookup to /lib/libm46a_native.so and succeeds.
    void *handle = dlopen("/tests/m46a_origin/fallback/libm46a_origin_dep.so", RTLD_NOW);
    unsigned (*step)(void) = handle ? dlsym(handle, "m46a_origin_step") : NULL;
    if (!handle || !step || step() != 1 || dlclose(handle)) {
        fprintf(stderr, "origin check: fallback dlopen failed: %s\n",
                handle ? "symbol/close error" : dlerror());
        if (handle)
            dlclose(handle);
        goto cleanup;
    }

    // 3. Startup dependency checks via posix_spawn: malformed, unsupported-tag, and
    //    execute-denied $ORIGIN candidates must exit 127 with full candidate path on stderr.
    if (!check_origin_startup("/tests/m46a_origin/malformed/m46a_origin_startup", 127, "",
            "ld.so: /tests/m46a_origin/malformed/libm46a_native.so: Invalid shared object image"))
        goto cleanup;
    if (!check_origin_startup("/tests/m46a_origin/unsupported/m46a_origin_startup", 127, "",
            "ld.so: /tests/m46a_origin/unsupported/libm46a_native.so: Unsupported ELF dynamic tag 0x000000000000000f"))
        goto cleanup;
    if (!check_origin_startup("/tests/m46a_origin/denied/m46a_origin_startup", 127, "",
            "ld.so: /tests/m46a_origin/denied/libm46a_native.so: Shared object access denied"))
        goto cleanup;
    if (!check_origin_startup("/tests/m46a_origin/fallback/m46a_origin_startup", 0,
            "M46A origin startup: PASS", ""))
        goto cleanup;

    ok = 1;

cleanup:
    if (chdir(saved_cwd))
        return 0;
    return ok;
}

struct production_peer_check {
    int *(*getter)(void);
    int *ctor_slot;
    int ok;
};

static void *production_peer_worker(void *argument) {
    struct production_peer_check *check = argument;
    int *slot = check->getter();
    if (slot && slot != check->ctor_slot && *slot == 46) {
        *slot = 99;
        check->ok = (check->getter() == slot && *slot == 99);
    }
    return NULL;
}

int main(void) {
    const int expected[] = {3, 1, 2, -2, -1, -3};
    struct measurements baseline, after;
    // Warm /sys/processes reader before capturing baseline.
    if (!measure(&baseline) || !measure(&baseline))
        return 1;
    for (int round = 0; round < 2; ++round) {
        position = 0;
        void *handle = dlopen("/lib/libm46a_cycle_a.so", RTLD_NOW);
        if (!handle) {
            fprintf(stderr, "%s\n", dlerror());
            return 2;
        }
        struct measurements live;
        if (position != 3 || !measure(&live) || live.images != baseline.images + 3)
            return 3;
        if (dlclose(handle) || position != 6 || memcmp(trace, expected, sizeof trace)) {
            for (unsigned i = 0; i < 6; ++i)
                fprintf(stderr, "cycle trace[%u]=%d\n", i, trace[i]);
            return 4;
        }
        if (round == 0 && !measure(&baseline))
            return 5;
        if (round == 1 && (!measure(&after) || !equal_measurements(&baseline, &after, "cycle reload")))
            return 6;
    }
    if (!rejects("/lib/libm46a_malformed.so",
                 "/lib/libm46a_malformed.so: Invalid shared object image", &baseline)
        || !rejects("/lib/libm46a_unsupported.so",
                    "/lib/libm46a_unsupported.so: Unsupported ELF dynamic tag 0x000000000000000f",
                    &baseline)
        || !rejects("/lib/libm46a_unresolved.so", "Could not relocate", &baseline)
        || !exercise_origin_candidates())
        return 7;

    bool have_hooks = __gultall_test_rtld_tls_window_arm
        && __gultall_test_rtld_tls_window_state && __gultall_test_rtld_tls_window_release;
    bool no_hooks = !__gultall_test_rtld_tls_window_arm
        && !__gultall_test_rtld_tls_window_state && !__gultall_test_rtld_tls_window_release;
    if (!have_hooks && !no_hooks)
        return 8;
    if (have_hooks) {
        // First pass warms pthread/TLS slabs; second pass checks exact accounting.
        if (!exercise_tls_window(1) || !measure(&baseline) || !measure(&baseline))
            return 9;
        if (!exercise_tls_window(1) || !measure(&after)
            || !equal_measurements(&baseline, &after, "tls publish window"))
            return 10;
        if (!exercise_tls_window(2) || !measure(&after)
            || !equal_measurements(&baseline, &after, "tls rollback window"))
            return 11;
        puts("M46A dependency cycles and loader rollback: PASS (tls-windows=2)");
    } else {
        for (int round = 0; round < 2; ++round) {
            void *handle = dlopen("/lib/libm46a_tls_register.so", RTLD_NOW);
            int (*ctor_ok)(void) = handle ? dlsym(handle, "m46a_registration_ok") : NULL;
            int *(*getter)(void) = handle ? dlsym(handle, "m46a_registered_tls_ptr") : NULL;
            if (!handle || !ctor_ok || !ctor_ok() || !getter || *getter() != 17) {
                if (handle)
                    dlclose(handle);
                return 9;
            }
            struct production_peer_check peer_check = {
                .getter = getter,
                .ctor_slot = getter(),
            };
            pthread_t peer;
            if (pthread_create(&peer, NULL, production_peer_worker, &peer_check)
                    || pthread_join(peer, NULL) || !peer_check.ok || *getter() != 17
                    || dlclose(handle))
                return 9;
            if (round == 0 && (!measure(&baseline) || !measure(&baseline)))
                return 10;
            if (round == 1 && (!measure(&after)
                || !equal_measurements(&baseline, &after, "tls register")))
                return 11;
        }
        puts("M46A dependency cycles and loader rollback: PASS (production ld.so)");
    }
    return 0;
}
