#pragma once

#include <stddef.h>
#include <stdint.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <time.h>

#ifdef __cplusplus
extern "C" {
#endif

int pd_allocate(size_t size, int prot, void **result);
int pd_release(void *address, size_t size);
int pd_vm_map_anonymous(void *hint, size_t size, int prot, int flags, void **result);
int pd_vm_sync(void *pointer, size_t size, int flags);
int pd_vm_unmap(void *pointer, size_t size);
int pd_vm_protect(void *pointer, size_t size, int prot);
int64_t pd_image_map(const char *path, size_t bytes, uintptr_t hint, uint64_t placement, void *result);
int64_t pd_native_mprotect(uintptr_t base, size_t length, uint64_t prot, uint64_t flags);
int64_t pd_native_munmap(uintptr_t base, size_t length);
void pd_native_stderr(const char *buffer);
int pd_vm_map(void *hint, size_t size, int prot, int flags,
              int fd, off_t offset, void **result);
int pd_tcb_set(void *address);
int pd_thread_create(void (*entry)(void), void *argument, size_t stack_size, uint64_t *handle);
int pd_thread_join(uint64_t handle);
void pd_thread_close(uint64_t handle);
__attribute__((noreturn)) void pd_thread_exit(void);
int pd_clock_get(int clock, time_t *seconds, long *nanoseconds);
int pd_sleep(time_t seconds, long nanoseconds);
int pd_futex_wait(int *pointer, int expected, const struct timespec *timeout);
int pd_futex_wake(int *pointer, int all);
int pd_read_link(const char *path, void *buffer, size_t capacity, ssize_t *count);
int pd_symlink(const char *target, const char *path);
int pd_rename(const char *old_path, const char *new_path);
int pd_getcwd(char *buffer, size_t capacity);
int pd_realpath(const char *path, char *out, char **result);
int pd_chdir(const char *path);
int pd_open(const char *path, int flags, mode_t mode, int *fd);
int pd_access(const char *path, int mode);
int pd_mkdir(const char *path, mode_t mode);
int pd_unlinkat(int dirfd, const char *path, int flags);
int pd_chmod(const char *path, int fd, mode_t mode);
int pd_ftruncate(int fd, size_t size);
int pd_positioned_io(int fd, void *buffer, size_t size, off_t offset, ssize_t *count, int writing);
int pd_open_dir(const char *path, int *fd);
int pd_read_entries(int fd, void *buffer, size_t capacity, size_t *count);
int pd_stat_path(const char *path, int flags, struct stat *result);
int pd_fstat(int fd, struct stat *result);
int pd_set_times(int fd, const char *path, const struct timespec times[2], int flags);
int pd_close(int fd);
int pd_dup(int fd, int minimum, int flags, int *result);
int pd_dup2(int fd, int newfd, int flags);
int pd_fcntl(int fd, int command, int argument, int *result);
int pd_pipe(int fds[2], int flags);
void pd_lock_word(uint32_t *word);
void pd_unlock_word(uint32_t *word);
int pd_startup_fds(void);
struct pd_spawn_plan;
int pd_spawn_plan_create(struct pd_spawn_plan **out);
void pd_spawn_plan_drop(struct pd_spawn_plan *plan);
int pd_spawn_plan_close(struct pd_spawn_plan *plan, int fd);
int pd_spawn_plan_dup(struct pd_spawn_plan *plan, int source, int target);
int pd_spawn_plan_open(struct pd_spawn_plan *plan, int fd, const char *path, int flags);
int pd_spawn_plan_chdir(struct pd_spawn_plan *plan, const char *path, int fd);
int pd_spawn_run(struct pd_spawn_plan *plan, pid_t *pid, const char *path,
                 char *const argv[], char *const envp[], int search);
pid_t pd_getpid(void);
int pd_waitpid(pid_t pid, int *status, int flags, pid_t *result);
int pd_read(int fd, void *buffer, size_t size, ssize_t *count);
int pd_write(int fd, const void *buffer, size_t size, ssize_t *count);
int pd_seek(int fd, off_t offset, int whence, off_t *result);
int pd_isatty(int fd);
void pd_log(const char *message);
__attribute__((noreturn)) void pd_exit(int status);

#ifdef __cplusplus
}
#endif
