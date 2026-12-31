#include "native.h"
#include "gultall.h"

#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <unistd.h>

static int error(int64_t result) {
    return result < 0 ? (int)-result : 0;
}

/* Slots own references to open descriptions. Table operations never block on
 * file or pipe I/O. Only cursor changes on the same open share an I/O lock. */
enum fd_kind { FD_STDIN, FD_STDOUT, FD_STDERR, FD_FILE, FD_DIRECTORY, FD_PIPE, FD_BOUND };

struct description {
    enum fd_kind kind;
    unsigned rights;
    uint64_t handle;
    size_t refs;
};

struct slot {
    struct description *open;
    int flags;
};

enum { SLOTS_PER_BLOCK = 32 };
struct slot_block {
    struct slot_block *next;
    unsigned number;
    struct slot slots[SLOTS_PER_BLOCK];
};

static struct description standard[3] = {
    {.kind = FD_STDIN, .rights = GULTALL_FS_READ},
    {.kind = FD_STDOUT, .rights = GULTALL_FS_WRITE},
    {.kind = FD_STDERR, .rights = GULTALL_FS_WRITE},
};
static struct description reserved;
static struct slot_block first_block = {
    .slots = {{&standard[0], 0}, {&standard[1], 0}, {&standard[2], 0}},
};
static uint32_t table_lock;

/* 0 means unlocked, 1 uncontended, and 2 potentially contended. */
void pd_lock_word(uint32_t *word) {
    uint32_t expected = 0;
    if (__atomic_compare_exchange_n(word, &expected, 1, 0,
            __ATOMIC_ACQUIRE, __ATOMIC_RELAXED))
        return;
    while (__atomic_exchange_n(word, 2, __ATOMIC_ACQUIRE) != 0) {
        int64_t e = gultall_futex_wait((uint32_t *)word, 2, UINT64_MAX);
        if (e && e != -EAGAIN)
            pd_exit(127);
    }
}

void pd_unlock_word(uint32_t *word) {
    if (__atomic_exchange_n(word, 0, __ATOMIC_RELEASE) == 2)
        gultall_futex_wake((uint32_t *)word, 1);
}

static void retain_description(struct description *open) {
    if (open->handle)
        __atomic_fetch_add(&open->refs, 1, __ATOMIC_RELAXED);
}

static void release_description(struct description *open) {
    if (open && open->handle && __atomic_fetch_sub(&open->refs, 1, __ATOMIC_ACQ_REL) == 1) {
        gultall_handle_close(open->handle);
        free(open);
    }
}

static struct slot_block *get_block(struct slot_block *first, unsigned number, int allocate) {
    struct slot_block *previous = NULL;
    struct slot_block *block = first;
    while (block && block->number < number) {
        previous = block;
        block = block->next;
    }
    if (block && block->number == number)
        return block;
    if (!allocate)
        return NULL;

    struct slot_block *fresh = calloc(1, sizeof(*fresh));
    if (!fresh)
        return NULL;
    fresh->number = number;
    fresh->next = block;
    previous->next = fresh;
    return fresh;
}

static struct slot *lookup_slot(int fd, int allocate) {
    if (fd < 0)
        return NULL;
    struct slot_block *block = get_block(&first_block, (unsigned)fd / SLOTS_PER_BLOCK, allocate);
    return block ? &block->slots[(unsigned)fd % SLOTS_PER_BLOCK] : NULL;
}

static struct description *pin_description(int fd) {
    pd_lock_word(&table_lock);
    struct slot *slot = lookup_slot(fd, 0);
    struct description *open = slot ? slot->open : NULL;
    if (open == &reserved)
        open = NULL;
    if (open)
        retain_description(open);
    pd_unlock_word(&table_lock);
    return open;
}

/* The caller holds table_lock. Reserve before any native open that could
 * publish effects. A failed operation can release the reservation directly. */
static int reserve_from(int minimum, int *fd) {
    if (minimum < 0)
        return EINVAL;
    unsigned number = (unsigned)minimum / SLOTS_PER_BLOCK;
    unsigned start = (unsigned)minimum % SLOTS_PER_BLOCK;
    struct slot_block *previous = NULL;
    struct slot_block *block = &first_block;
    while (block && block->number < number) {
        previous = block;
        block = block->next;
    }
    for (;;) {
        if (!block || block->number > number) {
            struct slot_block *fresh = calloc(1, sizeof(*fresh));
            if (!fresh)
                return ENOMEM;
            fresh->number = number;
            fresh->next = block;
            previous->next = fresh;
            block = fresh;
        }
        for (unsigned i = start; i < SLOTS_PER_BLOCK; ++i) {
            unsigned index = number * SLOTS_PER_BLOCK + i;
            if (index > INT_MAX)
                return EMFILE;
            if (!block->slots[i].open) {
                block->slots[i].open = &reserved;
                *fd = (int)index;
                return 0;
            }
        }
        if (number == (unsigned)INT_MAX / SLOTS_PER_BLOCK)
            return EMFILE;
        previous = block;
        block = block->next;
        ++number;
        start = 0;
    }
}

static void clear_slot(int fd) {
    unsigned number = (unsigned)fd / SLOTS_PER_BLOCK;
    struct slot_block *block = get_block(&first_block, number, 0);
    block->slots[(unsigned)fd % SLOTS_PER_BLOCK] = (struct slot){0};
    if (block == &first_block)
        return;
    for (unsigned i = 0; i < SLOTS_PER_BLOCK; ++i) {
        if (block->slots[i].open)
            return;
    }
    struct slot_block *previous = &first_block;
    while (previous->next != block)
        previous = previous->next;
    previous->next = block->next;
    free(block);
}

static int prepare_open(int *fd, struct description **open) {
    struct description *fresh = calloc(1, sizeof(*fresh));
    if (!fresh)
        return ENOMEM;
    pd_lock_word(&table_lock);
    int e = reserve_from(0, fd);
    pd_unlock_word(&table_lock);
    if (e) {
        free(fresh);
        return e;
    }
    fresh->refs = 1;
    *open = fresh;
    return 0;
}

static void finish_open(int fd, struct description *open, int flags, int success) {
    pd_lock_word(&table_lock);
    if (success)
        *lookup_slot(fd, 0) = (struct slot){open, flags};
    else
        clear_slot(fd);
    pd_unlock_word(&table_lock);
    if (!success)
        free(open);
}

int pd_close(int fd) {
    pd_lock_word(&table_lock);
    struct slot *slot = lookup_slot(fd, 0);
    struct description *open = slot ? slot->open : NULL;
    if (!open || open == &reserved) {
        pd_unlock_word(&table_lock);
        return EBADF;
    }
    clear_slot(fd);
    pd_unlock_word(&table_lock);
    release_description(open);
    return 0;
}

int pd_dup(int fd, int minimum, int flags, int *result) {
    pd_lock_word(&table_lock);
    struct slot *slot = lookup_slot(fd, 0);
    struct description *open = slot ? slot->open : NULL;
    if (!open || open == &reserved) {
        pd_unlock_word(&table_lock);
        return EBADF;
    }
    int newfd;
    int e = reserve_from(minimum, &newfd);
    if (!e) {
        retain_description(open);
        *lookup_slot(newfd, 0) = (struct slot){open, flags};
        *result = newfd;
    }
    pd_unlock_word(&table_lock);
    return e;
}

int pd_dup2(int fd, int newfd, int flags) {
    if (flags & ~O_CLOEXEC)
        return EINVAL;
    if (newfd < 0)
        return EBADF;
    pd_lock_word(&table_lock);
    struct slot *source = lookup_slot(fd, 0);
    struct description *open = source ? source->open : NULL;
    if (!open || open == &reserved) {
        pd_unlock_word(&table_lock);
        return EBADF;
    }
    if (fd == newfd) {
        pd_unlock_word(&table_lock);
        return 0;
    }
    struct slot *target = lookup_slot(newfd, 1);
    if (!target || target->open == &reserved) {
        pd_unlock_word(&table_lock);
        return target ? EBUSY : ENOMEM;
    }
    struct description *replaced = target->open;
    retain_description(open);
    *target = (struct slot){open, flags & O_CLOEXEC ? FD_CLOEXEC : 0};
    pd_unlock_word(&table_lock);
    release_description(replaced);
    return 0;
}

static int access_mode(const struct description *open) {
    if (open->rights & GULTALL_FS_WRITE)
        return open->rights & GULTALL_FS_READ ? O_RDWR : O_WRONLY;
    return O_RDONLY;
}

int pd_fcntl(int fd, int command, int argument, int *result) {
    if (command == F_DUPFD || command == F_DUPFD_CLOEXEC)
        return pd_dup(fd, argument, command == F_DUPFD_CLOEXEC ? FD_CLOEXEC : 0, result);
    pd_lock_word(&table_lock);
    struct slot *slot = lookup_slot(fd, 0);
    if (!slot || !slot->open || slot->open == &reserved) {
        pd_unlock_word(&table_lock);
        return EBADF;
    }
    int value = 0;
    int e = 0;
    switch (command) {
    case F_GETFD:
        value = slot->flags;
        break;
    case F_SETFD:
        slot->flags = argument & FD_CLOEXEC;
        break;
    case F_GETFL:
        value = access_mode(slot->open);
        break;
    case F_SETFL:
        if (argument & ~(O_ACCMODE | O_LARGEFILE))
            e = EOPNOTSUPP;
        break;
    default:
        e = ENOSYS;
        break;
    }
    pd_unlock_word(&table_lock);
    if (!e)
        *result = value;
    return e;
}

int pd_pipe(int fds[2], int flags) {
    if (flags & ~O_CLOEXEC)
        return EOPNOTSUPP;
    struct description *ends[2];
    int slots[2];
    int e = prepare_open(&slots[0], &ends[0]);
    if (e)
        return e;
    e = prepare_open(&slots[1], &ends[1]);
    if (e) {
        finish_open(slots[0], ends[0], 0, 0);
        return e;
    }
    gultall_pipe_ends handles;
    e = error(gultall_pipe_create(&handles));
    if (e) {
        finish_open(slots[0], ends[0], 0, 0);
        finish_open(slots[1], ends[1], 0, 0);
        return e;
    }
    ends[0]->kind = FD_PIPE;
    ends[0]->rights = GULTALL_FS_READ;
    ends[0]->handle = handles.read;
    ends[1]->kind = FD_PIPE;
    ends[1]->rights = GULTALL_FS_WRITE;
    ends[1]->handle = handles.write;
    int fd_flags = flags & O_CLOEXEC ? FD_CLOEXEC : 0;
    pd_lock_word(&table_lock);
    *lookup_slot(slots[0], 0) = (struct slot){ends[0], fd_flags};
    *lookup_slot(slots[1], 0) = (struct slot){ends[1], fd_flags};
    pd_unlock_word(&table_lock);
    fds[0] = slots[0];
    fds[1] = slots[1];
    return 0;
}

static void release_pin(struct description **open) {
    release_description(*open);
}

#define PIN_DESCRIPTION(name, fd) \
    struct description *name __attribute__((cleanup(release_pin))) = pin_description(fd)
int pd_vm_map(void *hint, size_t size, int prot, int flags,
              int fd, off_t offset, void **result) {
    if (offset < 0)
        return EINVAL;
    const bool anonymous = flags & MAP_ANONYMOUS;
    if (anonymous && (fd != -1 || offset))
        return EINVAL;
    PIN_DESCRIPTION(open, anonymous ? -1 : fd);
    if (!anonymous && !open)
        return EBADF;
    if (open && open->kind != FD_FILE)
        return open->kind == FD_DIRECTORY ? EISDIR : EOPNOTSUPP;
    int64_t address = gultall_mmap((uintptr_t)hint, size, prot, flags,
                                    anonymous ? UINT64_MAX : open->handle, offset);
    if (address < 0)
        return error(address);
    *result = (void *)(uintptr_t)address;
    return 0;
}

static unsigned acl_rwx(unsigned mode) {
    return ((mode >> 2) & 1) | (mode & 2) | ((mode & 1) << 2);
}

/* Native ACLs distinguish owner and world, and preserve separately named rules. */
static int acl_policy(mode_t mode, uint8_t policy[4]) {
    unsigned group = (mode >> 3) & 7;
    unsigned world = mode & 7;
    if ((mode & ~0777) || (group != 0 && group != world))
        return EOPNOTSUPP;
    policy[0] = acl_rwx(mode >> 6) | 8;
    policy[1] = acl_rwx(world) | (world != 0 ? 8 : 0);
    policy[2] = policy[3] = 0;
    return 0;
}

static int64_t create_with_mode(const char *path, unsigned flags, unsigned rights, mode_t mode) {
    uint8_t policy[4];
    int e = acl_policy(mode, policy);
    if (e)
        return -e;
    gultall_fs_open_acl_desc req = {
        {sizeof req, 3, flags | GULTALL_FS_CREATE, (uintptr_t)path, strlen(path), rights},
        0, (uintptr_t)policy, sizeof policy,
    };
    return gultall_fs_open_acl(&req);
}

int pd_access(const char *path, int mode) {
    if (mode & ~(R_OK | W_OK | X_OK))
        return EINVAL;
    unsigned mask = (mode & R_OK ? 1 : 0) | (mode & W_OK ? 2 : 0) | (mode & X_OK ? 4 : 0);
    return error(gultall_fs_access(path, strlen(path), mask));
}

int pd_mkdir(const char *path, mode_t mode) {
    int64_t handle = create_with_mode(path, GULTALL_FS_DIRECTORY, 0, mode);
    if (handle < 0)
        return error(handle);
    gultall_handle_close(handle);
    return 0;
}

int pd_unlinkat(int dirfd, const char *path, int flags) {
    if (flags & ~AT_REMOVEDIR)
        return EINVAL;
    if (dirfd != AT_FDCWD && path[0] != '/')
        return EOPNOTSUPP;
    gultall_fs_path_desc req = {
        sizeof req, 1, flags & AT_REMOVEDIR ? GULTALL_FS_REMOVE_DIRECTORY : 0,
        (uintptr_t)path, strlen(path),
    };
    return error(gultall_fs_remove((uintptr_t)&req));
}

static int edit_access(const char *path, int fd, const uint8_t policy[4]) {
    PIN_DESCRIPTION(entry, fd);
    if (!path && (!entry || (entry->kind != FD_FILE && entry->kind != FD_DIRECTORY)))
        return EBADF;
    gultall_fs_acl_desc req = {
        sizeof req, 1, path ? 0 : GULTALL_ACL_HANDLE, GULTALL_ACL_EDIT_ACCESS,
        path ? (uintptr_t)path : entry->handle, path ? strlen(path) : 0,
        (uintptr_t)policy, 4,
    };
    return error(gultall_fs_acl(&req));
}

int pd_chmod(const char *path, int fd, mode_t mode) {
    uint8_t policy[4];
    int e = acl_policy(mode, policy);
    return e ? e : edit_access(path, fd, policy);
}

/* Private hosted Rust hook. Apply a world-only ACL edit to the pinned inode.
 * Return zero or a positive errno. Owner and named masks are left in place. */
int __gultall_fchmod_clear_world(int fd) {
    const uint8_t policy[4] = {255, 0, 0, 0}; /* Omit owner, clear world, no named edits. */
    return edit_access(NULL, fd, policy);
}

static int open_file(const char *path, int flags, uint64_t directory, const mode_t *mode,
                     struct description *open) {
    const int supported = O_ACCMODE | O_CREAT | O_EXCL | O_TRUNC | O_CLOEXEC | O_DIRECTORY;
    if (flags & ~(supported | O_LARGEFILE))
        return EOPNOTSUPP;
    unsigned rights;
    switch (flags & O_ACCMODE) {
    case O_RDONLY: rights = GULTALL_FS_READ; break;
    case O_WRONLY: rights = GULTALL_FS_WRITE; break;
    case O_RDWR: rights = GULTALL_FS_READ | GULTALL_FS_WRITE; break;
    default: return EINVAL;
    }
    bool is_directory = flags & O_DIRECTORY;
    if (is_directory && flags & (O_CREAT | O_TRUNC | O_WRONLY | O_RDWR))
        return EINVAL;
    if ((flags & O_TRUNC) && !(rights & GULTALL_FS_WRITE))
        return EINVAL;

    unsigned open_mode = GULTALL_FS_HOSTED_CURSOR |
        (is_directory ? GULTALL_FS_DIRECTORY : GULTALL_FS_REGULAR);
    gultall_fs_open_hosted_desc req = {
        {sizeof(req), 6, open_mode, (uintptr_t)path, strlen(path), GULTALL_FS_METADATA},
        directory,
    };
    req.base.rights |= is_directory ? GULTALL_FS_ENUMERATE : rights;
    if (rights & GULTALL_FS_WRITE)
        req.base.rights |= GULTALL_FS_TRUNCATE;

    bool exclusive = (flags & (O_CREAT | O_EXCL)) == (O_CREAT | O_EXCL);
    if (flags & O_CREAT)
        req.base.flags = GULTALL_FS_HOSTED_CURSOR |
            (exclusive ? GULTALL_FS_CREATE : GULTALL_FS_CREATE_OR_OPEN);
    int64_t handle = exclusive && mode && directory == 0
        ? create_with_mode(path, GULTALL_FS_HOSTED_CURSOR, req.base.rights, *mode)
        : gultall_fs_open((uintptr_t)&req);
    if (handle == -EISDIR && !is_directory && (flags & O_ACCMODE) == O_RDONLY
            && !(flags & O_TRUNC)) {
        is_directory = true;
        req.base.flags = GULTALL_FS_HOSTED_CURSOR | GULTALL_FS_DIRECTORY;
        req.base.rights = GULTALL_FS_METADATA | GULTALL_FS_ENUMERATE;
        handle = gultall_fs_open((uintptr_t)&req);
    }
    if (handle < 0)
        return error(handle);
    if ((flags & O_TRUNC) && !exclusive) {
        gultall_fs_truncate_desc trunc = {sizeof(trunc), 1, 0, handle, 0};
        int e = error(gultall_fs_truncate((uintptr_t)&trunc));
        if (e) {
            gultall_handle_close(handle);
            return e;
        }
    }
    open->kind = is_directory ? FD_DIRECTORY : FD_FILE;
    open->rights = req.base.rights;
    open->handle = handle;
    return 0;
}

int pd_open(const char *path, int flags, mode_t mode, int *fd) {
    int index;
    struct description *open;
    int e = prepare_open(&index, &open);
    if (e)
        return e;
    e = open_file(path, flags, 0, &mode, open);
    finish_open(index, open, flags & O_CLOEXEC ? FD_CLOEXEC : 0, !e);
    if (!e)
        *fd = index;
    return e;
}

int pd_open_dir(const char *path, int *fd) {
    return pd_open(path, O_DIRECTORY | O_CLOEXEC, 0, fd);
}

int pd_read_entries(int fd, void *buffer, size_t capacity, size_t *count) {
    PIN_DESCRIPTION(opened, fd);
    if (!opened)
        return EBADF;
    if (opened->kind != FD_DIRECTORY)
        return ENOTDIR;

    struct dirent entry;
    memset(&entry, 0, sizeof(entry));
    const size_t header = offsetof(struct dirent, d_name);
    const size_t align = _Alignof(struct dirent);
    size_t usable = capacity & ~(align - 1);
    if (usable <= header)
        return EINVAL;
    size_t name_limit = usable - header - 1;
    if (name_limit > sizeof(entry.d_name) - 1)
        name_limit = sizeof(entry.d_name) - 1;

    gultall_fs_entry_v2 result_v2;
    gultall_fs_enumerate_desc req = {
        sizeof(req), 3, 0, opened->handle, 0,
        (uintptr_t)entry.d_name, name_limit, (uintptr_t)&result_v2,
    };
    int64_t status = gultall_fs_enumerate((uintptr_t)&req);
    if (status == -ERANGE)
        return name_limit == sizeof(entry.d_name) - 1 ? ENAMETOOLONG : EINVAL;
    if (status < 0)
        return error(status);
    if (!status) {
        *count = 0;
        return 0;
    }
    gultall_fs_entry result = result_v2.base;
    if (result.next_cookie > INT64_MAX)
        return EOVERFLOW;

    entry.d_ino = result.inode;
    entry.d_off = (off_t)result.next_cookie;
    entry.d_reclen = (header + result.name_bytes + 1 + align - 1) & ~(align - 1);
    switch (result.kind) {
    case GULTALL_FS_FILE_KIND: entry.d_type = DT_REG; break;
    case GULTALL_FS_DIRECTORY_KIND: entry.d_type = DT_DIR; break;
    case GULTALL_FS_DEVICE_KIND: entry.d_type = DT_CHR; break;
    case GULTALL_FS_SYMLINK_KIND: entry.d_type = DT_LNK; break;
    default: entry.d_type = DT_UNKNOWN; break;
    }
    memcpy(buffer, &entry, entry.d_reclen);
    *count = entry.d_reclen;
    return 0;
}

static int stat_handle(uint64_t handle, struct stat *result) {
    gultall_fs_metadata_v5 data;
    gultall_fs_metadata_desc req = {sizeof(req), 5, 0, handle, (uintptr_t)&data};
    int e = error(gultall_fs_stat((uintptr_t)&req));
    if (e)
        return e;
    const gultall_fs_metadata *file = &data.base.base.base;
    if (file->bytes > INT64_MAX)
        return EOVERFLOW;
    mode_t kind;
    switch (file->kind) {
    case GULTALL_FS_FILE_KIND: kind = S_IFREG; break;
    case GULTALL_FS_DIRECTORY_KIND: kind = S_IFDIR; break;
    case GULTALL_FS_DEVICE_KIND: kind = S_IFCHR; break;
    case GULTALL_FS_SYMLINK_KIND: kind = S_IFLNK; break;
    default: return EIO;
    }
    *result = (struct stat){
        .st_dev = file->instance,
        .st_ino = file->inode,
        .st_nlink = 1,
        .st_mode = kind | data.permissions,
        .st_uid = (uid_t)-1,
        .st_gid = (gid_t)-1,
        .st_size = (off_t)file->bytes,
        .st_blksize = 4096,
        .st_atim = {data.base.accessed == INT64_MIN ? 0 : data.base.accessed, data.accessed_ns},
        .st_mtim = {data.base.modified == INT64_MIN ? 0 : data.base.modified, data.modified_ns},
    };
    return 0;
}

int pd_stat_path(const char *path, int flags, struct stat *result) {
    if (flags & ~AT_SYMLINK_NOFOLLOW)
        return EINVAL;
    gultall_fs_open_desc req = {
        sizeof(req), 1, flags ? GULTALL_FS_NOFOLLOW : 0,
        (uintptr_t)path, strlen(path), GULTALL_FS_METADATA,
    };
    int64_t handle = gultall_fs_open((uintptr_t)&req);
    if (handle == -EISDIR) {
        req.flags |= GULTALL_FS_DIRECTORY;
        handle = gultall_fs_open((uintptr_t)&req);
    }
    if (handle < 0)
        return error(handle);
    int e = stat_handle(handle, result);
    gultall_handle_close(handle);
    return e;
}

int pd_fstat(int fd, struct stat *result) {
    PIN_DESCRIPTION(entry, fd);
    if (!entry)
        return EBADF;
    if (entry->kind == FD_PIPE) {
        *result = (struct stat){.st_mode = S_IFIFO | S_IRUSR | S_IWUSR, .st_nlink = 1,
                                .st_uid = (uid_t)-1, .st_gid = (gid_t)-1};
        return 0;
    }
    if (entry->kind == FD_BOUND) {
        int64_t kind = gultall_hosted_stream_kind(entry->handle);
        if (kind < 0)
            return error(kind);
        if (kind == 1)
            return stat_handle(entry->handle, result);
        mode_t mode = kind == 2 ? (S_IFIFO | S_IRUSR | S_IWUSR) : S_IFCHR;
        *result = (struct stat){.st_mode = mode, .st_nlink = 1,
                                .st_uid = (uid_t)-1, .st_gid = (gid_t)-1};
        return 0;
    }
    if (entry->kind != FD_FILE && entry->kind != FD_DIRECTORY)
        return EOPNOTSUPP;
    return stat_handle(entry->handle, result);
}

static void encode_file_time(const struct timespec *time, int64_t *seconds, uint64_t *nanos) {
    if (!time || time->tv_nsec == UTIME_NOW) {
        *seconds = 0;
        *nanos = GULTALL_FS_TIME_NOW;
    } else if (time->tv_nsec == UTIME_OMIT) {
        *seconds = 0;
        *nanos = GULTALL_FS_TIME_OMIT;
    } else {
        *seconds = time->tv_sec;
        *nanos = time->tv_nsec >= 0 ? (uint64_t)time->tv_nsec : 1000000000;
    }
}

int pd_set_times(int fd, const char *path, const struct timespec times[2], int flags) {
    if (flags & ~(AT_SYMLINK_NOFOLLOW | AT_EMPTY_PATH))
        return EINVAL;
    int by_handle = !path || (!path[0] && (flags & AT_EMPTY_PATH));
    gultall_fs_set_times_desc req = {.size = sizeof(req), .version = 1};
    int relative_fd = !by_handle && fd != AT_FDCWD && path[0] != '/';
    PIN_DESCRIPTION(entry, by_handle || relative_fd ? fd : -1);
    if (by_handle) {
        if (!entry)
            return EBADF;
        if (entry->kind != FD_FILE && entry->kind != FD_DIRECTORY && entry->kind != FD_BOUND) {
            return EOPNOTSUPP;
        }
        req.flags = GULTALL_FS_TIMES_HANDLE;
        req.base_handle = entry->handle;
    } else {
        if (relative_fd) {
            if (!entry)
                return EBADF;
            if (entry->kind != FD_DIRECTORY)
                return ENOTDIR;
            req.base_handle = entry->handle;
        }
        req.flags = flags & AT_SYMLINK_NOFOLLOW ? GULTALL_FS_TIMES_NOFOLLOW : 0;
        req.path = (uintptr_t)path;
        req.path_bytes = strlen(path);
    }
    encode_file_time(times, &req.atime_seconds, &req.atime_ns);
    encode_file_time(times ? times + 1 : NULL, &req.mtime_seconds, &req.mtime_ns);
    return error(gultall_fs_set_times(&req));
}

static int transfer(int fd, void *buffer, size_t size, ssize_t *count, unsigned right) {
    PIN_DESCRIPTION(entry, fd);
    if (entry && entry->kind == FD_DIRECTORY && right == GULTALL_FS_READ)
        return EISDIR;
    if (!entry || !(entry->rights & right))
        return EBADF;
    int64_t result;
    switch (entry->kind) {
    case FD_STDIN: {
        int64_t kind = gultall_stdin_is_console();
        if (kind < 0)
            return error(kind);
        if (kind)
            return EOPNOTSUPP;
        result = gultall_stdin_read(buffer, size);
        break;
    }
    case FD_STDOUT:
        result = gultall_stdout_write(buffer, size);
        break;
    case FD_STDERR:
        result = gultall_stderr_write(buffer, size);
        break;
    case FD_PIPE:
    case FD_BOUND:
    case FD_FILE: {
        uint64_t flags = entry->kind == FD_PIPE ? 0 : GULTALL_FS_IO_CURSOR;
        gultall_fs_io_desc io = {
            sizeof(io), 1, flags, entry->handle, (uintptr_t)buffer, size, 0,
        };
        result = right == GULTALL_FS_READ
            ? gultall_fs_read((uintptr_t)&io) : gultall_fs_write((uintptr_t)&io);
        break;
    }
    default:
        return EBADF;
    }
    if (result < 0)
        return error(result);
    *count = result;
    return 0;
}

int pd_read(int fd, void *buffer, size_t size, ssize_t *count) {
    return transfer(fd, buffer, size, count, GULTALL_FS_READ);
}

int pd_write(int fd, const void *buffer, size_t size, ssize_t *count) {
    return transfer(fd, (void *)buffer, size, count, GULTALL_FS_WRITE);
}

int pd_positioned_io(int fd, void *buffer, size_t size, off_t offset, ssize_t *count, int writing) {
    if (offset < 0)
        return EINVAL;
    PIN_DESCRIPTION(entry, fd);
    unsigned right = writing ? GULTALL_FS_WRITE : GULTALL_FS_READ;
    if (!entry || !(entry->rights & right))
        return EBADF;
    if (entry->kind != FD_FILE)
        return entry->kind == FD_DIRECTORY ? EISDIR : ESPIPE;
    gultall_fs_io_desc io = {
        sizeof io, 1, 0, entry->handle, (uintptr_t)buffer, size, (uint64_t)offset,
    };
    int64_t result = writing ? gultall_fs_write((uintptr_t)&io)
                             : gultall_fs_read((uintptr_t)&io);
    if (result < 0)
        return error(result);
    *count = result;
    return 0;
}

int pd_ftruncate(int fd, size_t size) {
    PIN_DESCRIPTION(entry, fd);
    if (!entry || !(entry->rights & GULTALL_FS_TRUNCATE))
        return EBADF;
    if (entry->kind != FD_FILE)
        return EINVAL;
    gultall_fs_truncate_desc req = {sizeof req, 1, 0, entry->handle, size};
    return error(gultall_fs_truncate((uintptr_t)&req));
}

int pd_seek(int fd, off_t offset, int whence, off_t *result) {
    PIN_DESCRIPTION(entry, fd);
    if (!entry)
        return EBADF;
    if (!entry->handle)
        return ESPIPE;
    int64_t position = gultall_hosted_seek(entry->handle, offset, whence);
    if (position < 0)
        return error(position);
    *result = position;
    return 0;
}

int pd_isatty(int fd) {
    PIN_DESCRIPTION(entry, fd);
    if (!entry)
        return EBADF;
    if (entry->kind == FD_STDIN) {
        int64_t kind = gultall_stdin_is_console();
        return kind == 1 ? 0 : kind == 0 ? ENOTTY : error(kind);
    }
    if (entry->kind == FD_BOUND) {
        int64_t kind = gultall_hosted_stream_kind(entry->handle);
        return kind == 3 ? 0 : kind < 0 ? error(kind) : ENOTTY;
    }
    // The native API only exposes the kind of implicit stdin.
    return ENOTTY;
}

/* The native console byte adapter polls only actual terminal input. This
 * returns an owned read-only endpoint derived while fd 0 is pinned. */
int64_t __gultall_console_input(void) {
    PIN_DESCRIPTION(entry, STDIN_FILENO);
    if (!entry || !(entry->rights & GULTALL_FS_READ))
        return -EBADF;
    if (entry->kind != FD_BOUND)
        return -ENOTTY;
    return gultall_hosted_console_input(entry->handle);
}

static void dispose_startup_table(struct slot_block *first) {
    for (struct slot_block *block = first; block;) {
        struct slot_block *next = block->next;
        for (unsigned i = 0; i < SLOTS_PER_BLOCK; ++i)
            release_description(block->slots[i].open);
        if (block != first)
            free(block);
        block = next;
    }
}

static int adopt_startup_fd(struct slot_block *table, gultall_startup_fd *record) {
    if (record->fd > INT_MAX || !record->child_handle)
        return EINVAL;
    enum fd_kind kind;
    switch (record->kind) {
    case GULTALL_HOSTED_REGULAR: kind = FD_FILE; break;
    case GULTALL_HOSTED_DIRECTORY: kind = FD_DIRECTORY; break;
    case GULTALL_HOSTED_PIPE_READ:
    case GULTALL_HOSTED_PIPE_WRITE: kind = FD_PIPE; break;
    case GULTALL_HOSTED_STREAM: kind = FD_BOUND; break;
    default: return EINVAL;
    }
    struct slot_block *block = get_block(table, record->fd / SLOTS_PER_BLOCK, 1);
    if (!block)
        return ENOMEM;
    struct slot *slot = &block->slots[record->fd % SLOTS_PER_BLOCK];
    if (slot->open)
        return EINVAL;
    struct description *open = calloc(1, sizeof(*open));
    if (!open)
        return ENOMEM;
    open->kind = kind;
    open->handle = record->child_handle;
    open->rights = record->rights;
    open->refs = 1;
    slot->open = open;
    record->child_handle = 0;
    return 0;
}

int pd_startup_fds(void) {
    struct slot_block table = {0};
    int64_t count = gultall_hosted_startup_fds(NULL, 0);
    int e = 0;
    if (count == -ENODATA) {
        for (unsigned i = 0; i < 3; ++i) {
            int64_t handle = gultall_hosted_capture_stream(i);
            if (handle == -EBADF)
                continue;
            if (handle < 0) {
                e = error(handle);
                break;
            }
            gultall_startup_fd record = {
                i, handle, GULTALL_HOSTED_STREAM,
                i ? GULTALL_FS_WRITE : GULTALL_FS_READ,
            };
            e = adopt_startup_fd(&table, &record);
            if (e) {
                gultall_handle_close(record.child_handle);
                break;
            }
        }
    } else if (count < 0) {
        return error(count);
    } else {
        if ((uint64_t)count > SIZE_MAX / sizeof(gultall_startup_fd))
            return EOVERFLOW;
        gultall_startup_fd *records = count ? calloc(count, sizeof(*records)) : NULL;
        if (count && !records)
            return ENOMEM;
        e = error(gultall_hosted_startup_fds(records, count));
        if (!e) {
            for (int64_t i = 0; i < count && !e; ++i)
                e = adopt_startup_fd(&table, &records[i]);
            for (int64_t i = 0; i < count; ++i) {
                if (records[i].child_handle)
                    gultall_handle_close(records[i].child_handle);
            }
        }
        free(records);
    }
    if (e) {
        dispose_startup_table(&table);
        return e;
    }

    // Only the initial thread is running. Install the table before giving
    // up native access to the legacy stream bindings.
    struct slot_block previous = first_block;
    first_block = table;
    e = error(gultall_hosted_release_standard());
    if (e) {
        first_block = previous;
        dispose_startup_table(&table);
    }
    return e;
}

struct spawn_entry {
    struct spawn_entry *next;
    int fd, flags;
    struct description *open;
};

struct pd_spawn_plan {
    struct spawn_entry *entries;
    struct description *cwd;
    uint64_t captured[3];
};

static struct description *new_description(void) {
    struct description *open = calloc(1, sizeof(*open));
    if (open)
        open->refs = 1;
    return open;
}

static int open_spawn_directory(const char *path, uint64_t base, struct description *directory) {
    gultall_fs_open_hosted_desc req = {
        {sizeof(req), 6, GULTALL_FS_HOSTED_CURSOR | GULTALL_FS_DIRECTORY,
         (uintptr_t)path, strlen(path), 0}, base,
    };
    int64_t handle = gultall_fs_open((uintptr_t)&req);
    if (handle < 0)
        return error(handle);
    directory->kind = FD_DIRECTORY;
    directory->handle = handle;
    return 0;
}

void pd_spawn_plan_drop(struct pd_spawn_plan *plan) {
    struct spawn_entry *entry = plan->entries;
    while (entry) {
        struct spawn_entry *next = entry->next;
        release_description(entry->open);
        free(entry);
        entry = next;
    }
    release_description(plan->cwd);
    for (unsigned i = 0; i < 3; ++i) {
        if (plan->captured[i])
            gultall_handle_close(plan->captured[i]);
    }
    free(plan);
}

int pd_spawn_plan_create(struct pd_spawn_plan **out) {
    struct pd_spawn_plan *plan = calloc(1, sizeof(*plan));
    if (!plan)
        return ENOMEM;
    plan->cwd = new_description();
    if (!plan->cwd) {
        free(plan);
        return ENOMEM;
    }
    int e = open_spawn_directory(".", 0, plan->cwd);
    if (e) {
        free(plan->cwd);
        free(plan);
        return e;
    }

    pd_lock_word(&table_lock);
    struct spawn_entry **tail = &plan->entries;
    for (struct slot_block *block = &first_block; block && !e; block = block->next) {
        for (unsigned index = 0; index < SLOTS_PER_BLOCK; ++index) {
            struct slot slot = block->slots[index];
            if (!slot.open || slot.open == &reserved)
                continue;
            struct spawn_entry *entry = malloc(sizeof(*entry));
            if (!entry) {
                e = ENOMEM;
                break;
            }
            retain_description(slot.open);
            *entry = (struct spawn_entry){NULL, block->number * SLOTS_PER_BLOCK + index, slot.flags, slot.open};
            *tail = entry;
            tail = &entry->next;
        }
    }
    pd_unlock_word(&table_lock);
    if (e) {
        pd_spawn_plan_drop(plan);
        return e;
    }
    *out = plan;
    return 0;
}

static struct spawn_entry **spawn_slot(struct pd_spawn_plan *plan, int fd) {
    struct spawn_entry **link = &plan->entries;
    while (*link && (*link)->fd < fd)
        link = &(*link)->next;
    return link;
}

static int spawn_replace(struct pd_spawn_plan *plan, int fd, struct description *open) {
    struct spawn_entry **link = spawn_slot(plan, fd);
    if (*link && (*link)->fd == fd) {
        struct description *previous = (*link)->open;
        (*link)->open = open;
        (*link)->flags = 0;
        release_description(previous);
        return 0;
    }
    struct spawn_entry *entry = malloc(sizeof(*entry));
    if (!entry)
        return ENOMEM;
    *entry = (struct spawn_entry){*link, fd, 0, open};
    *link = entry;
    return 0;
}

int pd_spawn_plan_close(struct pd_spawn_plan *plan, int fd) {
    struct spawn_entry **link = spawn_slot(plan, fd);
    struct spawn_entry *entry = *link;
    if (entry && entry->fd == fd) {
        *link = entry->next;
        release_description(entry->open);
        free(entry);
    }
    return 0;
}

int pd_spawn_plan_dup(struct pd_spawn_plan *plan, int source, int target) {
    struct spawn_entry *entry = *spawn_slot(plan, source);
    if (!entry || entry->fd != source)
        return EBADF;
    struct description *open = entry->open;
    retain_description(open);
    int e = spawn_replace(plan, target, open);
    if (e)
        release_description(open);
    return e;
}

int pd_spawn_plan_open(struct pd_spawn_plan *plan, int fd, const char *path, int flags) {
    struct description *open = new_description();
    if (!open)
        return ENOMEM;
    // Allocate the plan slot before opening a name that can create or truncate.
    int e = spawn_replace(plan, fd, open);
    if (e) {
        free(open);
        return e;
    }
    e = open_file(path, flags, plan->cwd->handle, NULL, open);
    if (e) {
        struct spawn_entry **link = spawn_slot(plan, fd);
        struct spawn_entry *entry = *link;
        *link = entry->next;
        free(entry);
        free(open);
    } else if (flags & O_CLOEXEC) {
        (*spawn_slot(plan, fd))->flags = FD_CLOEXEC;
    }
    return e;
}

int pd_spawn_plan_chdir(struct pd_spawn_plan *plan, const char *path, int fd) {
    struct description *directory;
    if (path) {
        directory = new_description();
        if (!directory)
            return ENOMEM;
        int e = open_spawn_directory(path, plan->cwd->handle, directory);
        if (e) {
            free(directory);
            return e;
        }
    } else {
        struct spawn_entry *entry = *spawn_slot(plan, fd);
        if (!entry || entry->fd != fd)
            return EBADF;
        directory = entry->open;
        if (directory->kind != FD_DIRECTORY)
            return ENOTDIR;
        retain_description(directory);
    }
    release_description(plan->cwd);
    plan->cwd = directory;
    return 0;
}

uint64_t pd_spawn_plan_directory(const struct pd_spawn_plan *plan) {
    return plan->cwd->handle;
}

int pd_spawn_plan_exports(struct pd_spawn_plan *plan, gultall_spawn_fd **out,
                         size_t *count, uint64_t streams[3]) {
    size_t slots = 0;
    for (struct spawn_entry *entry = plan->entries; entry; entry = entry->next) {
        if (!(entry->flags & FD_CLOEXEC))
            ++slots;
    }
    gultall_spawn_fd *records = slots ? calloc(slots, sizeof(*records)) : NULL;
    if (slots && !records)
        return ENOMEM;
    size_t written = 0;
    for (struct spawn_entry *entry = plan->entries; entry; entry = entry->next) {
        if (entry->flags & FD_CLOEXEC)
            continue;
        uint64_t handle = entry->open->handle;
        if (!handle) {
            unsigned index = entry->open->kind;
            if (!plan->captured[index]) {
                int64_t result = gultall_hosted_capture_stream(index);
                if (result == -EBADF)
                    continue;
                if (result < 0) {
                    free(records);
                    return error(result);
                }
                plan->captured[index] = result;
            }
            handle = plan->captured[index];
        }
        records[written++] = (gultall_spawn_fd){entry->fd, handle};
        if (entry->fd < 3 && entry->open->kind != FD_DIRECTORY) {
            unsigned right = entry->fd == 0 ? GULTALL_FS_READ : GULTALL_FS_WRITE;
            if (entry->open->rights & right)
                streams[entry->fd] = handle;
        }
    }
    *count = written;
    *out = records;
    return 0;
}
