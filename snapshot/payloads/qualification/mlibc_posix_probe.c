#define _XOPEN_SOURCE 700
#define _GNU_SOURCE
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <spawn.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <time.h>
#include <sys/wait.h>
#include <unistd.h>
#include <wchar.h>
#include "../lib/gultall.h"

#define CHECK(condition) do { \
    if (!(condition)) { \
        fprintf(stderr, "mlibc_posix_probe:%d: %s (errno %d)\n", __LINE__, #condition, errno); \
        exit(EXIT_FAILURE); \
    } \
} while (0)

static uint64_t monotonic_ns(void) {
    struct timespec time;
    CHECK(clock_gettime(CLOCK_MONOTONIC, &time) == 0);
    return (uint64_t)time.tv_sec * 1000000000 + time.tv_nsec;
}

static uint32_t futex_word;

// This native worker deliberately uses only raw syscalls before TLS setup.
__attribute__((used, noinline)) static _Noreturn void wait_worker(void) {
    uint64_t deadline = gultall_monotonic_time() + 2000000000;
    int64_t result = gultall_futex_wait(&futex_word, 0, deadline);
    gultall_thread_exit(result == 0 ? 0 : 1);
}

__attribute__((naked)) static void wait_entry(void) {
    __asm__("call wait_worker" ::: "memory");
}

static void futex_wait_and_wake(void) {
    uint32_t unrelated = 0;
    CHECK(gultall_futex_wake(&unrelated, 1) == 0);
    CHECK(gultall_futex_wait(&futex_word, 1, UINT64_MAX) == -EAGAIN);
    CHECK(gultall_futex_wait(&futex_word, 0, monotonic_ns() + 2000000) == -ETIMEDOUT);
    CHECK(gultall_futex_wait((uint32_t *)1, 0, 0) == -EINVAL);
    int64_t reserved = gultall_reserve(4096);
    CHECK(reserved > 0);
    CHECK(gultall_futex_wait((uint32_t *)(uintptr_t)reserved, 0, 0) == -EFAULT);
    CHECK(gultall_release(reserved, 4096) == 0);

    gultall_thread_desc thread = {sizeof(thread), 1, 0, (uintptr_t)wait_entry, 0, 16384};
    int64_t handle = gultall_thread_create((uintptr_t)&thread);
    CHECK(handle > 0);
    uint64_t until = monotonic_ns() + 1000000000;
    int64_t woken;
    while ((woken = gultall_futex_wake(&futex_word, 1)) == 0) {
        CHECK(monotonic_ns() < until);
        CHECK(gultall_nanosleep(1000000) == 0);
    }
    CHECK(woken == 1);
    CHECK(gultall_thread_join(handle) == 0);
    CHECK(gultall_handle_close(handle) == 0);
    CHECK(gultall_futex_wake(&futex_word, UINT32_MAX) == 0);
}

static void paths(void) {
    char *cwd = getcwd(NULL, 0);
    CHECK(cwd);
    CHECK(chdir("/etc") == 0);
    char buffer[32];
    CHECK(getcwd(buffer, sizeof(buffer)) == buffer && strcmp(buffer, "/etc") == 0);
    CHECK(getcwd(buffer, 1) == NULL && errno == ERANGE);
    CHECK(getcwd(NULL, 1) == NULL && errno == ERANGE);
    CHECK(chdir("version.jsonc") == -1 && errno == ENOTDIR);
    CHECK(chdir(cwd) == 0);
    free(cwd);

    CHECK(symlink("/etc/version.jsonc", "m41b-created") == 0);
    CHECK(symlink("/etc", "m41b-created") == -1 && errno == EEXIST);
    CHECK(rename("m41b-created", "m41b-renamed") == 0);
    CHECK(realpath("m41b-created", NULL) == NULL && errno == ENOENT);
    CHECK(symlink("m41b-renamed", "m41b-indirect") == 0);
    char *resolved = realpath("m41b-indirect", NULL);
    CHECK(resolved && strcmp(resolved, "/etc/version.jsonc") == 0);
    free(resolved);
    CHECK(realpath("m41b-indirect/child", NULL) == NULL && errno == ENOTDIR);
    CHECK(symlink("m41b-loop", "m41b-loop") == 0);
    CHECK(realpath("m41b-loop", NULL) == NULL && errno == ELOOP);
}

static void directory(void) {
    CHECK(opendir("/etc/version.jsonc") == NULL && errno == ENOTDIR);
    DIR *dir = opendir(".");
    CHECK(dir);
    struct dirent *entry;
    int found = 0;
    errno = 0;
    while ((entry = readdir(dir)) != NULL) {
        if (strcmp(entry->d_name, "m41b-renamed") == 0) {
            CHECK(entry->d_type == DT_LNK && entry->d_ino != 0);
            found++;
        }
    }
    CHECK(errno == 0 && found == 1);
    rewinddir(dir);
    CHECK(readdir(dir) != NULL);
    CHECK(closedir(dir) == 0);

    char entries[512];
    CHECK(posix_getdents(-1, entries, sizeof(entries), 0) == -1 && errno == EBADF);

    // R41B-04: ordinary read-only directory open, fstat, fdopendir, and write rejection.
    int dfd = open("/etc", O_RDONLY);
    CHECK(dfd >= 0);
    struct stat dst;
    CHECK(fstat(dfd, &dst) == 0 && S_ISDIR(dst.st_mode));
    char byte;
    CHECK(read(dfd, &byte, 1) == -1 && errno == EISDIR);
    DIR *from_fd = fdopendir(dfd);
    CHECK(from_fd != NULL);
    int saw_version = 0;
    errno = 0;
    while ((entry = readdir(from_fd)) != NULL) {
        if (strcmp(entry->d_name, "version.jsonc") == 0)
            saw_version = 1;
    }
    CHECK(errno == 0 && saw_version == 1);
    CHECK(closedir(from_fd) == 0);
    // R41B-21: protected system directory rejects write opens under shipped 0755 ACL policy.
    CHECK(open("/etc", O_WRONLY) == -1 && errno == EACCES);
    CHECK(open("/etc", O_RDWR) == -1 && errno == EACCES);
    // Writable owned directory rejects write opens with EISDIR.
    CHECK(open(".", O_WRONLY) == -1 && errno == EISDIR);
    CHECK(open(".", O_RDWR) == -1 && errno == EISDIR);
}

static void file_status(void) {
    struct stat target, link, opened;
    CHECK(stat("m41b-renamed", &target) == 0 && S_ISREG(target.st_mode));
    CHECK(lstat("m41b-renamed", &link) == 0 && S_ISLNK(link.st_mode));
    CHECK(link.st_size == (off_t)strlen("/etc/version.jsonc"));
    CHECK(target.st_dev != link.st_dev || target.st_ino != link.st_ino);
    CHECK(stat("m41b-created", &opened) == -1 && errno == ENOENT);
    CHECK(stat("m41b-loop", &opened) == -1 && errno == ELOOP);
    CHECK(lstat("m41b-loop", &opened) == 0 && S_ISLNK(opened.st_mode));
    CHECK(fstat(-1, &opened) == -1 && errno == EBADF);

    int fd = open("m41b-renamed", O_RDONLY);
    CHECK(fd >= 0 && fstat(fd, &opened) == 0);
    CHECK(opened.st_dev == target.st_dev && opened.st_ino == target.st_ino);
    CHECK(opened.st_size == target.st_size && opened.st_mode == target.st_mode);
    CHECK(close(fd) == 0);

    fd = open("m41b-modes", O_WRONLY | O_CREAT | O_EXCL, 0000);
    CHECK(fd >= 0 && fstat(fd, &opened) == 0);
    CHECK(S_ISREG(opened.st_mode) && (opened.st_mode & S_IWUSR));
    CHECK(close(fd) == 0);
}

static void file_times(const char *path, int dirfd) {
    struct stat status;
    const struct timespec initial[2] = {{1000000000, 123456789}, {1100000000, 987654321}};
    CHECK(utimensat(dirfd, path, initial, 0) == 0);
    if (dirfd != AT_FDCWD)
        return;
    CHECK(stat(path, &status) == 0);
    CHECK(status.st_atim.tv_sec == initial[0].tv_sec && status.st_atim.tv_nsec == initial[0].tv_nsec);
    CHECK(status.st_mtim.tv_sec == initial[1].tv_sec && status.st_mtim.tv_nsec == initial[1].tv_nsec);

    int fd = open(path, O_RDONLY);
    CHECK(fd >= 0);
    const struct timespec invalid[2] = {{0, -1}, {0, UTIME_OMIT}};
    CHECK(futimens(fd, invalid) == -1 && errno == EINVAL);
    const struct timespec omit[2] = {{20, UTIME_OMIT}, {0, 0}};
    CHECK(futimens(fd, omit) == 0 && fstat(fd, &status) == 0);
    CHECK(status.st_atim.tv_sec == initial[0].tv_sec && status.st_atim.tv_nsec == initial[0].tv_nsec);
    CHECK(status.st_mtim.tv_sec == 0 && status.st_mtim.tv_nsec == 0);
    CHECK(futimens(fd, NULL) == 0 && fstat(fd, &status) == 0);
    CHECK(status.st_mtim.tv_sec > initial[1].tv_sec);
    CHECK(close(fd) == 0);
}

static void timestamp_updates(void) {
    file_times("m41b-modes", AT_FDCWD);
    DIR *dir = opendir(".");
    CHECK(dir);
    file_times("m41b-modes", dirfd(dir));
    CHECK(closedir(dir) == 0);
    struct stat status;
    CHECK(stat("m41b-modes", &status) == 0 && status.st_mtim.tv_nsec == 987654321);

    const struct timespec omit[2] = {{0, UTIME_OMIT}, {0, UTIME_OMIT}};
    CHECK(utimensat(AT_FDCWD, "/etc/version.jsonc", omit, 0) == 0);
    CHECK(utimensat(AT_FDCWD, "/etc/version.jsonc", NULL, 0) == -1 && errno == EROFS);
    const struct timespec reserved_min[2] = {{INT64_MIN, 0}, {0, UTIME_OMIT}};
    CHECK(utimensat(AT_FDCWD, "m41b-modes", reserved_min, 0) == -1 && errno == EINVAL);
    CHECK(utimensat(AT_FDCWD, "m41b-loop", NULL, AT_SYMLINK_NOFOLLOW) == 0);
    CHECK(utimensat(AT_FDCWD, "m41b-loop", NULL, 0) == -1 && errno == ELOOP);

    int fd = open("/tmp/m41b-times", O_WRONLY | O_CREAT | O_EXCL, 0600);
    CHECK(fd >= 0 && close(fd) == 0);
    file_times("/tmp/m41b-times", AT_FDCWD);
}

static void descriptors(void) {
    int file = open("m41b-modes", O_RDWR | O_CLOEXEC);
    CHECK(file >= 0 && fcntl(file, F_GETFD) == FD_CLOEXEC);
    CHECK(fcntl(file, F_GETFL) == O_RDWR);
    CHECK(write(file, "abcd", 4) == 4 && lseek(file, 0, SEEK_SET) == 0);
    int high = fcntl(file, F_DUPFD, 1000000);
    CHECK(high == 1000000 && fcntl(high, F_GETFD) == 0);
    CHECK(fcntl(high, F_SETFD, FD_CLOEXEC) == 0 && fcntl(high, F_GETFD) == FD_CLOEXEC);
    CHECK(dup2(high, high) == high && fcntl(high, F_GETFD) == FD_CLOEXEC);

    char buffer[8];
    CHECK(read(high, buffer, 2) == 2 && memcmp(buffer, "ab", 2) == 0);
    CHECK(dup2(-1, high) == -1 && errno == EBADF);
    CHECK(read(file, buffer, sizeof(buffer)) == 2 && memcmp(buffer, "cd", 2) == 0);
    CHECK(close(file) == 0 && lseek(high, -1, SEEK_END) == 3);
    CHECK(read(high, buffer, 1) == 1 && buffer[0] == 'd');

    int ends[2];
    CHECK(pipe(ends) == 0);
    CHECK(fcntl(ends[0], F_GETFL) == O_RDONLY && fcntl(ends[1], F_GETFL) == O_WRONLY);
    CHECK(lseek(ends[0], 0, SEEK_SET) == -1 && errno == ESPIPE);
    int writer = dup(ends[1]);
    CHECK(writer >= 0 && close(ends[1]) == 0);
    CHECK(dup2(writer, high) == high && fcntl(high, F_GETFD) == 0);
    CHECK(close(writer) == 0 && write(high, "pipe", 4) == 4);
    CHECK(close(high) == 0 && read(ends[0], buffer, sizeof(buffer)) == 4);
    CHECK(memcmp(buffer, "pipe", 4) == 0 && read(ends[0], buffer, 1) == 0);
    struct stat status;
    CHECK(fstat(ends[0], &status) == 0 && S_ISFIFO(status.st_mode));
    CHECK(close(ends[0]) == 0);
}

static pthread_mutex_t mutex = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t condition = PTHREAD_COND_INITIALIZER;
static pthread_key_t key;
static pthread_key_t reinstall_key;
static _Thread_local int tls_value = 41;
static unsigned ready, released;
static unsigned destructors;
static unsigned reinstall_calls, reinstall_cleared;

static void key_destructor(void *value) {
    CHECK(value == (void *)1);
    CHECK(pthread_getspecific(key) == NULL);
    __atomic_fetch_add(&destructors, 1, __ATOMIC_RELAXED);
}

static void reinstall_destructor(void *value) {
    if (pthread_getspecific(reinstall_key) == NULL)
        __atomic_fetch_add(&reinstall_cleared, 1, __ATOMIC_RELAXED);
    __atomic_fetch_add(&reinstall_calls, 1, __ATOMIC_RELAXED);
    if (value == (void *)1)
        CHECK(pthread_setspecific(reinstall_key, (void *)2) == 0);
}

static void *reinstall_worker(void *arg) {
    (void)arg;
    CHECK(pthread_setspecific(reinstall_key, (void *)1) == 0);
    return (void *)42;
}

static void *hosted_worker(void *arg) {
    CHECK(tls_value == 41);
    tls_value = (int)(uintptr_t)arg;
    CHECK(pthread_setspecific(key, (void *)1) == 0);
    CHECK(pthread_mutex_lock(&mutex) == 0);
    ++ready;
    CHECK(pthread_cond_broadcast(&condition) == 0);
    while (!released)
        CHECK(pthread_cond_wait(&condition, &mutex) == 0);
    CHECK(pthread_mutex_unlock(&mutex) == 0);
    CHECK(tls_value == (int)(uintptr_t)arg && pthread_getspecific(key) == (void *)1);
    return arg;
}

static void hosted_threads(void) {
    enum { WORKERS = 8 };
    pthread_t threads[WORKERS];
    CHECK(pthread_key_create(&key, key_destructor) == 0);
    CHECK(pthread_join(pthread_self(), NULL) == EDEADLK);
    CHECK(pthread_mutex_lock(&mutex) == 0);
    for (uintptr_t i = 0; i < WORKERS; ++i)
        CHECK(pthread_create(&threads[i], NULL, hosted_worker, (void *)(i + 1)) == 0);
    while (ready != WORKERS)
        CHECK(pthread_cond_wait(&condition, &mutex) == 0);
    released = 1;
    CHECK(pthread_cond_broadcast(&condition) == 0);
    CHECK(pthread_mutex_unlock(&mutex) == 0);
    for (uintptr_t i = 0; i < WORKERS; ++i) {
        void *result = NULL;
        CHECK(pthread_join(threads[i], &result) == 0 && result == (void *)(i + 1));
    }
    CHECK(__atomic_load_n(&destructors, __ATOMIC_RELAXED) == WORKERS);
    CHECK(tls_value == 41 && pthread_getspecific(key) == NULL);

    pthread_attr_t attr;
    CHECK(pthread_attr_init(&attr) == 0);
    CHECK(pthread_attr_setstacksize(&attr, SIZE_MAX - 8191) == 0);
    CHECK(pthread_create(&threads[0], &attr, hosted_worker, (void *)1) == EINVAL);
    CHECK(pthread_attr_setstacksize(&attr, 64 * 1024) == 0);
    CHECK(pthread_attr_setdetachstate(&attr, PTHREAD_CREATE_DETACHED) == 0);
    CHECK(pthread_create(&threads[0], &attr, hosted_worker, (void *)1) == 0);
    CHECK(pthread_attr_destroy(&attr) == 0);
    uint64_t until = monotonic_ns() + 1000000000;
    while (__atomic_load_n(&destructors, __ATOMIC_RELAXED) != WORKERS + 1) {
        CHECK(monotonic_ns() < until);
        CHECK(gultall_nanosleep(1000000) == 0);
    }
    CHECK(pthread_key_delete(key) == 0);

    pthread_condattr_t condattr;
    pthread_cond_t timed;
    CHECK(pthread_condattr_init(&condattr) == 0);
    CHECK(pthread_condattr_setclock(&condattr, CLOCK_MONOTONIC) == 0);
    CHECK(pthread_cond_init(&timed, &condattr) == 0);
    uint64_t deadline = monotonic_ns() + 2000000;
    const struct timespec until_time = {deadline / 1000000000, deadline % 1000000000};
    CHECK(pthread_mutex_lock(&mutex) == 0);
    CHECK(pthread_cond_timedwait(&timed, &mutex, &until_time) == ETIMEDOUT);
    CHECK(pthread_mutex_unlock(&mutex) == 0);
    CHECK(pthread_cond_destroy(&timed) == 0 && pthread_condattr_destroy(&condattr) == 0);

    // R41B-01: TLS destructor sees cleared slot and honors re-registration across passes.
    CHECK(pthread_key_create(&reinstall_key, reinstall_destructor) == 0);
    pthread_t reinstall_thread;
    void *reinstall_ret = NULL;
    CHECK(pthread_create(&reinstall_thread, NULL, reinstall_worker, NULL) == 0);
    CHECK(pthread_join(reinstall_thread, &reinstall_ret) == 0 && reinstall_ret == (void *)42);
    CHECK(__atomic_load_n(&reinstall_calls, __ATOMIC_RELAXED) == 2);
    CHECK(__atomic_load_n(&reinstall_cleared, __ATOMIC_RELAXED) == 2);
    CHECK(pthread_key_delete(reinstall_key) == 0);

    // R41B-03: reject PTHREAD_PROCESS_SHARED while keeping PTHREAD_PROCESS_PRIVATE working.
    pthread_mutexattr_t mattr;
    pthread_mutex_t pmutex;
    CHECK(pthread_mutexattr_init(&mattr) == 0);
    CHECK(pthread_mutexattr_setpshared(&mattr, PTHREAD_PROCESS_SHARED) == ENOTSUP);
    CHECK(pthread_mutexattr_setpshared(&mattr, 99) == EINVAL);
    CHECK(pthread_mutexattr_setpshared(&mattr, PTHREAD_PROCESS_PRIVATE) == 0);
    CHECK(pthread_mutex_init(&pmutex, &mattr) == 0);
    CHECK(pthread_mutex_lock(&pmutex) == 0 && pthread_mutex_unlock(&pmutex) == 0);
    CHECK(pthread_mutex_destroy(&pmutex) == 0 && pthread_mutexattr_destroy(&mattr) == 0);

    pthread_condattr_t cattr;
    pthread_cond_t pcond;
    CHECK(pthread_condattr_init(&cattr) == 0);
    CHECK(pthread_condattr_setpshared(&cattr, PTHREAD_PROCESS_SHARED) == ENOTSUP);
    CHECK(pthread_condattr_setpshared(&cattr, 99) == EINVAL);
    CHECK(pthread_condattr_setpshared(&cattr, PTHREAD_PROCESS_PRIVATE) == 0);
    CHECK(pthread_cond_init(&pcond, &cattr) == 0);
    CHECK(pthread_cond_destroy(&pcond) == 0 && pthread_condattr_destroy(&cattr) == 0);

    pthread_barrierattr_t battr;
    CHECK(pthread_barrierattr_init(&battr) == 0);
    CHECK(pthread_barrierattr_setpshared(&battr, PTHREAD_PROCESS_SHARED) == ENOTSUP);
    CHECK(pthread_barrierattr_setpshared(&battr, PTHREAD_PROCESS_PRIVATE) == 0);
    CHECK(pthread_barrierattr_destroy(&battr) == 0);

    pthread_rwlockattr_t rattr;
    CHECK(pthread_rwlockattr_init(&rattr) == 0);
    CHECK(pthread_rwlockattr_setpshared(&rattr, PTHREAD_PROCESS_SHARED) == ENOTSUP);
    CHECK(pthread_rwlockattr_setpshared(&rattr, PTHREAD_PROCESS_PRIVATE) == 0);
    CHECK(pthread_rwlockattr_destroy(&rattr) == 0);
}

static int spawn_child(void) {
    char bytes[16];
    CHECK(getenv("M41B_CHILD") && strcmp(getenv("M41B_CHILD"), "fresh environment") == 0);
    CHECK(getcwd(bytes, sizeof(bytes)) && strcmp(bytes, "/tmp") == 0);
    CHECK(fcntl(40, F_GETFD) == -1 && errno == EBADF);
    CHECK(fcntl(41, F_GETFD) == -1 && errno == EBADF);
    CHECK(read(42, bytes, 2) == 2 && memcmp(bytes, "ab", 2) == 0);
    CHECK(write(43, "action", 6) == 6);
    CHECK(write(STDOUT_FILENO, "child\n", 6) == 6 && close(STDOUT_FILENO) == 0);
    CHECK(read(STDIN_FILENO, bytes, 1) == 1 && bytes[0] == 'x');
    return 9;
}

static void subprocesses(void) {
    int file = open("m41b-modes", O_RDONLY | O_CLOEXEC);
    CHECK(file >= 0);
    CHECK(dup2(file, 40) == 40 && fcntl(file, F_DUPFD_CLOEXEC, 41) == 41);
    int input[2], output[2];
    CHECK(pipe2(input, O_CLOEXEC) == 0 && pipe2(output, O_CLOEXEC) == 0);
    posix_spawn_file_actions_t actions;
    CHECK(posix_spawn_file_actions_init(&actions) == 0);
    CHECK(posix_spawn_file_actions_adddup2(&actions, input[0], STDIN_FILENO) == 0);
    CHECK(posix_spawn_file_actions_adddup2(&actions, output[1], STDOUT_FILENO) == 0);
    CHECK(posix_spawn_file_actions_adddup2(&actions, 40, 42) == 0);
    CHECK(posix_spawn_file_actions_addclose(&actions, 40) == 0);
    CHECK(posix_spawn_file_actions_addchdir(&actions, "/tmp") == 0);
    CHECK(posix_spawn_file_actions_addopen(&actions, 43, "m41b-open-action",
                                          O_CREAT | O_EXCL | O_WRONLY, 0600) == 0);

    char *saved_path = getenv("PATH") ? strdup(getenv("PATH")) : NULL;
    CHECK(setenv("PATH", "/missing:/tests", 1) == 0);
    char *args[] = {"mlibc_posix_probe", "child", NULL};
    char *environment[] = {"M41B_CHILD=fresh environment", NULL};
    pid_t pid = -1;
    CHECK(posix_spawnp(&pid, args[0], &actions, NULL, args, environment) == 0 && pid > 0);
    CHECK(posix_spawn_file_actions_destroy(&actions) == 0);
    CHECK(saved_path ? setenv("PATH", saved_path, 1) == 0 : unsetenv("PATH") == 0);
    free(saved_path);

    CHECK(close(input[0]) == 0 && close(output[1]) == 0);
    char response[8];
    CHECK(read(output[0], response, sizeof(response)) == 6 && memcmp(response, "child\n", 6) == 0);
    // The child is blocked on stdin. Closing its stdout must deliver EOF now.
    CHECK(read(output[0], response, sizeof(response)) == 0);
    int status = -1;
    CHECK(waitpid(pid, &status, WNOHANG) == 0 && status == -1);
    CHECK(lseek(file, 0, SEEK_CUR) == 2);
    CHECK(write(input[1], "x", 1) == 1 && close(input[1]) == 0);
    CHECK(waitpid(-1, &status, 0) == pid && WIFEXITED(status) && WEXITSTATUS(status) == 9);
    CHECK(waitpid(pid, &status, 0) == -1 && errno == ECHILD);
    CHECK(close(output[0]) == 0 && close(file) == 0 && close(40) == 0 && close(41) == 0);
    file = open("/tmp/m41b-open-action", O_RDONLY);
    CHECK(file >= 0 && read(file, response, sizeof(response)) == 6 && memcmp(response, "action", 6) == 0);
    CHECK(close(file) == 0);

    pid = -1;
    CHECK(posix_spawn(&pid, "/missing-gultall-program", NULL, NULL, args, environment) == ENOENT);
    CHECK(pid == -1);
    status = system("exit 7");
    CHECK(WIFEXITED(status) && WEXITSTATUS(status) == 7);

    FILE *reader = popen("echo spawned", "re");
    CHECK(reader && fcntl(fileno(reader), F_GETFD) == FD_CLOEXEC);
    char line[32];
    CHECK(fgets(line, sizeof(line), reader) && strcmp(line, "spawned\n") == 0);
    CHECK(pclose(reader) == 0);

    FILE *writer = popen("cat >/tmp/m41b-popen", "w");
    CHECK(writer && fcntl(fileno(writer), F_GETFD) == 0);
    CHECK(fputs("popen input\n", writer) >= 0 && pclose(writer) == 0);
    file = open("/tmp/m41b-popen", O_RDONLY);
    CHECK(file >= 0 && read(file, line, sizeof(line)) == 12 && memcmp(line, "popen input\n", 12) == 0);
    CHECK(close(file) == 0);
    CHECK(fork() == -1 && errno == ENOSYS);
    CHECK(socket(AF_UNIX, SOCK_STREAM, 0) == -1 && errno == ENOSYS);
}

static void stdio_and_alloc_regressions(void) {
    // R41A-RET-01: SEEK_CUR after ungetc preserves logical stream position.
    FILE *f = fopen("/tmp/m41b-ungetc", "w+");
    CHECK(f != NULL);
    CHECK(fwrite("abcd", 1, 4, f) == 4 && fflush(f) == 0);
    CHECK(fseek(f, 0, SEEK_SET) == 0);
    CHECK(fgetc(f) == 'a' && fgetc(f) == 'b');
    CHECK(ungetc('b', f) == 'b');
    CHECK(ftell(f) == 1);
    CHECK(fseek(f, 0, SEEK_CUR) == 0);
    CHECK(ftell(f) == 1);
    CHECK(fgetc(f) == 'b' && fgetc(f) == 'c');
    CHECK(fclose(f) == 0);

    // R41B-08: buffered short read with pushback at EOF preserves pushed-back prefix.
    f = fopen("m41b-pushback-eof", "w+");
    CHECK(f != NULL);
    CHECK(fwrite("abc\n", 1, 4, f) == 4 && fclose(f) == 0);
    f = fopen("m41b-pushback-eof", "r");
    CHECK(f != NULL);
    CHECK(fseek(f, 3, SEEK_SET) == 0);
    CHECK(fgetc(f) == '\n' && !feof(f) && !ferror(f));
    CHECK(ungetc('\n', f) == '\n');
    unsigned char short_buf[4] = {0xaa, 0xbb, 0xcc, 0xdd};
    CHECK(fread(short_buf, 1, 2, f) == 1);
    CHECK(short_buf[0] == '\n' && short_buf[1] == 0xbb);
    CHECK(feof(f) != 0 && ferror(f) == 0);
    CHECK(ungetc('Z', f) == 'Z' && !feof(f));
    CHECK(ungetc('Y', f) == 'Y');
    memset(short_buf, 0xee, sizeof(short_buf));
    CHECK(fread(short_buf, 1, 4, f) == 2);
    CHECK(short_buf[0] == 'Y' && short_buf[1] == 'Z' && short_buf[2] == 0xee);
    CHECK(feof(f) != 0 && ferror(f) == 0);

    // R41B-11: binary pushback at EOF returns unsigned byte values (including 128..255).
    static const int binary_bytes[] = {0, 65, 127, 128, 254, 255};
    for (size_t i = 0; i < sizeof(binary_bytes) / sizeof(binary_bytes[0]); ++i) {
        int value = binary_bytes[i];
        int pushed = ungetc(value, f);
        CHECK(pushed == value && pushed != EOF && !feof(f));
        memset(short_buf, 0xdd, sizeof(short_buf));
        CHECK(fread(short_buf, 1, 2, f) == 1);
        CHECK(short_buf[0] == (unsigned char)value && short_buf[1] == 0xdd);
        CHECK(feof(f) != 0 && ferror(f) == 0);
    }
    CHECK(ungetc(EOF, f) == EOF && feof(f) != 0);
    for (int b = 248; b <= 255; ++b) {
        CHECK(ungetc(b, f) == b && !feof(f));
    }
    CHECK(ungetc(0xfe, f) == EOF);
    unsigned char drain[10];
    memset(drain, 0xaa, sizeof(drain));
    CHECK(fread(drain, 1, 10, f) == 8);
    for (int i = 0; i < 8; ++i)
        CHECK(drain[i] == (unsigned char)(255 - i));
    CHECK(drain[8] == 0xaa && feof(f) != 0 && ferror(f) == 0);
    CHECK(fclose(f) == 0);

    // R41A-RET-02: fflush(NULL) and fflush(stream) report EOF and EPIPE on broken pipe.
    int pfd[2];
    CHECK(pipe(pfd) == 0 && close(pfd[0]) == 0);
    errno = 0;
    CHECK(write(pfd[1], "x", 1) == -1 && errno == EPIPE);
    FILE *pf = fdopen(pfd[1], "w");
    CHECK(pf != NULL);
    CHECK(setvbuf(pf, NULL, _IOFBF, 0) == 0);
    CHECK(fwrite("abcd", 1, 4, pf) == 4);
    errno = 0;
    CHECK(fflush(NULL) == EOF && errno == EPIPE && ferror(pf));
    errno = 0;
    CHECK(fflush(pf) == EOF && errno == EPIPE && ferror(pf));
    CHECK(fclose(pf) == EOF);

    // R41A-RET-03: aligned allocation for large (>= 64 KiB and >= 256 KiB) alignments.
    void *sentinel = (void *)0x1234;
    void *ptr = sentinel;
    CHECK(posix_memalign(&ptr, 3, 64) == EINVAL && ptr == sentinel);
    CHECK(posix_memalign(&ptr, 65536, SIZE_MAX) == ENOMEM && ptr == sentinel);
    CHECK(posix_memalign(&ptr, 65536, 65536) == 0 && ((uintptr_t)ptr & 65535u) == 0);
    memset(ptr, 0x5a, 65536);
    CHECK(((unsigned char *)ptr)[0] == 0x5a && ((unsigned char *)ptr)[65535] == 0x5a);
    free(ptr);

    ptr = NULL;
    CHECK(posix_memalign(&ptr, 262144, 262144) == 0 && ((uintptr_t)ptr & 262143u) == 0);
    ((unsigned char *)ptr)[0] = 0x11;
    ((unsigned char *)ptr)[262143] = 0x22;
    free(ptr);

    ptr = NULL;
    CHECK(posix_memalign(&ptr, 524288, 65536) == 0 && ((uintptr_t)ptr & 524287u) == 0);
    ((unsigned char *)ptr)[0] = 0x33;
    ((unsigned char *)ptr)[65535] = 0x44;
    void *grown = realloc(ptr, 131072);
    CHECK(grown != NULL && ((unsigned char *)grown)[0] == 0x33 && ((unsigned char *)grown)[65535] == 0x44);
    free(grown);

    volatile size_t zero_align = 0;
    errno = 0;
    CHECK(aligned_alloc(zero_align, 0) == NULL && errno == EINVAL);
    errno = 0;
    CHECK(aligned_alloc(64, 65) == NULL && errno == EINVAL);
    ptr = aligned_alloc(65536, 65536);
    CHECK(ptr != NULL && ((uintptr_t)ptr & 65535u) == 0);
    ((unsigned char *)ptr)[0] = 0x77;
    free(ptr);
}

struct flush_race_state {
    volatile int stop;
    int workers_done;
};

static void *fflush_null_worker(void *arg) {
    struct flush_race_state *state = arg;
    while (!__atomic_load_n(&state->stop, __ATOMIC_ACQUIRE)) {
        CHECK(fflush(NULL) == 0);
    }
    return NULL;
}

static void *stream_churn_worker(void *arg) {
    int id = *(int *)arg;
    char path[64];
    char payload[64];
    char verify[64];
    for (int iter = 0; iter < 10; ++iter) {
        snprintf(path, sizeof(path), "m41b-flush-race-%d-%d", id, iter % 4);
        int len = snprintf(payload, sizeof(payload), "worker=%d iter=%d\n", id, iter);
        CHECK(len > 0 && (size_t)len < sizeof(payload));
        FILE *f = fopen(path, "w");
        CHECK(f != NULL);
        CHECK(fwrite(payload, 1, (size_t)len, f) == (size_t)len);
        CHECK(fclose(f) == 0);

        FILE *r = fopen(path, "r");
        CHECK(r != NULL);
        memset(verify, 0, sizeof(verify));
        CHECK(fread(verify, 1, (size_t)len, r) == (size_t)len);
        CHECK(memcmp(verify, payload, (size_t)len) == 0);
        CHECK(fclose(r) == 0);
    }
    char membuf[64];
    for (int iter = 0; iter < 200; ++iter) {
        memset(membuf, 0, sizeof(membuf));
        FILE *mf = fmemopen(membuf, sizeof(membuf), "w+");
        CHECK(mf != NULL);
        int len = snprintf(payload, sizeof(payload), "mem=%d:%d", id, iter);
        CHECK(len > 0 && (size_t)len < sizeof(payload));
        CHECK(fwrite(payload, 1, (size_t)len, mf) == (size_t)len);
        CHECK(fclose(mf) == 0);
        CHECK(memcmp(membuf, payload, (size_t)len) == 0);
    }
    return NULL;
}

static void *dprintf_race_worker(void *arg) {
    (void)arg;
    int fd = open("m41b-dprintf-race", O_CREAT | O_TRUNC | O_RDWR, 0600);
    CHECK(fd >= 0);
    for (int i = 0; i < 20; ++i) {
        int written = dprintf(fd, "dp-%04d-%04x\n", i, i * 17);
        CHECK(written == 13);
    }
    CHECK(close(fd) == 0);

    int pfd[2];
    CHECK(pipe(pfd) == 0);
    for (int i = 0; i < 200; ++i) {
        int written = dprintf(pfd[1], "pp-%04d-%04x\n", i, i * 19);
        CHECK(written == 13);
    }
    CHECK(close(pfd[1]) == 0);
    char expected[16];
    char actual[16];
    for (int i = 0; i < 200; ++i) {
        int elen = snprintf(expected, sizeof(expected), "pp-%04d-%04x\n", i, i * 19);
        CHECK(elen == 13);
        size_t have = 0;
        while (have < (size_t)elen) {
            ssize_t got = read(pfd[0], actual + have, (size_t)elen - have);
            CHECK(got > 0);
            have += (size_t)got;
        }
        CHECK(memcmp(actual, expected, (size_t)elen) == 0);
    }
    CHECK(read(pfd[0], actual, 1) == 0);
    CHECK(close(pfd[0]) == 0);
    return NULL;
}

static void concurrent_fflush_and_close_check(void) {
    // R41B-09: concurrent fflush(NULL) against stream creation, buffered writes,
    // fclose, and temporary dprintf streams on regular and pipe descriptors.
    struct flush_race_state state = {0, 0};
    pthread_t flushers[2];
    pthread_t workers[2];
    pthread_t dprintf_thread;
    int ids[2] = {0, 1};
    for (int i = 0; i < 2; ++i)
        CHECK(pthread_create(&flushers[i], NULL, fflush_null_worker, &state) == 0);
    for (int i = 0; i < 2; ++i)
        CHECK(pthread_create(&workers[i], NULL, stream_churn_worker, &ids[i]) == 0);
    CHECK(pthread_create(&dprintf_thread, NULL, dprintf_race_worker, NULL) == 0);
    for (int i = 0; i < 2; ++i)
        CHECK(pthread_join(workers[i], NULL) == 0);
    CHECK(pthread_join(dprintf_thread, NULL) == 0);
    __atomic_store_n(&state.stop, 1, __ATOMIC_RELEASE);
    for (int i = 0; i < 2; ++i)
        CHECK(pthread_join(flushers[i], NULL) == 0);

    // Verify every dprintf line was delivered once in order and no bytes were duplicated.
    int verify_fd = open("m41b-dprintf-race", O_RDONLY);
    CHECK(verify_fd >= 0);
    errno = 0;
    CHECK(dprintf(verify_fd, "readonly") == -1 && errno == EBADF);
    char expected[16];
    char actual[16];
    for (int i = 0; i < 20; ++i) {
        int elen = snprintf(expected, sizeof(expected), "dp-%04d-%04x\n", i, i * 17);
        CHECK(elen == 13);
        ssize_t got = read(verify_fd, actual, (size_t)elen);
        CHECK(got == elen && memcmp(actual, expected, (size_t)elen) == 0);
    }
    CHECK(read(verify_fd, actual, 1) == 0);
    CHECK(close(verify_fd) == 0);
}

static void attenuated_metadata_check(void) {
    // R41B-02 / R41B-07: native READ/WRITE handle without FS_METADATA enforces EACCES on
    // direct SEEK_END, fs_stat, fs_set_times, and captured-stream fstat/SEEK_END/futimens.
    int owned_fd = open("m41b-attenuated-owned", O_CREAT | O_TRUNC | O_RDWR, 0600);
    CHECK(owned_fd >= 0 && write(owned_fd, "ok", 2) == 2 && close(owned_fd) == 0);
    const char *path = "m41b-attenuated-owned";
    gultall_fs_open_desc open_req = {
        sizeof(open_req), 1, GULTALL_FS_HOSTED_CURSOR | GULTALL_FS_REGULAR,
        (uintptr_t)path, strlen(path), GULTALL_FS_READ | GULTALL_FS_WRITE,
    };
    int64_t ro_handle = gultall_fs_open((uintptr_t)&open_req);
    CHECK(ro_handle > 0);
    CHECK(gultall_hosted_seek(ro_handle, 0, 2) == -EACCES);
    CHECK(gultall_hosted_seek(ro_handle, 0, 1) == 0);
    gultall_fs_metadata_v5 meta;
    gultall_fs_metadata_desc stat_req = {sizeof(stat_req), 5, 0, (uint64_t)ro_handle, (uintptr_t)&meta};
    CHECK(gultall_fs_stat((uintptr_t)&stat_req) == -EACCES);
    gultall_fs_set_times_desc time_req = {
        sizeof(time_req), 1, GULTALL_FS_TIMES_HANDLE, (uint64_t)ro_handle, 0, 0,
        1700000000, 123, 1700000100, 456,
    };
    CHECK(gultall_fs_set_times(&time_req) == -EACCES);

    const char *prog = "/tests/mlibc_posix_probe";
    const char *arg1 = "attenuated-stdin";
    gultall_arg args[2] = {
        {(uintptr_t)prog, strlen(prog)},
        {(uintptr_t)arg1, strlen(arg1)},
    };
    gultall_spawn_streams_desc spawn = {0};
    spawn.base.base.size = sizeof(spawn);
    spawn.base.base.version = 4;
    spawn.base.base.path = (uintptr_t)prog;
    spawn.base.base.path_bytes = strlen(prog);
    spawn.base.base.arguments = (uintptr_t)args;
    spawn.base.base.argument_count = 2;
    spawn.stdin_handle = (uint64_t)ro_handle;
    spawn.stdout_handle = GULTALL_STREAM_INHERIT_IF_AVAILABLE;
    spawn.stderr_handle = GULTALL_STREAM_INHERIT_IF_AVAILABLE;
    int64_t completion = gultall_process_spawn((uintptr_t)&spawn);
    CHECK(completion > 0);
    uint64_t wait_handle = (uint64_t)completion;
    gultall_wait_result done;
    gultall_wait_desc wait_req = {sizeof(wait_req), 1, 0, (uintptr_t)&wait_handle, 1, 0, (uintptr_t)&done, 0};
    CHECK(gultall_process_wait((uintptr_t)&wait_req) == 0);
    CHECK(done.kind == 1 && done.status == 0);
    CHECK(gultall_handle_close(completion) == 0);
    CHECK(gultall_handle_close(ro_handle) == 0);
}

static int check_redirect_times(const char *path) {
    // R41B-07: explicit timestamp updates succeed on direct, captured stdout, and dup handles.
    struct stat path_st, out_st, after;
    CHECK(stat(path, &path_st) == 0 && S_ISREG(path_st.st_mode));
    CHECK(fstat(STDOUT_FILENO, &out_st) == 0 && S_ISREG(out_st.st_mode));
    CHECK(out_st.st_dev == path_st.st_dev && out_st.st_ino == path_st.st_ino);

    int direct = open(path, O_RDWR);
    CHECK(direct >= 0);
    const struct timespec t1[2] = {{1700001111, 111111}, {1700002222, 222222}};
    CHECK(futimens(direct, t1) == 0);
    CHECK(stat(path, &after) == 0);
    CHECK(after.st_atim.tv_sec == t1[0].tv_sec && after.st_atim.tv_nsec == t1[0].tv_nsec);
    CHECK(after.st_mtim.tv_sec == t1[1].tv_sec && after.st_mtim.tv_nsec == t1[1].tv_nsec);
    CHECK(close(direct) == 0);

    const struct timespec t2[2] = {{1700003333, 333333}, {1700004444, 444444}};
    CHECK(futimens(STDOUT_FILENO, t2) == 0);
    CHECK(stat(path, &after) == 0);
    CHECK(after.st_atim.tv_sec == t2[0].tv_sec && after.st_atim.tv_nsec == t2[0].tv_nsec);
    CHECK(after.st_mtim.tv_sec == t2[1].tv_sec && after.st_mtim.tv_nsec == t2[1].tv_nsec);

    int copy = dup(STDOUT_FILENO);
    CHECK(copy >= 0);
    const struct timespec t3[2] = {{1700005555, 555555}, {1700006666, 666666}};
    CHECK(futimens(copy, t3) == 0);
    CHECK(stat(path, &after) == 0);
    CHECK(after.st_atim.tv_sec == t3[0].tv_sec && after.st_atim.tv_nsec == t3[0].tv_nsec);
    CHECK(after.st_mtim.tv_sec == t3[1].tv_sec && after.st_mtim.tv_nsec == t3[1].tv_nsec);
    CHECK(close(copy) == 0);

    int pfd[2];
    CHECK(pipe(pfd) == 0);
    errno = 0;
    CHECK(futimens(pfd[0], t3) == -1 && errno == EOPNOTSUPP);
    errno = 0;
    CHECK(futimens(pfd[1], t3) == -1 && errno == EOPNOTSUPP);
    CHECK(close(pfd[0]) == 0 && close(pfd[1]) == 0);
    return 0;
}

static int check_redirect_stat(const char *path) {
    struct stat path_st, stdin_st, dup_st;
    CHECK(stat(path, &path_st) == 0 && S_ISREG(path_st.st_mode) && path_st.st_size > 0);
    CHECK(fstat(STDIN_FILENO, &stdin_st) == 0);
    CHECK(S_ISREG(stdin_st.st_mode));
    CHECK(stdin_st.st_dev == path_st.st_dev && stdin_st.st_ino == path_st.st_ino);
    CHECK(stdin_st.st_size == path_st.st_size && stdin_st.st_mode == path_st.st_mode);
    CHECK(lseek(STDIN_FILENO, 0, SEEK_END) == path_st.st_size);
    CHECK(lseek(STDIN_FILENO, 0, SEEK_SET) == 0);
    int copy = dup(STDIN_FILENO);
    CHECK(copy >= 0 && fstat(copy, &dup_st) == 0);
    CHECK(dup_st.st_dev == path_st.st_dev && dup_st.st_ino == path_st.st_ino);
    CHECK(dup_st.st_size == path_st.st_size);
    CHECK(lseek(copy, 0, SEEK_END) == path_st.st_size);
    CHECK(close(copy) == 0);
    puts("M41B REDIRECT STAT PASS");
    return 0;
}

static uint64_t find_hosted_startup_stream(int target_fd) {
    int64_t count = gultall_hosted_startup_fds(NULL, 0);
    CHECK(count > 0 && count <= 64);
    gultall_startup_fd records[64];
    CHECK(gultall_hosted_startup_fds(records, (uint64_t)count) == count);
    for (int64_t i = 0; i < count; ++i) {
        if (records[i].fd == (uint64_t)target_fd) {
            CHECK(records[i].kind == GULTALL_HOSTED_STREAM);
            return records[i].child_handle;
        }
    }
    CHECK(!"missing hosted startup stream record");
    return 0;
}

static int spawn_probe_mode(const char *mode) {
    char *const argv[] = {"/tests/mlibc_posix_probe", (char *)mode, NULL};
    pid_t pid = -1;
    CHECK(posix_spawn(&pid, "/tests/mlibc_posix_probe", NULL, NULL, argv, environ) == 0);
    int status = 0;
    CHECK(waitpid(pid, &status, 0) == pid && WIFEXITED(status) && WEXITSTATUS(status) == 0);
    return 0;
}

static int check_raw_attenuated_times(void) {
    // R41B-10: attenuated regular-file HOSTED_STREAM still reports -EACCES on raw calls 31 and 66.
    uint64_t handle = find_hosted_startup_stream(STDIN_FILENO);
    CHECK(gultall_hosted_stream_kind(handle) == 1);
    gultall_fs_set_times_desc omit_req = {
        sizeof(omit_req), 1, GULTALL_FS_TIMES_HANDLE, handle, 0, 0,
        0, GULTALL_FS_TIME_OMIT, 0, GULTALL_FS_TIME_OMIT,
    };
    CHECK(gultall_fs_set_times(&omit_req) == -EACCES);
    gultall_fs_metadata_v5 meta;
    gultall_fs_metadata_desc stat_req = {sizeof(stat_req), 5, 0, handle, (uintptr_t)&meta};
    CHECK(gultall_fs_stat((uintptr_t)&stat_req) == -EACCES);
    return 0;
}

static int check_attenuated_stdin(void) {
    char c = 0;
    CHECK(read(STDIN_FILENO, &c, 1) == 1);
    CHECK(lseek(STDIN_FILENO, 0, SEEK_CUR) == 1);
    struct stat st;
    const struct timespec ts[2] = {{1700007777, 777}, {1700008888, 888}};
    errno = 0;
    CHECK(fstat(STDIN_FILENO, &st) == -1 && errno == EACCES);
    errno = 0;
    CHECK(lseek(STDIN_FILENO, 0, SEEK_END) == -1 && errno == EACCES);
    errno = 0;
    CHECK(futimens(STDIN_FILENO, ts) == -1 && errno == EACCES);
    int copy = dup(STDIN_FILENO);
    CHECK(copy >= 0);
    errno = 0;
    CHECK(fstat(copy, &st) == -1 && errno == EACCES);
    errno = 0;
    CHECK(lseek(copy, 0, SEEK_END) == -1 && errno == EACCES);
    errno = 0;
    CHECK(futimens(copy, ts) == -1 && errno == EACCES);
    CHECK(close(copy) == 0);
    return spawn_probe_mode("raw-attenuated-times");
}

static int check_raw_pipe_times(void) {
    // R41B-10: captured pipe HOSTED_STREAM reports -EOPNOTSUPP (not -EACCES) on raw calls 66 and 31.
    uint64_t handle = find_hosted_startup_stream(STDIN_FILENO);
    CHECK(gultall_hosted_stream_kind(handle) == 2);
    gultall_fs_set_times_desc omit_req = {
        sizeof(omit_req), 1, GULTALL_FS_TIMES_HANDLE, handle, 0, 0,
        0, GULTALL_FS_TIME_OMIT, 0, GULTALL_FS_TIME_OMIT,
    };
    CHECK(gultall_fs_set_times(&omit_req) == -EOPNOTSUPP);
    gultall_fs_set_times_desc explicit_req = {
        sizeof(explicit_req), 1, GULTALL_FS_TIMES_HANDLE, handle, 0, 0,
        1700000000, 123, 1700000100, 456,
    };
    CHECK(gultall_fs_set_times(&explicit_req) == -EOPNOTSUPP);
    gultall_fs_metadata_v5 meta;
    gultall_fs_metadata_desc stat_req = {sizeof(stat_req), 5, 0, handle, (uintptr_t)&meta};
    CHECK(gultall_fs_stat((uintptr_t)&stat_req) == -EOPNOTSUPP);

    const struct timespec omit_ts[2] = {{0, UTIME_OMIT}, {0, UTIME_OMIT}};
    errno = 0;
    CHECK(futimens(STDIN_FILENO, omit_ts) == -1 && errno == EOPNOTSUPP);
    return 0;
}

static int check_pipe_capture_relay(void) {
    struct stat st;
    CHECK(fstat(STDIN_FILENO, &st) == 0 && S_ISFIFO(st.st_mode));
    const struct timespec omit_ts[2] = {{0, UTIME_OMIT}, {0, UTIME_OMIT}};
    errno = 0;
    CHECK(futimens(STDIN_FILENO, omit_ts) == -1 && errno == EOPNOTSUPP);
    return spawn_probe_mode("raw-pipe-times");
}

static void captured_pipe_times_check(void) {
    // R41B-10: spawn with a native pipe on stdin so the child captures a pipe HOSTED_STREAM
    // handle, then relay it via posix_spawn to exercise raw calls 66 and 31 directly.
    gultall_pipe_ends pipe_ends = {0, 0};
    CHECK(gultall_pipe_create(&pipe_ends) == 0);
    const char *prog = "/tests/mlibc_posix_probe";
    const char *arg1 = "pipe-capture-relay";
    gultall_arg args[2] = {
        {(uintptr_t)prog, strlen(prog)},
        {(uintptr_t)arg1, strlen(arg1)},
    };
    gultall_spawn_streams_desc spawn = {0};
    spawn.base.base.size = sizeof(spawn);
    spawn.base.base.version = 4;
    spawn.base.base.path = (uintptr_t)prog;
    spawn.base.base.path_bytes = strlen(prog);
    spawn.base.base.arguments = (uintptr_t)args;
    spawn.base.base.argument_count = 2;
    spawn.stdin_handle = pipe_ends.read;
    spawn.stdout_handle = GULTALL_STREAM_INHERIT_IF_AVAILABLE;
    spawn.stderr_handle = GULTALL_STREAM_INHERIT_IF_AVAILABLE;
    int64_t completion = gultall_process_spawn((uintptr_t)&spawn);
    CHECK(completion > 0);
    uint64_t wait_handle = (uint64_t)completion;
    gultall_wait_result done;
    gultall_wait_desc wait_req = {sizeof(wait_req), 1, 0, (uintptr_t)&wait_handle, 1, 0, (uintptr_t)&done, 0};
    CHECK(gultall_process_wait((uintptr_t)&wait_req) == 0);
    CHECK(done.kind == 1 && done.status == 0);
    CHECK(gultall_handle_close(completion) == 0);
    CHECK(gultall_handle_close(pipe_ends.read) == 0);
    CHECK(gultall_handle_close(pipe_ends.write) == 0);
}

static void formatted_pipe_error_check(void) {
    // R41B-12: formatted output to a pipe with no readers reports -1 and EPIPE
    // on immediate (unbuffered, line-buffered, overflowed full-buffered) and final-flush paths.
    int pfd[2];
    CHECK(pipe(pfd) == 0);
    CHECK(close(pfd[0]) == 0);

    // 1. Unbuffered stream: immediate write failure in fprintf and fwrite.
    int dup1 = dup(pfd[1]);
    CHECK(dup1 >= 0);
    FILE *unbuf = fdopen(dup1, "w");
    CHECK(unbuf != NULL);
    CHECK(setvbuf(unbuf, NULL, _IONBF, 0) == 0);
    errno = 0;
    CHECK(fprintf(unbuf, "record %d", 27) < 0 && errno == EPIPE);
    CHECK(ferror(unbuf) != 0);
    errno = 0;
    CHECK(fwrite("abc", 1, 3, unbuf) == 0 && errno == EPIPE);
    CHECK(fclose(unbuf) == 0);

    // 2. Line-buffered stream: newline triggers immediate write failure.
    int dup2_fd = dup(pfd[1]);
    CHECK(dup2_fd >= 0);
    FILE *lbuf = fdopen(dup2_fd, "w");
    CHECK(lbuf != NULL);
    CHECK(setvbuf(lbuf, NULL, _IOLBF, 0) == 0);
    errno = 0;
    CHECK(fprintf(lbuf, "line %d\n", 1) < 0 && errno == EPIPE);
    CHECK(ferror(lbuf) != 0);
    errno = 0;
    CHECK(fclose(lbuf) == EOF && errno == EPIPE);

    // 3. Fully-buffered stream: small record fails on final flush; oversized fails mid-format.
    int dup3_fd = dup(pfd[1]);
    CHECK(dup3_fd >= 0);
    FILE *fbuf = fdopen(dup3_fd, "w");
    CHECK(fbuf != NULL);
    CHECK(setvbuf(fbuf, NULL, _IOFBF, 0) == 0);
    errno = 0;
    CHECK(fprintf(fbuf, "buffered %d", 42) == 11);
    errno = 0;
    CHECK(fflush(fbuf) == EOF && errno == EPIPE && ferror(fbuf) != 0);
    clearerr(fbuf);
    errno = 0;
    CHECK(fprintf(fbuf, "%5000s", "x") < 0 && errno == EPIPE && ferror(fbuf) != 0);
    errno = 0;
    CHECK(fclose(fbuf) == EOF && errno == EPIPE);

    // 4. dprintf: both final-flush failure and mid-format overflow failure report -1 / EPIPE.
    errno = 0;
    CHECK(dprintf(pfd[1], "record %d", 27) < 0 && errno == EPIPE);
    errno = 0;
    CHECK(dprintf(pfd[1], "%5000s", "x") < 0 && errno == EPIPE);

    // 5. R41B-16: wide formatted output and wide string output both report -1 / EPIPE
    // with ferror set on an unbuffered closed pipe, while succeeding on a live pipe.
    int dup4_fd = dup(pfd[1]);
    CHECK(dup4_fd >= 0);
    FILE *wfmt = fdopen(dup4_fd, "w");
    CHECK(wfmt != NULL);
    CHECK(setvbuf(wfmt, NULL, _IONBF, 0) == 0);
    errno = 0;
    CHECK(fwprintf(wfmt, L"wide %d", 16) < 0 && errno == EPIPE && ferror(wfmt) != 0);
    CHECK(fclose(wfmt) == 0);

    int dup5_fd = dup(pfd[1]);
    CHECK(dup5_fd >= 0);
    FILE *wstr = fdopen(dup5_fd, "w");
    CHECK(wstr != NULL);
    CHECK(setvbuf(wstr, NULL, _IONBF, 0) == 0);
    errno = 0;
    CHECK(fputws(L"lost-wide-string", wstr) < 0 && errno == EPIPE && ferror(wstr) != 0);
    CHECK(fclose(wstr) == 0);

    CHECK(close(pfd[1]) == 0);

    // Live pipe: fputws succeeds (non-negative, ferror clear) and delivers exact bytes.
    int live_pfd[2];
    CHECK(pipe(live_pfd) == 0);
    FILE *wlive = fdopen(live_pfd[1], "w");
    CHECK(wlive != NULL);
    CHECK(setvbuf(wlive, NULL, _IONBF, 0) == 0);
    CHECK(fputws(L"", wlive) >= 0 && ferror(wlive) == 0);
    CHECK(fputws(L"pine-wide-ok", wlive) >= 0 && ferror(wlive) == 0);
    CHECK(fclose(wlive) == 0);
    char wread[32] = {0};
    CHECK(read(live_pfd[0], wread, sizeof(wread)) == 12);
    CHECK(memcmp(wread, "pine-wide-ok", 12) == 0);
    CHECK(close(live_pfd[0]) == 0);

    // R41B-17: normal library-owned fmemopen and open_memstream open, write, read, and close.
    FILE *mf = fmemopen(NULL, 32, "w+");
    CHECK(mf != NULL);
    CHECK(fprintf(mf, "row-%d", 37) == 6);
    rewind(mf);
    char mread[16] = {0};
    CHECK(fread(mread, 1, sizeof(mread), mf) == 6);
    CHECK(memcmp(mread, "row-37", 6) == 0);
    CHECK(fclose(mf) == 0);

    FILE *mfa = fmemopen(NULL, 32, "a+");
    CHECK(mfa != NULL);
    CHECK(fwrite("ab", 1, 2, mfa) == 2);
    rewind(mfa);
    memset(mread, 0, sizeof(mread));
    CHECK(fread(mread, 1, sizeof(mread), mfa) == 2);
    CHECK(memcmp(mread, "ab", 2) == 0);
    CHECK(fclose(mfa) == 0);

    char *ms_buf = NULL;
    size_t ms_sz = 0;
    FILE *ms = open_memstream(&ms_buf, &ms_sz);
    CHECK(ms != NULL);
    CHECK(fprintf(ms, "grow-%d", 41) == 7);
    CHECK(fflush(ms) == 0);
    CHECK(ms_buf != NULL && ms_sz == 7 && memcmp(ms_buf, "grow-41", 8) == 0);
    CHECK(fclose(ms) == 0);
    free(ms_buf);

    // R41B-18: open_memstream publishes min(extent, pos) on flush and close
    // while retaining the underlying extent for later seeks.
    ms_buf = NULL;
    ms_sz = 999;
    ms = open_memstream(&ms_buf, &ms_sz);
    CHECK(ms != NULL);
    CHECK(fputs("spruce", ms) >= 0);
    CHECK(fflush(ms) == 0);
    CHECK(ms_buf != NULL && ms_sz == 6 && memcmp(ms_buf, "spruce", 7) == 0);
    CHECK(fseek(ms, -4, SEEK_END) == 0 && ftell(ms) == 2);
    CHECK(fputc('X', ms) == 'X');
    CHECK(fflush(ms) == 0);
    CHECK(ftell(ms) == 3 && ms_sz == 3 && memcmp(ms_buf, "spX", 4) == 0);
    CHECK(fseek(ms, 0, SEEK_END) == 0 && ftell(ms) == 6);
    CHECK(fflush(ms) == 0);
    CHECK(ms_sz == 6 && memcmp(ms_buf, "spXuce", 7) == 0);
    CHECK(fseek(ms, -3, SEEK_END) == 0 && ftell(ms) == 3);
    CHECK(fclose(ms) == 0);
    CHECK(ms_sz == 3 && memcmp(ms_buf, "spX", 4) == 0);
    free(ms_buf);

    // R41B-18 (seek past end): length stays at extent until a write fills the gap.
    ms_buf = NULL;
    ms_sz = 999;
    ms = open_memstream(&ms_buf, &ms_sz);
    CHECK(ms != NULL);
    CHECK(fputs("abc", ms) >= 0);
    CHECK(fseek(ms, 5, SEEK_SET) == 0 && ftell(ms) == 5);
    CHECK(fflush(ms) == 0);
    CHECK(ms_sz == 3 && memcmp(ms_buf, "abc", 4) == 0);
    CHECK(fputc('Z', ms) == 'Z');
    CHECK(fclose(ms) == 0);
    CHECK(ms_sz == 6 && memcmp(ms_buf, "abc\0\0Z", 7) == 0);
    free(ms_buf);

    // R41B-19: seeking before the start fails with EINVAL and preserves position.
    ms_buf = NULL;
    ms_sz = 999;
    ms = open_memstream(&ms_buf, &ms_sz);
    CHECK(ms != NULL);
    CHECK(fputs("abc", ms) >= 0);
    CHECK(fflush(ms) == 0 && ftell(ms) == 3);
    errno = 0;
    CHECK(fseek(ms, -4, SEEK_CUR) == -1 && errno == EINVAL);
    CHECK(ftell(ms) == 3);
    errno = 0;
    CHECK(fseek(ms, -4, SEEK_END) == -1 && errno == EINVAL);
    CHECK(ftell(ms) == 3);
    errno = 0;
    CHECK(fseek(ms, -1, SEEK_SET) == -1 && errno == EINVAL);
    CHECK(ftell(ms) == 3);
    errno = 0;
    CHECK(fseeko(ms, INT64_MAX, SEEK_CUR) == -1 && errno == EOVERFLOW);
    CHECK(ftello(ms) == 3);
    clearerr(ms);
    CHECK(fputc('d', ms) == 'd');
    CHECK(fclose(ms) == 0);
    CHECK(ms_sz == 4 && memcmp(ms_buf, "abcd", 5) == 0);
    free(ms_buf);

    // R41B-20: fflush(NULL) and fflush_unlocked(NULL) publish open_memstream
    // on initial write, before first write, and after interior edits/seeks.
    ms_buf = NULL;
    ms_sz = 999;
    ms = open_memstream(&ms_buf, &ms_sz);
    CHECK(ms != NULL);
    CHECK(fflush(NULL) == 0);
    CHECK(ms_buf != NULL && ms_sz == 0 && ms_buf[0] == '\0');
    CHECK(fwrite("willow", 1, 6, ms) == 6);
    CHECK(fflush(NULL) == 0);
    CHECK(ms_buf != NULL && ms_sz == 6 && memcmp(ms_buf, "willow", 7) == 0);
    CHECK(fseek(ms, -4, SEEK_END) == 0 && ftell(ms) == 2);
    CHECK(fputc('x', ms) == 'x');
    CHECK(fflush(NULL) == 0);
    CHECK(ftell(ms) == 3 && ms_sz == 3 && memcmp(ms_buf, "wix", 4) == 0);
    CHECK(fseek(ms, 0, SEEK_END) == 0 && ftell(ms) == 6);
    CHECK(fflush_unlocked(NULL) == 0);
    CHECK(ms_sz == 6 && memcmp(ms_buf, "wixlow", 7) == 0);
    CHECK(fseek(ms, 3, SEEK_SET) == 0 && ftell(ms) == 3);
    CHECK(fflush_unlocked(NULL) == 0);
    CHECK(ms_sz == 3 && memcmp(ms_buf, "wix", 4) == 0);
    CHECK(fclose(ms) == 0);
    CHECK(ms_sz == 3 && memcmp(ms_buf, "wix", 4) == 0);
    free(ms_buf);

    // R41B-20: first publication via fflush(NULL) without any prior flush.
    ms_buf = NULL;
    ms_sz = 999;
    ms = open_memstream(&ms_buf, &ms_sz);
    CHECK(ms != NULL);
    CHECK(fwrite("willow", 1, 6, ms) == 6);
    CHECK(fflush(NULL) == 0);
    CHECK(ms_buf != NULL && ms_sz == 6 && memcmp(ms_buf, "willow", 7) == 0);
    CHECK(fseek(ms, 2, SEEK_SET) == 0 && fputc('x', ms) == 'x');
    CHECK(fflush_unlocked(NULL) == 0);
    CHECK(ms_sz == 3 && memcmp(ms_buf, "wix", 4) == 0);
    CHECK(fclose(ms) == 0);
    CHECK(ms_sz == 3 && memcmp(ms_buf, "wix", 4) == 0);
    free(ms_buf);
}

struct orient_race_ctx {
    pthread_mutex_t mu;
    pthread_cond_t cv;
    int ready;
    int go;
    FILE *stream;
};

struct orient_worker_arg {
    struct orient_race_ctx *ctx;
    int id;
    int read_count;
};

static void *orient_fprintf_worker(void *raw) {
    struct orient_worker_arg *arg = raw;
    struct orient_race_ctx *ctx = arg->ctx;
    CHECK(pthread_mutex_lock(&ctx->mu) == 0);
    ctx->ready++;
    if (ctx->ready == 4)
        CHECK(pthread_cond_broadcast(&ctx->cv) == 0);
    while (!ctx->go)
        CHECK(pthread_cond_wait(&ctx->cv, &ctx->mu) == 0);
    CHECK(pthread_mutex_unlock(&ctx->mu) == 0);

    for (int i = 0; i < 8; ++i) {
        CHECK(fprintf(ctx->stream, "t%d:%02d\n", arg->id, i) == 6);
    }
    return NULL;
}

static void *orient_fgetc_worker(void *raw) {
    struct orient_worker_arg *arg = raw;
    struct orient_race_ctx *ctx = arg->ctx;
    CHECK(pthread_mutex_lock(&ctx->mu) == 0);
    ctx->ready++;
    if (ctx->ready == 4)
        CHECK(pthread_cond_broadcast(&ctx->cv) == 0);
    while (!ctx->go)
        CHECK(pthread_cond_wait(&ctx->cv, &ctx->mu) == 0);
    CHECK(pthread_mutex_unlock(&ctx->mu) == 0);

    int n = 0;
    while (fgetc(ctx->stream) != EOF)
        n++;
    arg->read_count = n;
    return NULL;
}

static void concurrent_first_orientation_check(void) {
    // R41B-13: concurrent first fprintf and fgetc on newly opened streams synchronize orientation.
    for (int round = 0; round < 8; ++round) {
        FILE *f = fopen("m41b-orient.txt", "w+");
        CHECK(f != NULL);
        struct orient_race_ctx ctx = {
            .mu = PTHREAD_MUTEX_INITIALIZER,
            .cv = PTHREAD_COND_INITIALIZER,
            .ready = 0,
            .go = 0,
            .stream = f,
        };
        pthread_t threads[4];
        struct orient_worker_arg args[4];
        for (int i = 0; i < 4; ++i) {
            args[i].ctx = &ctx;
            args[i].id = i;
            args[i].read_count = 0;
            CHECK(pthread_create(&threads[i], NULL, orient_fprintf_worker, &args[i]) == 0);
        }
        CHECK(pthread_mutex_lock(&ctx.mu) == 0);
        while (ctx.ready < 4)
            CHECK(pthread_cond_wait(&ctx.cv, &ctx.mu) == 0);
        ctx.go = 1;
        CHECK(pthread_cond_broadcast(&ctx.cv) == 0);
        CHECK(pthread_mutex_unlock(&ctx.mu) == 0);
        for (int i = 0; i < 4; ++i)
            CHECK(pthread_join(threads[i], NULL) == 0);

        CHECK(fwide(f, 0) < 0);
        CHECK(ferror(f) == 0);
        CHECK(fflush(f) == 0);
        CHECK(fseek(f, 0, SEEK_END) == 0);
        CHECK(ftell(f) == 4 * 8 * 6);
        CHECK(fclose(f) == 0);
        CHECK(pthread_cond_destroy(&ctx.cv) == 0);
        CHECK(pthread_mutex_destroy(&ctx.mu) == 0);

        // Concurrent first fgetc on a fresh readable stream.
        FILE *rf = fopen("m41b-orient.txt", "r");
        CHECK(rf != NULL);
        struct orient_race_ctx rctx = {
            .mu = PTHREAD_MUTEX_INITIALIZER,
            .cv = PTHREAD_COND_INITIALIZER,
            .ready = 0,
            .go = 0,
            .stream = rf,
        };
        for (int i = 0; i < 4; ++i) {
            args[i].ctx = &rctx;
            args[i].id = i;
            args[i].read_count = 0;
            CHECK(pthread_create(&threads[i], NULL, orient_fgetc_worker, &args[i]) == 0);
        }
        CHECK(pthread_mutex_lock(&rctx.mu) == 0);
        while (rctx.ready < 4)
            CHECK(pthread_cond_wait(&rctx.cv, &rctx.mu) == 0);
        rctx.go = 1;
        CHECK(pthread_cond_broadcast(&rctx.cv) == 0);
        CHECK(pthread_mutex_unlock(&rctx.mu) == 0);
        int total_read = 0;
        for (int i = 0; i < 4; ++i) {
            CHECK(pthread_join(threads[i], NULL) == 0);
            total_read += args[i].read_count;
        }
        CHECK(total_read == 4 * 8 * 6);
        CHECK(fwide(rf, 0) < 0);
        CHECK(ferror(rf) == 0);
        CHECK(fclose(rf) == 0);
        CHECK(pthread_cond_destroy(&rctx.cv) == 0);
        CHECK(pthread_mutex_destroy(&rctx.mu) == 0);
    }
}

struct exit_race_ctx {
    int started;
};

static void *exit_stream_open_worker(void *raw) {
    struct exit_race_ctx *ctx = raw;
    char membuf[32];
    __atomic_fetch_add(&ctx->started, 1, __ATOMIC_RELEASE);
    for (int i = 0; i < 2000; ++i) {
        FILE *mf = fmemopen(membuf, sizeof(membuf), "w+");
        if (mf) {
            (void)fwrite("ok", 1, 2, mf);
            (void)fclose(mf);
        }
        FILE *ff = fopen("/etc/version.jsonc", "r");
        if (ff) {
            (void)fclose(ff);
        }
    }
    return NULL;
}

static int check_exit_stream_race(void) {
    // R41B-15: exit() -> flush_all_files() while workers actively construct and close public streams.
    struct exit_race_ctx ctx = {0};
    pthread_t workers[2];
    for (int i = 0; i < 2; ++i)
        CHECK(pthread_create(&workers[i], NULL, exit_stream_open_worker, &ctx) == 0);
    while (__atomic_load_n(&ctx.started, __ATOMIC_ACQUIRE) < 2) {
        struct timespec ts = {0, 200000};
        nanosleep(&ts, NULL);
    }
    struct timespec pause = {0, 2000000};
    nanosleep(&pause, NULL);
    exit(0);
}

static void concurrent_exit_stream_race_check(void) {
    for (int i = 0; i < 4; ++i)
        CHECK(spawn_probe_mode("exit-stream-race") == 0);
}

static ssize_t failed_cookie_read(void *cookie, char *buffer, size_t length) {
    (void)cookie;
    (void)buffer;
    (void)length;
    errno = EACCES;
    return -1;
}

static ssize_t failed_cookie_write(void *cookie, const char *buffer, size_t length) {
    (void)cookie;
    (void)buffer;
    (void)length;
    errno = EACCES;
    return -1;
}

static void check_cookie_errors(void) {
    char data[2] = {0};
    FILE *input = fopencookie(NULL, "r", (cookie_io_functions_t){.read = failed_cookie_read});
    CHECK(input);
    CHECK(fread(data, 1, sizeof data, input) == 0);
    CHECK(ferror(input) && errno == EACCES && !data[0] && !data[1]);
    CHECK(fclose(input) == 0);

    FILE *output = fopencookie(NULL, "w", (cookie_io_functions_t){.write = failed_cookie_write});
    CHECK(output);
    CHECK(fwrite(data, 1, sizeof data, output) == 0);
    CHECK(ferror(output) && errno == EACCES);
    CHECK(fclose(output) == 0);

    int64_t binding = gultall_hosted_capture_stream(1);
    if (binding >= 0) {
        CHECK(gultall_hosted_console_input(binding) == -EACCES);
        CHECK(gultall_handle_close(binding) == 0);
    }
    CHECK(gultall_hosted_console_input(0) == -EBADF);
}

static int check_effective_identity(void) {
    check_cookie_errors();
    int64_t bytes = gultall_self_identity(NULL, 0);
    CHECK(bytes >= (int64_t)sizeof(gultall_identity_header));
    unsigned char *buffer = malloc((size_t)bytes);
    CHECK(buffer);
    memset(buffer, 0xa5, (size_t)bytes);
    CHECK(gultall_self_identity(buffer, (size_t)bytes - 1) == -ERANGE);
    for (int64_t i = 0; i < bytes; ++i)
        CHECK(buffer[i] == 0xa5);
    CHECK(gultall_self_identity((void *)1, (size_t)bytes) == -EFAULT);
    CHECK(gultall_self_identity(buffer, (size_t)bytes) == bytes);
    const gultall_identity_header *identity = (const void *)buffer;
    gultall_login_desc account = {
        .size = sizeof account, .version = 1, .operation = GULTALL_LOGIN_SELF_ACCOUNT,
    };
    CHECK(identity->account == gultall_login_control(&account));
    CHECK(identity->name_bytes <= sizeof identity->name && identity->name_bytes > 0);
    const size_t header_bytes = sizeof *identity;
    CHECK(((size_t)bytes - header_bytes) % 16 == 0);
    for (size_t i = header_bytes + 16; i < (size_t)bytes; i += 16)
        CHECK(memcmp(buffer + i - 16, buffer + i, 16) < 0);
    free(buffer);
    puts("M41C EFFECTIVE IDENTITY PASS");
    return 0;
}

static int check_create_through_link(void) {
    const char *link = "links/open-link";
    const char *target = "links/open-target";
    CHECK(symlink("open-target", link) == 0);
    CHECK(open(link, O_WRONLY | O_CREAT | O_EXCL, 0666) == -1 && errno == EEXIST);
    CHECK(open(target, O_RDONLY) == -1 && errno == ENOENT);

    gultall_fs_open_desc invalid = {
        sizeof(invalid), 1, GULTALL_FS_CREATE_OR_OPEN | GULTALL_FS_CREATE,
        (uintptr_t)target, strlen(target), GULTALL_FS_WRITE,
    };
    CHECK(gultall_fs_open((uintptr_t)&invalid) == -EINVAL);
    CHECK(open(target, O_RDONLY) == -1 && errno == ENOENT);
    CHECK(symlink("open-target/", "links/open-trailing") == 0);
    CHECK(open("links/open-trailing", O_WRONLY | O_CREAT, 0666) == -1 && errno == ENOENT);
    CHECK(open(target, O_RDONLY) == -1 && errno == ENOENT);
    CHECK(symlink("open-missing", "links/open-intermediate") == 0);
    CHECK(open("links/open-intermediate/child", O_WRONLY | O_CREAT, 0666) == -1 &&
          errno == ENOENT);
    CHECK(open("links/open-missing", O_RDONLY) == -1 && errno == ENOENT);

    // The file action resolves relative paths in the retained child cwd.
    posix_spawn_file_actions_t actions;
    CHECK(posix_spawn_file_actions_init(&actions) == 0);
    CHECK(posix_spawn_file_actions_addchdir(&actions, "links") == 0);
    CHECK(posix_spawn_file_actions_addopen(&actions, STDOUT_FILENO, "open-link",
                                          O_WRONLY | O_CREAT | O_TRUNC, 0666) == 0);
    char *args[] = {"mlibc_posix_probe", "create-through-link-child", NULL};
    char *environment[] = {NULL};
    pid_t child;
    CHECK(posix_spawn(&child, "/tests/mlibc_posix_probe", &actions, NULL, args, environment) == 0);
    CHECK(posix_spawn_file_actions_destroy(&actions) == 0);
    int status;
    CHECK(waitpid(child, &status, 0) == child && WIFEXITED(status) && WEXITSTATUS(status) == 0);
    char buffer[16];
    int fd = open(target, O_RDONLY);
    CHECK(fd >= 0 && read(fd, buffer, sizeof(buffer)) == 6 && memcmp(buffer, "spawn\n", 6) == 0);
    CHECK(close(fd) == 0);
    CHECK(readlink(link, buffer, sizeof(buffer)) == 11 && memcmp(buffer, "open-target", 11) == 0);
    puts("M41C CREATE THROUGH LINK PASS");
    return 0;
}

static void handle_acl_check(void) {
    // R41D-04: Call 55 GULTALL_ACL_HANDLE binds inspect/edit to opened inode identity.
    static const unsigned char private_policy[4] = {1 | 2 | 8, 0, 0, 0};
    static const unsigned char world_policy[4] = {1 | 2 | 8, 1 | 8, 0, 0};
    static const unsigned char owner_r_policy[4] = {1, 0, 0, 0};
    const char *orig_path = "acl-handle-orig";
    const char *moved_path = "acl-handle-moved";
    const char *other_path = "acl-handle-other";

    gultall_fs_open_acl_desc create_orig = {
        {sizeof(create_orig), 3, GULTALL_FS_CREATE, (uintptr_t)orig_path, strlen(orig_path),
         GULTALL_FS_READ | GULTALL_FS_METADATA},
        0, (uintptr_t)private_policy, sizeof(private_policy),
    };
    int64_t orig_h = gultall_fs_open_acl(&create_orig);
    CHECK(orig_h >= 0);

    gultall_fs_open_acl_desc create_other = {
        {sizeof(create_other), 3, GULTALL_FS_CREATE, (uintptr_t)other_path, strlen(other_path),
         GULTALL_FS_WRITE},
        0, (uintptr_t)world_policy, sizeof(world_policy),
    };
    int64_t other_h = gultall_fs_open_acl(&create_other);
    CHECK(other_h >= 0);
    CHECK(gultall_handle_close(other_h) == 0);

    unsigned char buf[64];
    gultall_fs_acl_desc req = {
        sizeof(req), 1, GULTALL_ACL_NOFOLLOW | GULTALL_ACL_HANDLE, GULTALL_ACL_INSPECT,
        (uint64_t)orig_h, 0, (uintptr_t)buf, sizeof(buf),
    };
    CHECK(gultall_fs_acl(&req) == -EINVAL);
    req.flags = GULTALL_ACL_HANDLE;
    req.path_bytes = 1;
    CHECK(gultall_fs_acl(&req) == -EINVAL);
    req.path_bytes = 0;
    req.flags = 8;
    CHECK(gultall_fs_acl(&req) == -EOPNOTSUPP);
    req.flags = GULTALL_ACL_HANDLE;
    req.path = 999999;
    CHECK(gultall_fs_acl(&req) == -EBADF);

    // Handle-bound inspect and edit on the attached entry.
    req.path = (uint64_t)orig_h;
    CHECK(gultall_fs_acl(&req) == 24);
    CHECK(buf[0] == 1 && buf[1] == 0 && buf[20] == (1 | 2 | 8) && buf[21] == 0);

    gultall_fs_acl_desc set_req = {
        sizeof(set_req), 1, GULTALL_ACL_HANDLE, GULTALL_ACL_SET_ACCESS,
        (uint64_t)orig_h, 0, (uintptr_t)owner_r_policy, sizeof(owner_r_policy),
    };
    CHECK(gultall_fs_acl(&set_req) == 0);
    CHECK(gultall_handle_close(orig_h) == 0);

    // Owner without METADATA right can open READ-only and still inspect by handle.
    gultall_fs_open_desc open_rm = {
        sizeof(open_rm), 1, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW,
        (uintptr_t)orig_path, strlen(orig_path), GULTALL_FS_READ | GULTALL_FS_METADATA,
    };
    CHECK(gultall_fs_open((uintptr_t)&open_rm) == -EACCES);
    open_rm.rights = GULTALL_FS_READ;
    int64_t ro_h = gultall_fs_open((uintptr_t)&open_rm);
    CHECK(ro_h >= 0);

    // Move orig away and place other at orig_path; ro_h stays bound to orig's
    // inode for inspection and rejects edits once its entry is detached, leaving
    // the unrelated inode now at orig_path untouched.
    CHECK(rename(orig_path, moved_path) == 0);
    CHECK(rename(other_path, orig_path) == 0);

    req.path = (uint64_t)ro_h;
    CHECK(gultall_fs_acl(&req) == 24);
    CHECK(buf[20] == 1 && buf[21] == 0);

    set_req.path = (uint64_t)ro_h;
    set_req.buffer = (uintptr_t)private_policy;
    set_req.bytes = sizeof(private_policy);
    CHECK(gultall_fs_acl(&set_req) == -ENOENT);
    CHECK(gultall_handle_close(ro_h) == 0);

    // Verify other at orig_path was untouched and moved_path kept owner=r.
    gultall_fs_acl_desc path_req = {
        sizeof(path_req), 1, GULTALL_ACL_NOFOLLOW, GULTALL_ACL_INSPECT,
        (uintptr_t)orig_path, strlen(orig_path), (uintptr_t)buf, sizeof(buf),
    };
    CHECK(gultall_fs_acl(&path_req) == 24);
    CHECK(buf[20] == (1 | 2 | 8) && buf[21] == (1 | 8));

    path_req.path = (uintptr_t)moved_path;
    path_req.path_bytes = strlen(moved_path);
    CHECK(gultall_fs_acl(&path_req) == 24);
    CHECK(buf[20] == 1 && buf[21] == 0);

    // Non-owner handle lacking METADATA right is denied handle inspection, while
    // a handle carrying METADATA succeeds.
    const char *sys_path = "/etc/version.jsonc";
    gultall_fs_open_desc open_sys = {
        sizeof(open_sys), 1, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW,
        (uintptr_t)sys_path, strlen(sys_path), GULTALL_FS_READ,
    };
    int64_t sys_r = gultall_fs_open((uintptr_t)&open_sys);
    CHECK(sys_r >= 0);
    req.path = (uint64_t)sys_r;
    CHECK(gultall_fs_acl(&req) == -EACCES);
    CHECK(gultall_handle_close(sys_r) == 0);

    open_sys.rights = GULTALL_FS_READ | GULTALL_FS_METADATA;
    int64_t sys_rm = gultall_fs_open((uintptr_t)&open_sys);
    CHECK(sys_rm >= 0);
    req.path = (uint64_t)sys_rm;
    CHECK(gultall_fs_acl(&req) >= 24);
    CHECK(gultall_handle_close(sys_rm) == 0);

    gultall_fs_path_desc rm_req = {
        sizeof(rm_req), 1, 0, (uintptr_t)moved_path, strlen(moved_path),
    };
    CHECK(gultall_fs_remove((uintptr_t)&rm_req) == 0);
    rm_req.path = (uintptr_t)orig_path;
    rm_req.path_bytes = strlen(orig_path);
    CHECK(gultall_fs_remove((uintptr_t)&rm_req) == 0);
}

static int check_admin_handle_acl(const char *own_path, const char *foreign_path) {
    // R41D-08: Authenticated owner exemption applies on administered volumes
    // too, while non-owner READ-only handles still require FS_METADATA.
    static const unsigned char owner_r_policy[4] = {1, 0, 0, 0};
    unsigned char buf[64];
    unsigned char own_uuid[16];

    gultall_fs_open_acl_desc create_own = {
        {sizeof(create_own), 3, GULTALL_FS_CREATE, (uintptr_t)own_path, strlen(own_path),
         GULTALL_FS_READ},
        0, (uintptr_t)owner_r_policy, sizeof(owner_r_policy),
    };
    int64_t own_h = gultall_fs_open_acl(&create_own);
    CHECK(own_h >= 0);

    gultall_fs_acl_desc req = {
        sizeof(req), 1, GULTALL_ACL_HANDLE, GULTALL_ACL_INSPECT,
        (uint64_t)own_h, 0, (uintptr_t)buf, sizeof(buf),
    };
    CHECK(gultall_fs_acl(&req) == 24);
    CHECK(buf[0] == 1 && buf[1] == 0 && buf[20] == 1 && buf[21] == 0);
    memcpy(own_uuid, buf + 4, sizeof(own_uuid));
    CHECK(gultall_handle_close(own_h) == 0);

    gultall_fs_open_desc open_ro = {
        sizeof(open_ro), 1, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW,
        (uintptr_t)own_path, strlen(own_path), GULTALL_FS_READ,
    };
    int64_t ro_own = gultall_fs_open((uintptr_t)&open_ro);
    CHECK(ro_own >= 0);
    req.path = (uint64_t)ro_own;
    CHECK(gultall_fs_acl(&req) == 24);
    CHECK(buf[0] == 1 && buf[1] == 0 && buf[20] == 1 && buf[21] == 0);
    CHECK(memcmp(own_uuid, buf + 4, sizeof(own_uuid)) == 0);
    CHECK(gultall_handle_close(ro_own) == 0);

    gultall_fs_open_desc open_foreign = {
        sizeof(open_foreign), 1, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW,
        (uintptr_t)foreign_path, strlen(foreign_path), GULTALL_FS_READ,
    };
    int64_t foreign_r = gultall_fs_open((uintptr_t)&open_foreign);
    CHECK(foreign_r >= 0);
    req.path = (uint64_t)foreign_r;
    CHECK(gultall_fs_acl(&req) == -EACCES);
    CHECK(gultall_handle_close(foreign_r) == 0);

    open_foreign.rights = GULTALL_FS_READ | GULTALL_FS_METADATA;
    int64_t foreign_rm = gultall_fs_open((uintptr_t)&open_foreign);
    CHECK(foreign_rm >= 0);
    req.path = (uint64_t)foreign_rm;
    CHECK(gultall_fs_acl(&req) >= 24);
    CHECK(memcmp(own_uuid, buf + 4, sizeof(own_uuid)) != 0);
    CHECK(gultall_handle_close(foreign_rm) == 0);

    gultall_fs_path_desc rm_own = {
        sizeof(rm_own), 1, 0, (uintptr_t)own_path, strlen(own_path),
    };
    CHECK(gultall_fs_remove((uintptr_t)&rm_own) == 0);
    puts("M41D ADMIN HANDLE ACL PASS");
    return 0;
}

static int check_typed_acl_legacy(const char *dir) {
    char file[256], subdir[256];
    CHECK(snprintf(file, sizeof(file), "%s/file", dir) < (int)sizeof(file));
    CHECK(snprintf(subdir, sizeof(subdir), "%s/dir", dir) < (int)sizeof(subdir));
    gultall_fs_path_desc mk_dir = {sizeof(mk_dir), 1, 0, (uintptr_t)dir, strlen(dir)};
    gultall_fs_path_desc mk_sub = {sizeof(mk_sub), 1, 0, (uintptr_t)subdir, strlen(subdir)};
    CHECK(gultall_fs_mkdir((uintptr_t)&mk_dir) == 0);
    CHECK(gultall_fs_mkdir((uintptr_t)&mk_sub) == 0);

    // Policy: owner=rwm (11), world=m (8), 1 user rule (uuid=0x11.., allow=0, deny=r).
    unsigned char user_policy[24] = {11, 8, 1, 0};
    memset(user_policy + 4, 0x11, 16);
    user_policy[20] = 0; // allow
    user_policy[21] = 1; // deny read
    user_policy[22] = 1; // kind = user
    user_policy[23] = 0; // reserved

    gultall_fs_open_acl_desc create_req = {
        {sizeof(create_req), 3, GULTALL_FS_CREATE, (uintptr_t)file, strlen(file),
         GULTALL_FS_READ | GULTALL_FS_WRITE | GULTALL_FS_METADATA},
        0, (uintptr_t)user_policy, sizeof(user_policy),
    };
    int64_t fh = gultall_fs_open_acl(&create_req);
    CHECK(fh >= 0);

    unsigned char buf[GULTALL_ACL_MAX_BYTES];
    gultall_fs_acl_desc req = {
        sizeof(req), 1, GULTALL_ACL_NOFOLLOW, GULTALL_ACL_INSPECT,
        (uintptr_t)file, strlen(file), (uintptr_t)buf, sizeof(buf),
    };
    // Legacy path and handle inspection of a user-rule ACL must return EOVERFLOW, not EOPNOTSUPP.
    CHECK(gultall_fs_acl(&req) == -EOVERFLOW);
    req.flags = GULTALL_ACL_HANDLE;
    req.path = (uint64_t)fh;
    req.path_bytes = 0;
    CHECK(gultall_fs_acl(&req) == -EOVERFLOW);

    // Unsupported flag bit 8 still returns EOPNOTSUPP.
    req.flags = 8;
    CHECK(gultall_fs_acl(&req) == -EOPNOTSUPP);

    // Typed inspection succeeds with version 2 and retains the user rule.
    req.flags = GULTALL_ACL_HANDLE | GULTALL_ACL_TYPED;
    int64_t len = gultall_fs_acl(&req);
    CHECK(len == 44);
    CHECK(buf[0] == 2 && buf[1] == 0 && buf[2] == 0 && buf[3] == 0);
    CHECK(memcmp(buf + 20, user_policy, sizeof(user_policy)) == 0);

    req.flags = GULTALL_ACL_NOFOLLOW | GULTALL_ACL_TYPED;
    req.path = (uintptr_t)file;
    req.path_bytes = strlen(file);
    CHECK(gultall_fs_acl(&req) == 44);

    // Legacy replacement with a tag-only policy fails with EOVERFLOW and preserves the user rule.
    unsigned char tag_only[4] = {11, 8, 0, 0};
    gultall_fs_acl_desc set_req = {
        sizeof(set_req), 1, GULTALL_ACL_NOFOLLOW, GULTALL_ACL_SET_ACCESS,
        (uintptr_t)file, strlen(file), (uintptr_t)tag_only, sizeof(tag_only),
    };
    CHECK(gultall_fs_acl(&set_req) == -EOVERFLOW);
    set_req.flags = GULTALL_ACL_HANDLE;
    set_req.path = (uint64_t)fh;
    set_req.path_bytes = 0;
    CHECK(gultall_fs_acl(&set_req) == -EOVERFLOW);

    // Supplying user rules without ACL_TYPED returns EINVAL for both replace and patch.
    set_req.buffer = (uintptr_t)user_policy;
    set_req.bytes = sizeof(user_policy);
    CHECK(gultall_fs_acl(&set_req) == -EINVAL);
    set_req.operation = GULTALL_ACL_EDIT_ACCESS;
    CHECK(gultall_fs_acl(&set_req) == -EINVAL);

    // Legacy tag-only patch succeeds and preserves the unrelated user rule.
    unsigned char tag_patch[24] = {255, 8, 1, 0};
    memset(tag_patch + 4, 0x22, 16);
    tag_patch[20] = 1; // allow read
    tag_patch[21] = 0; // deny none
    tag_patch[22] = 0; // kind = tag
    tag_patch[23] = 0;
    set_req.operation = GULTALL_ACL_EDIT_ACCESS;
    set_req.flags = GULTALL_ACL_HANDLE;
    set_req.buffer = (uintptr_t)tag_patch;
    set_req.bytes = sizeof(tag_patch);
    CHECK(gultall_fs_acl(&set_req) == 0);

    // Verify both the original user rule (0x11..) and added tag rule (0x22..) are present.
    req.flags = GULTALL_ACL_HANDLE | GULTALL_ACL_TYPED;
    req.path = (uint64_t)fh;
    req.path_bytes = 0;
    CHECK(gultall_fs_acl(&req) == 64);
    CHECK(buf[0] == 2 && buf[22] == 2 && buf[23] == 0);
    CHECK(memcmp(buf + 24, user_policy + 4, 20) == 0);
    CHECK(memcmp(buf + 44, tag_patch + 4, 20) == 0);

    // Typed replacement can clear user rules, after which legacy inspection returns version 1.
    set_req.operation = GULTALL_ACL_SET_ACCESS;
    set_req.flags = GULTALL_ACL_HANDLE | GULTALL_ACL_TYPED;
    set_req.buffer = (uintptr_t)tag_only;
    set_req.bytes = sizeof(tag_only);
    CHECK(gultall_fs_acl(&set_req) == 0);
    req.flags = GULTALL_ACL_HANDLE;
    CHECK(gultall_fs_acl(&req) == 24);
    CHECK(buf[0] == 1 && buf[1] == 0);

    // Directory default user rules also fail legacy inspect and legacy default replace with EOVERFLOW.
    gultall_fs_acl_desc dir_req = {
        sizeof(dir_req), 1, GULTALL_ACL_NOFOLLOW | GULTALL_ACL_TYPED,
        GULTALL_ACL_SET_DEFAULT_FILE,
        (uintptr_t)subdir, strlen(subdir), (uintptr_t)user_policy, sizeof(user_policy),
    };
    CHECK(gultall_fs_acl(&dir_req) == 0);
    dir_req.operation = GULTALL_ACL_INSPECT;
    dir_req.flags = GULTALL_ACL_NOFOLLOW;
    dir_req.buffer = (uintptr_t)buf;
    dir_req.bytes = sizeof(buf);
    CHECK(gultall_fs_acl(&dir_req) == -EOVERFLOW);
    dir_req.operation = GULTALL_ACL_SET_DEFAULT_FILE;
    dir_req.buffer = (uintptr_t)tag_only;
    dir_req.bytes = sizeof(tag_only);
    CHECK(gultall_fs_acl(&dir_req) == -EOVERFLOW);
    dir_req.flags = GULTALL_ACL_NOFOLLOW | GULTALL_ACL_TYPED;
    CHECK(gultall_fs_acl(&dir_req) == 0);

    CHECK(gultall_handle_close(fh) == 0);
    gultall_fs_path_desc rm_file = {sizeof(rm_file), 1, 0, (uintptr_t)file, strlen(file)};
    CHECK(gultall_fs_remove((uintptr_t)&rm_file) == 0);
    mk_sub.flags = GULTALL_FS_REMOVE_DIRECTORY;
    mk_dir.flags = GULTALL_FS_REMOVE_DIRECTORY;
    CHECK(gultall_fs_remove((uintptr_t)&mk_sub) == 0);
    CHECK(gultall_fs_remove((uintptr_t)&mk_dir) == 0);
    puts("M42C TYPED ACL LEGACY PASS");
    return 0;
}

int main(int argc, char **argv) {
    if (argc == 4 && strcmp(argv[1], "admin-handle-acl") == 0)
        return check_admin_handle_acl(argv[2], argv[3]);
    if (argc == 3 && strcmp(argv[1], "scandir-close") == 0) {
        int slot = open(argv[2], O_RDONLY | O_DIRECTORY);
        CHECK(slot >= 0 && close(slot) == 0);
        struct dirent **entries;
        int count = scandir(argv[2], &entries, NULL, alphasort);
        CHECK(count >= 0);
        for (int i = 0; i < count; ++i)
            free(entries[i]);
        free(entries);
        int reopened = open(argv[2], O_RDONLY | O_DIRECTORY);
        CHECK(reopened == slot && close(reopened) == 0);
        puts("M41C SCANDIR CLOSE PASS");
        return 0;
    }
    if (argc == 3 && strcmp(argv[1], "remote-time") == 0) {
        const struct timespec times[2] = {{1200000000, 100001}, {1300000000, 200002}};
        struct stat status;
        CHECK(utimensat(AT_FDCWD, argv[2], times, 0) == 0);
        CHECK(stat(argv[2], &status) == 0);
        CHECK(status.st_atim.tv_sec == times[0].tv_sec && status.st_atim.tv_nsec == times[0].tv_nsec);
        CHECK(status.st_mtim.tv_sec == times[1].tv_sec && status.st_mtim.tv_nsec == times[1].tv_nsec);
        puts("M41B VIRTIO-FS TIMES PASS");
        return 0;
    }
    if (argc == 3 && strcmp(argv[1], "typed-acl-legacy") == 0)
        return check_typed_acl_legacy(argv[2]);
    if (argc == 3 && strcmp(argv[1], "redirect-stat") == 0)
        return check_redirect_stat(argv[2]);
    if (argc == 3 && strcmp(argv[1], "redirect-times") == 0)
        return check_redirect_times(argv[2]);
    CHECK(argc == 2);
    if (strcmp(argv[1], "effective-identity") == 0)
        return check_effective_identity();
    if (strcmp(argv[1], "create-through-link") == 0)
        return check_create_through_link();
    if (strcmp(argv[1], "create-through-link-child") == 0)
        return puts("spawn") == EOF ? 1 : 0;
    if (strcmp(argv[1], "child") == 0)
        return spawn_child();
    if (strcmp(argv[1], "attenuated-stdin") == 0)
        return check_attenuated_stdin();
    if (strcmp(argv[1], "raw-attenuated-times") == 0)
        return check_raw_attenuated_times();
    if (strcmp(argv[1], "pipe-capture-relay") == 0)
        return check_pipe_capture_relay();
    if (strcmp(argv[1], "raw-pipe-times") == 0)
        return check_raw_pipe_times();
    if (strcmp(argv[1], "exit-stream-race") == 0)
        return check_exit_stream_race();
    const struct timespec pause = {0, 2000000};
    uint64_t before = monotonic_ns();
    CHECK(nanosleep(&pause, NULL) == 0);
    CHECK(monotonic_ns() - before >= (uint64_t)pause.tv_nsec);
    CHECK(nanosleep(&(struct timespec){0, 0}, NULL) == 0);
    CHECK(nanosleep(&(struct timespec){0, 1000000000}, NULL) == -1 && errno == EINVAL);
    CHECK(nanosleep(&(struct timespec){INT64_MAX, 0}, NULL) == -1 && errno == EOVERFLOW);
    CHECK(nanosleep(&(struct timespec){18446744073, 709551615}, NULL) == -1 && errno == EOVERFLOW);

    char target[12] = "???????????";
    CHECK(readlink(argv[1], target, sizeof(target)) == 6);
    CHECK(memcmp(target, "target?", 7) == 0);
    memset(target, '?', sizeof(target));
    CHECK(readlink(argv[1], target, 3) == 3 && memcmp(target, "tar?", 4) == 0);
    CHECK(readlink(argv[1], target, 0) == -1 && errno == EINVAL);
    CHECK(readlink("/etc/version.jsonc", target, sizeof(target)) == -1 && errno == EINVAL);
    CHECK(readlink("/etc", target, sizeof(target)) == -1 && errno == EINVAL);
    futex_wait_and_wake();
    paths();
    directory();
    file_status();
    timestamp_updates();
    descriptors();
    hosted_threads();
    subprocesses();
    stdio_and_alloc_regressions();
    concurrent_fflush_and_close_check();
    attenuated_metadata_check();
    captured_pipe_times_check();
    formatted_pipe_error_check();
    concurrent_first_orientation_check();
    concurrent_exit_stream_race_check();
    handle_acl_check();
    puts("M41B POSIX PRIMITIVES PASS");
    return 0;
}
