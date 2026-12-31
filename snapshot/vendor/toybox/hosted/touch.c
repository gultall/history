/* Adapted from Toybox 0.8.12 toys/posix/touch.c.
 * Copyright 2012 Choubey Ji <warior.linux@gmail.com>
 * Distributed under the Toybox license. See ../LICENSE. */
#include "../../../payloads/commands/hosted/input.h"
#include <fcntl.h>
#include <limits.h>
#include <stdbool.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>

/* Keep relative targets relative to the link's containing path. Leave ".."
 * and intermediate symlinks for the filesystem to resolve. */
static char *link_target(const char *path) {
    const char *slash = strrchr(path, '/');
    size_t prefix = slash ? (size_t)(slash - path) + 1 : 0;
    char *target = NULL;
    int error = ENAMETOOLONG;
    for (size_t capacity = 128; capacity <= SSIZE_MAX && capacity < SIZE_MAX - prefix;
         capacity *= 2) {
        char *next = realloc(target, prefix + capacity + 1);
        if (!next) {
            error = ENOMEM;
            break;
        }
        target = next;
        ssize_t count = readlink(path, target + prefix, capacity);
        if (count < 0) {
            error = errno;
            break;
        }
        if (!count) {
            error = ENOENT;
            break;
        }
        if ((size_t)count == capacity)
            continue;
        bool absolute = target[prefix] == '/';
        if (absolute)
            memmove(target, target + prefix, count);
        else
            memcpy(target, path, prefix);
        target[(absolute ? 0 : prefix) + count] = '\0';
        return target;
    }
    free(target);
    errno = error;
    return NULL;
}

static int set_path_times(const char *operand, const struct timespec times[2],
                          int flags, bool create) {
    // Match the native resolver's final-link expansion limit.
    enum { LINK_LIMIT = 40 };
    char *resolved = NULL;
    const char *path = operand;
    int result;
    for (unsigned followed = 0; ; ++followed) {
        result = utimensat(AT_FDCWD, path, times, flags);
        if (result == 0 || errno != ENOENT)
            break;
        if (!create) {
            result = 0;
            break;
        }

        // Creation never opens, truncates or replaces an existing entry.
        int fd = open(path, O_WRONLY | O_CREAT | O_EXCL, 0666);
        if (fd >= 0) {
            result = futimens(fd, times);
            int error = errno;
            if (close(fd) < 0 && result == 0)
                result = -1;
            else
                errno = error;
            break;
        }
        if (errno != EEXIST)
            break;

        // A referent may have appeared since lookup. Timestamp it using
        // the original follow policy without requiring write-open rights.
        result = utimensat(AT_FDCWD, path, times, flags);
        if (result == 0 || errno != ENOENT || flags == AT_SYMLINK_NOFOLLOW)
            break;
        if (followed == LINK_LIMIT) {
            errno = ELOOP;
            break;
        }
        char *next = link_target(path);
        if (!next) {
            // The colliding link may have been replaced by an ordinary file.
            if (errno == EINVAL || errno == ENOENT)
                result = utimensat(AT_FDCWD, path, times, flags);
            break;
        }
        free(resolved);
        path = resolved = next;
    }
    int error = errno;
    free(resolved);
    errno = error;
    return result;
}

int main(int argc, char **argv) {
    bool access_time = false, modify_time = false, create = true;
    const char *reference = NULL;
    int flags = 0, option;
    while ((option = getopt(argc, argv, "+amchr:")) != -1) {
        switch (option) {
        case 'a': access_time = true; break;
        case 'm': modify_time = true; break;
        case 'c': create = false; break;
        case 'h': flags = AT_SYMLINK_NOFOLLOW; break;
        case 'r': reference = optarg; break;
        default: return 2;
        }
    }
    if (optind == argc)
        errx(2, "expected a file operand");

    struct timespec times[2] = {{.tv_nsec = UTIME_NOW}, {.tv_nsec = UTIME_NOW}};
    if (reference) {
        struct stat info;
        if (stat(reference, &info) < 0)
            err(1, "%s", reference);
        times[0] = info.st_atim;
        times[1] = info.st_mtim;
    }
    if (access_time != modify_time)
        times[access_time ? 1 : 0].tv_nsec = UTIME_OMIT;

    int status = 0;
    for (; optind < argc; ++optind) {
        const char *path = argv[optind];
        int result = !strcmp(path, "-") ? futimens(STDOUT_FILENO, times) :
            set_path_times(path, times, flags, create);
        if (result < 0) {
            warn("%s", path);
            status = 1;
        }
    }
    return status;
}
