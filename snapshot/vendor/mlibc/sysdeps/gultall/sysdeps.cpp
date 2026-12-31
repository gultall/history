#include <errno.h>
#include <fcntl.h>
#include <mlibc/all-sysdeps.hpp>
#include <mlibc/spawn-types.hpp>
#include <sys/mman.h>
#include "native.h"

namespace mlibc {

void Sysdeps<LibcPanic>::operator()() {
    pd_log("mlibc: fatal runtime error\n");
    pd_exit(127);
}

void Sysdeps<LibcLog>::operator()(const char *message) {
    pd_log(message);
}

void Sysdeps<Exit>::operator()(int status) {
    pd_exit(status);
}

int Sysdeps<TcbSet>::operator()(void *pointer) {
    return pd_tcb_set(pointer);
}

int Sysdeps<FutexWait>::operator()(int *pointer, int expected, const timespec *timeout) {
    return pd_futex_wait(pointer, expected, timeout);
}

int Sysdeps<FutexWake>::operator()(int *pointer, bool all) {
    return pd_futex_wake(pointer, all);
}

int Sysdeps<AnonAllocate>::operator()(size_t size, void **pointer) {
    return pd_allocate(size, PROT_READ | PROT_WRITE, pointer);
}

int Sysdeps<AnonFree>::operator()(void *pointer, size_t size) {
    return pd_release(pointer, size);
}

int Sysdeps<VmMap>::operator()(void *hint, size_t size, int prot, int flags,
                               int fd, off_t offset, void **pointer) {
    return pd_vm_map(hint, size, prot, flags, fd, offset, pointer);
}

int Sysdeps<Msync>::operator()(void *pointer, size_t size, int flags) {
    return pd_vm_sync(pointer, size, flags);
}

int Sysdeps<VmUnmap>::operator()(void *pointer, size_t size) {
    return pd_vm_unmap(pointer, size);
}

int Sysdeps<VmProtect>::operator()(void *pointer, size_t size, int prot) {
    return pd_vm_protect(pointer, size, prot);
}

int Sysdeps<ClockGet>::operator()(int clock, time_t *seconds, long *nanoseconds) {
    return pd_clock_get(clock, seconds, nanoseconds);
}

int Sysdeps<Sleep>::operator()(time_t *seconds, long *nanoseconds) {
    return pd_sleep(*seconds, *nanoseconds);
}

int Sysdeps<Readlink>::operator()(const char *path, void *buffer, size_t capacity, ssize_t *count) {
    return pd_read_link(path, buffer, capacity, count);
}

int Sysdeps<Symlink>::operator()(const char *target, const char *path) {
    return pd_symlink(target, path);
}

int Sysdeps<Rename>::operator()(const char *old_path, const char *new_path) {
    return pd_rename(old_path, new_path);
}

int Sysdeps<GetCwd>::operator()(char *buffer, size_t capacity) {
    return pd_getcwd(buffer, capacity);
}

int Sysdeps<Chdir>::operator()(const char *path) {
    return pd_chdir(path);
}

int Sysdeps<Realpath>::operator()(const char *path, char *out, char **result) {
    return pd_realpath(path, out, result);
}

int Sysdeps<Open>::operator()(const char *path, int flags, mode_t mode, int *fd) {
    return pd_open(path, flags, mode, fd);
}

int Sysdeps<Access>::operator()(const char *path, int mode) {
    return pd_access(path, mode);
}

int Sysdeps<Mkdir>::operator()(const char *path, mode_t mode) {
    return pd_mkdir(path, mode);
}

int Sysdeps<Rmdir>::operator()(const char *path) {
    return pd_unlinkat(AT_FDCWD, path, AT_REMOVEDIR);
}

int Sysdeps<Unlinkat>::operator()(int dirfd, const char *path, int flags) {
    return pd_unlinkat(dirfd, path, flags);
}

int Sysdeps<Chmod>::operator()(const char *path, mode_t mode) {
    return pd_chmod(path, AT_FDCWD, mode);
}

int Sysdeps<Fchmod>::operator()(int fd, mode_t mode) {
    return pd_chmod(nullptr, fd, mode);
}

int Sysdeps<Ftruncate>::operator()(int fd, size_t size) {
    return size > INT64_MAX ? EINVAL : pd_ftruncate(fd, size);
}

int Sysdeps<Pread>::operator()(int fd, void *buffer, size_t size, off_t offset, ssize_t *count) {
    return pd_positioned_io(fd, buffer, size, offset, count, false);
}

int Sysdeps<Pwrite>::operator()(int fd, const void *buffer, size_t size, off_t offset, ssize_t *count) {
    return pd_positioned_io(fd, const_cast<void *>(buffer), size, offset, count, true);
}

int Sysdeps<OpenDir>::operator()(const char *path, int *fd) {
    return pd_open_dir(path, fd);
}

int Sysdeps<ReadEntries>::operator()(int fd, void *buffer, size_t capacity, size_t *count) {
    return pd_read_entries(fd, buffer, capacity, count);
}

int Sysdeps<Stat>::operator()(fsfd_target target, int fd, const char *path, int flags,
                              struct stat *result) {
    if (target == fsfd_target::fd)
        return pd_fstat(fd, result);
    if (target == fsfd_target::path ||
        (target == fsfd_target::fd_path && (fd == AT_FDCWD || path[0] == '/')))
        return pd_stat_path(path, flags, result);
    return ENOSYS;
}

int Sysdeps<Utimensat>::operator()(int fd, const char *path, const timespec times[2], int flags) {
    return pd_set_times(fd, path, times, flags);
}

int Sysdeps<Close>::operator()(int fd) {
    return pd_close(fd);
}

int Sysdeps<Pipe>::operator()(int *fds, int flags) {
    return pd_pipe(fds, flags);
}

int Sysdeps<HostedStartup>::operator()() {
    return pd_startup_fds();
}

int Sysdeps<SpawnNative>::operator()(pid_t *pid, const char *path,
        const __mlibc_spawn_file_actions *actions, char *const argv[], char *const envp[], bool search) {
    pd_spawn_plan *plan;
    int result = pd_spawn_plan_create(&plan);
    if (result)
        return result;
    for (auto op = actions ? actions->head : nullptr; op && !result; op = op->next) {
        switch (op->cmd) {
        case FDOP_CLOSE: result = pd_spawn_plan_close(plan, op->fd); break;
        case FDOP_DUP2: result = pd_spawn_plan_dup(plan, op->srcfd, op->fd); break;
        case FDOP_OPEN: result = pd_spawn_plan_open(plan, op->fd, op->path, op->oflag); break;
        case FDOP_CHDIR: result = pd_spawn_plan_chdir(plan, op->path, -1); break;
        case FDOP_FCHDIR: result = pd_spawn_plan_chdir(plan, nullptr, op->fd); break;
        default: result = EINVAL; break;
        }
    }
    if (!result)
        result = pd_spawn_run(plan, pid, path, argv, envp, search);
    pd_spawn_plan_drop(plan);
    return result;
}

pid_t Sysdeps<GetPid>::operator()() {
    return pd_getpid();
}

int Sysdeps<Waitpid>::operator()(pid_t pid, int *status, int flags, struct rusage *usage, pid_t *result) {
    if (usage)
        return ENOSYS;
    return pd_waitpid(pid, status, flags, result);
}

int Sysdeps<Dup>::operator()(int fd, int flags, int *newfd) {
    if (flags & ~O_CLOEXEC)
        return EINVAL;
    return pd_dup(fd, 0, flags & O_CLOEXEC ? FD_CLOEXEC : 0, newfd);
}

int Sysdeps<Dup2>::operator()(int fd, int flags, int newfd) {
    return pd_dup2(fd, newfd, flags);
}

int Sysdeps<Fcntl>::operator()(int fd, int request, va_list args, int *result) {
    int argument = 0;
    switch (request) {
        case F_DUPFD: case F_DUPFD_CLOEXEC: case F_SETFD: case F_SETFL:
            argument = va_arg(args, int);
            break;
    }
    return pd_fcntl(fd, request, argument, result);
}

int Sysdeps<Read>::operator()(int fd, void *buffer, size_t size, ssize_t *count) {
    return pd_read(fd, buffer, size, count);
}

int Sysdeps<Write>::operator()(int fd, const void *buffer, size_t size, ssize_t *count) {
    return pd_write(fd, buffer, size, count);
}

int Sysdeps<Seek>::operator()(int fd, off_t offset, int whence, off_t *result) {
    return pd_seek(fd, offset, whence, result);
}

int Sysdeps<Isatty>::operator()(int fd) {
    return pd_isatty(fd);
}

}
