#include "input.h"
#include <dirent.h>
#include <fcntl.h>
#include <stdbool.h>
#include <sys/stat.h>

struct entry {
    char *name;
    ino_t inode;
    bool directory;
};

struct frame {
    struct frame *parent;
    DIR *dir;
    struct entry *entries;
    struct stat identity;
    size_t count, next, depth, path_length;
};

static int compare_name(const void *a, const void *b) {
    return strcmp(((const struct entry *)a)->name, ((const struct entry *)b)->name);
}

static struct frame *read_directory(int fd, struct frame *parent, const char *name,
                                    bool hidden, bool directories, const struct stat *identity,
                                    size_t path_length, int *status) {
    DIR *dir = fdopendir(fd);
    if (!dir) {
        warn("%s", name);
        close(fd);
        *status = 1;
        return NULL;
    }
    struct frame *frame = calloc(1, sizeof(*frame));
    if (!frame)
        err(1, "tree frame");
    frame->parent = parent;
    frame->depth = parent ? parent->depth + 1 : 0;
    frame->dir = dir;
    frame->identity = *identity;
    frame->path_length = path_length;

    size_t capacity = 0;
    for (;;) {
        errno = 0;
        struct dirent *entry = readdir(dir);
        if (!entry) {
            if (errno) {
                warn("%s", name);
                *status = 1;
            }
            break;
        }
        const char *child = entry->d_name;
        if (!strcmp(child, ".") || !strcmp(child, "..") || (!hidden && child[0] == '.'))
            continue;
        bool directory = entry->d_type == DT_DIR;
        if (directories && !directory)
            continue;
        if (frame->count == capacity) {
            if (capacity > SIZE_MAX / sizeof(*frame->entries) / 2)
                errx(1, "directory listing size overflow");
            capacity = capacity ? capacity * 2 : 16;
            struct entry *replacement = realloc(frame->entries, capacity * sizeof(*frame->entries));
            if (!replacement)
                err(1, "directory listing");
            frame->entries = replacement;
        }
        char *copy = strdup(child);
        if (!copy)
            err(1, "directory entry");
        frame->entries[frame->count++] = (struct entry){copy, entry->d_ino, directory};
    }
    if (frame->count > 1)
        qsort(frame->entries, frame->count, sizeof(*frame->entries), compare_name);
    return frame;
}

static void print_entry(const struct frame *frame, const char *name, char **prefix,
                        size_t *capacity, bool last) {
    if (frame->depth >= *capacity) {
        size_t length = frame->depth + 1;
        char *replacement = realloc(*prefix, length);
        if (!replacement)
            err(1, "tree indentation");
        *prefix = replacement;
        *capacity = length;
    }
    /* Each ancestor leaves its own continuation flag in the shared prefix. */
    (*prefix)[frame->depth] = !last;
    for (size_t i = 0; i < frame->depth; ++i)
        fputs((*prefix)[i] ? "|   " : "    ", stdout);
    fputs(last ? "`-- " : "|-- ", stdout);
    for (const unsigned char *p = (const unsigned char *)name; *p; ++p) {
        if (*p < 32 || *p == 127)
            printf("\\x%02x", (unsigned)*p);
        else
            putchar(*p);
    }
    if (putchar('\n') == EOF || ferror(stdout))
        err(1, "stdout");
}

static void child_path(char **path, size_t *capacity, size_t parent_length, const char *name) {
    size_t length = strlen(name);
    bool slash = parent_length && (*path)[parent_length - 1] != '/';
    if (length >= SIZE_MAX - parent_length - slash)
        errx(1, "pathname length overflow");
    size_t needed = parent_length + slash + length + 1;
    if (needed > *capacity) {
        char *replacement = realloc(*path, needed);
        if (!replacement)
            err(1, "pathname");
        *path = replacement;
        *capacity = needed;
    }
    if (slash)
        (*path)[parent_length++] = '/';
    memcpy(*path + parent_length, name, length + 1);
}

static int walk(const char *path, bool hidden, bool directories, size_t depth) {
    int fd = open(path, O_RDONLY | O_DIRECTORY);
    if (fd < 0) {
        warn("%s", path);
        return 1;
    }
    struct stat identity;
    if (fstat(fd, &identity) < 0) {
        warn("%s", path);
        close(fd);
        return 1;
    }
    if (puts(path) == EOF)
        err(1, "stdout");
    int status = 0;
    char *pathname = strdup(path);
    if (!pathname)
        err(1, "pathname");
    size_t path_length = strlen(path), path_capacity = path_length + 1;
    struct frame *frame = read_directory(fd, NULL, path, hidden, directories,
                                         &identity, path_length, &status);
    char *prefix = NULL;
    size_t capacity = 0;
    while (frame) {
        if (frame->next == frame->count) {
            struct frame *parent = frame->parent;
            closedir(frame->dir);
            free(frame->entries);
            free(frame);
            frame = parent;
            continue;
        }
        struct entry entry = frame->entries[frame->next++];
        const char *name = entry.name;
        print_entry(frame, name, &prefix, &capacity, frame->next == frame->count);
        if (entry.directory && frame->depth + 1 < depth) {
            child_path(&pathname, &path_capacity, frame->path_length, name);
            int child = open(pathname, O_RDONLY | O_DIRECTORY);
            if (child < 0) {
                warn("%s", name);
                status = 1;
            } else if (fstat(child, &identity) < 0) {
                warn("%s", name);
                close(child);
                status = 1;
            } else if (identity.st_ino != entry.inode) {
                warnx("%s changed during traversal", name);
                close(child);
                status = 1;
            } else {
                struct frame *ancestor = frame;
                while (ancestor && (ancestor->identity.st_dev != identity.st_dev ||
                                   ancestor->identity.st_ino != identity.st_ino))
                    ancestor = ancestor->parent;
                if (ancestor) {
                    warnx("%s: directory cycle", name);
                    close(child);
                    status = 1;
                } else {
                    struct frame *next = read_directory(child, frame, name, hidden, directories,
                                                        &identity, strlen(pathname), &status);
                    if (next)
                        frame = next;
                }
            }
        }
        free(entry.name);
    }
    free(prefix);
    free(pathname);
    return status;
}

int main(int argc, char **argv) {
    bool hidden = false, directories = false;
    size_t depth = SIZE_MAX;
    int option;
    while ((option = getopt(argc, argv, "+adL:")) != -1) {
        switch (option) {
        case 'a': hidden = true; break;
        case 'd': directories = true; break;
        case 'L': {
            char *end;
            errno = 0;
            depth = strtoul(optarg, &end, 10);
            if (errno || optarg[0] < '0' || optarg[0] > '9' || *end || !depth)
                errx(2, "invalid depth: %s", optarg);
            break;
        }
        default: return 2;
        }
    }
    int status = 0;
    do {
        status |= walk(optind < argc ? argv[optind++] : ".", hidden, directories, depth);
    } while (optind < argc);
    return finish_output(status);
}
