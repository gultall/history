#ifndef GULTALL_POSIX_H
#define GULTALL_POSIX_H
#include <stddef.h>
#include <stdint.h>

/* All errors are negative errno; there is no process-global errno. C strings
 * and counted vectors must remain readable through the call. Buffers that
 * receive native output must be resident and writable. See docs/POSIX.md. */

enum { GULTALL_POSIX_RDONLY, GULTALL_POSIX_WRONLY, GULTALL_POSIX_RDWR };
enum { GULTALL_POSIX_STDIN, GULTALL_POSIX_STDOUT, GULTALL_POSIX_STDERR };

/* Caller-owned, noncopying open-file state. Use one owner at a time or
 * synchronize the whole operation, including close, across threads. */
typedef struct { uint64_t handle, offset; } gultall_posix_file;
typedef struct { uint64_t device, inode, kind, size; } gultall_posix_stat;
enum { GULTALL_POSIX_REG = 1, GULTALL_POSIX_DIR, GULTALL_POSIX_DEVICE, GULTALL_POSIX_LINK };

/* Open an existing regular file at offset zero. RDWR requests both data rights. */
int64_t gultall_posix_open(const char *path, unsigned mode, gultall_posix_file *out);
int64_t gultall_posix_close(gultall_posix_file *file);
int64_t gultall_posix_read(gultall_posix_file *file, void *buffer, size_t size);
int64_t gultall_posix_write(gultall_posix_file *file, const void *buffer, size_t size);
enum {
    GULTALL_POSIX_PROT_READ = 1, GULTALL_POSIX_PROT_WRITE = 2,
    GULTALL_POSIX_MAP_SHARED = 1, GULTALL_POSIX_MAP_PRIVATE = 2,
    GULTALL_POSIX_MS_SYNC = 4
};
/* Check for negative errno before converting the returned base to a pointer.
 * The file cursor is unaffected and the mapping survives close. Shared writable
 * mappings require read/write access on native ext4. Mapping past EOF does
 * not extend the file. Access can fault on I/O failure, exhaustion or a
 * whole page past EOF, including after shrink for shared mappings. */
int64_t gultall_posix_mmap(const void *addr, size_t length, unsigned prot, unsigned mode,
                            const gultall_posix_file *file, uint64_t offset);
/* Coordinate with every user of the rounded interval before unmapping it. */
int64_t gultall_posix_munmap(const void *addr, size_t length);
/* With MS_SYNC, wait for journal durability for a range of a shared mapping. */
int64_t gultall_posix_msync(const void *addr, size_t length, unsigned flags);
int64_t gultall_posix_stat_path(const char *path, gultall_posix_stat *out);
int64_t gultall_posix_unlink(const char *path);
int64_t gultall_posix_getcwd(char *buffer, size_t size);
int64_t gultall_posix_stream_read(void *buffer, size_t size);
int64_t gultall_posix_stream_write(unsigned stream, const void *buffer, size_t size);

/* A child owns snapshots of argv/env and pins selected stream bindings. A NULL
 * redirect inherits the corresponding available stream. The caller must own
 * or borrow the selected files until spawn returns. No other handles cross. */
typedef struct { uint64_t handle; } gultall_posix_child;
typedef struct { uint64_t kind, status, detail; } gultall_posix_completion;
enum {
    GULTALL_POSIX_EXITED = 1, GULTALL_POSIX_FAULTED, GULTALL_POSIX_OUT_OF_MEMORY,
    GULTALL_POSIX_TERMINATED,
};

int64_t gultall_posix_spawn(const char *path, const char *const *argv, size_t argc,
                         const char *const *env, size_t envc,
                         const gultall_posix_file *input, const gultall_posix_file *output,
                         const gultall_posix_file *diagnostic, gultall_posix_child *out);
/* Wait is repeatable and leaves the completion handle owned by the caller. */
int64_t gultall_posix_wait(const gultall_posix_child *child, gultall_posix_completion *out);
int64_t gultall_posix_child_close(gultall_posix_child *child);
#endif
