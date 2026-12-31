#include "input.h"
#include "native_file.h"
#include <dirent.h>
#include <sys/stat.h>

enum { BLOCK = 512, NAME = 100, PREFIX = 155 };

struct header {
    char name[NAME], mode[8], uid[8], gid[8], size[12], time[12], checksum[8], type;
    char link[100], magic[6], version[2], user[32], group[32];
    char major[8], minor[8], prefix[PREFIX], padding[12];
};
_Static_assert(sizeof(struct header) == BLOCK, "ustar block");

static bool write_exact(FILE *output, const void *bytes, size_t length) {
    return fwrite(bytes, 1, length, output) == length;
}

static bool spill(FILE *input, FILE *output, uint64_t length) {
    char buffer[8192];
    while (length) {
        size_t chunk = length < sizeof(buffer) ? (size_t)length : sizeof(buffer);
        if (fread(buffer, 1, chunk, input) != chunk ||
            (output && !write_exact(output, buffer, chunk)))
            return false;
        length -= chunk;
    }
    return true;
}

static bool pack_number(char *field, size_t size, uint64_t number) {
    return snprintf(field, size, "%0*llo", (int)size - 1, (unsigned long long)number)
        == (int)size - 1;
}

static bool unpack_number(const char *field, size_t length, uint64_t *value) {
    size_t i = 0;
    while (i < length && field[i] == ' ')
        i++;
    uint64_t result = 0;
    for (; i < length && field[i] >= '0' && field[i] <= '7'; i++) {
        if (result > UINT64_MAX / 8)
            return false;
        result = result * 8 + (unsigned)(field[i] - '0');
    }
    for (; i < length; i++)
        if (field[i] && field[i] != ' ')
            return false;
    *value = result;
    return true;
}

static unsigned checksum(const struct header *header) {
    const unsigned char *bytes = (const unsigned char *)header;
    unsigned sum = 0;
    for (size_t i = 0; i < BLOCK; i++) {
        size_t field = offsetof(struct header, checksum);
        sum += i >= field && i < field + sizeof(header->checksum) ? ' ' : bytes[i];
    }
    return sum;
}

/* Root-relative names with ordinary components are the only archive paths.
 * Accept the conventional leading dot components and directory slash. */
static bool normalize(char *path) {
    if (*path == '/')
        return false;
    char *out = path;
    for (char *at = path; *at;) {
        char *end = strchr(at, '/');
        size_t length = end ? (size_t)(end - at) : strlen(at);
        if (length == 2 && !memcmp(at, "..", 2))
            return false;
        if (length && !(length == 1 && *at == '.')) {
            if (out != path)
                *out++ = '/';
            memmove(out, at, length);
            out += length;
        }
        if (!end)
            break;
        at = end + 1;
    }
    *out = '\0';
    return true;
}

static bool build_header(struct header *header, const char *name, const struct stat *info) {
    size_t length = strlen(name);
    if (length > NAME) {
        const char *split = name + length - NAME - 1;
        for (; *split && *split != '/'; split++)
            ;
        if (!*split || split == name || split - name > PREFIX || !split[1])
            return false;
        memcpy(header->prefix, name, split - name);
        name = split + 1;
        length = strlen(name);
    }
    memcpy(header->name, name, length);
    memcpy(header->magic, "ustar", 6);
    memcpy(header->version, "00", 2);
    header->type = S_ISDIR(info->st_mode) ? '5' : '0';
    if (!pack_number(header->size, sizeof(header->size), S_ISDIR(info->st_mode) ? 0 : info->st_size) ||
        !pack_number(header->mode, sizeof(header->mode), info->st_mode & 0777) ||
        !pack_number(header->uid, sizeof(header->uid), 0) ||
        !pack_number(header->gid, sizeof(header->gid), 0) ||
        !pack_number(header->time, sizeof(header->time), info->st_mtime < 0 ? 0 : info->st_mtime))
        return false;
    unsigned sum = checksum(header);
    header->checksum[7] = ' ';
    return pack_number(header->checksum, 7, sum);
}

struct frame {
    struct frame *parent;
    DIR *directory;
    char *name;
    dev_t device;
    ino_t inode;
};

static bool write_entry(FILE *output, const struct stat *archive, struct frame **parent, char *name) {
    struct stat info;
    if (lstat(*name ? name : ".", &info)) {
        warn("%s", name);
        return false;
    }
    struct header header = {0};
    if (!S_ISDIR(info.st_mode) && !S_ISREG(info.st_mode)) {
        warnx("%s: unsupported file type", name);
        return false;
    }
    if (S_ISREG(info.st_mode)) {
        FILE *file = fopen(name, "rb");
        if (!file) {
            warn("%s", name);
            return false;
        }
        bool ok = !fstat(fileno(file), &info) && S_ISREG(info.st_mode) &&
            !(info.st_dev == archive->st_dev && info.st_ino == archive->st_ino) &&
            build_header(&header, name, &info) && write_exact(output, &header, BLOCK) &&
            spill(file, output, info.st_size);
        if (fclose(file) == EOF)
            ok = false;
        static const char zeros[BLOCK];
        if (!ok || !write_exact(output, zeros, (BLOCK - info.st_size % BLOCK) % BLOCK)) {
            warnx("%s: cannot archive file", name);
            return false;
        }
        return true;
    }

    DIR *directory = opendir(*name ? name : ".");
    if (!directory) {
        warn("%s", name);
        return false;
    }
    struct stat opened;
    bool ok = !fstat(dirfd(directory), &opened) &&
        opened.st_dev == info.st_dev && opened.st_ino == info.st_ino;
    for (struct frame *ancestor = *parent; ancestor; ancestor = ancestor->parent)
        if (info.st_dev == ancestor->device && info.st_ino == ancestor->inode)
            ok = false;
    if (ok && *name)
        ok = build_header(&header, name, &info) && write_exact(output, &header, BLOCK);
    struct frame *frame = ok ? malloc(sizeof(*frame)) : NULL;
    if (!frame) {
        closedir(directory);
        warnx("%s: cannot archive directory", *name ? name : ".");
        return false;
    }
    *frame = (struct frame){*parent, directory, name, info.st_dev, info.st_ino};
    *parent = frame;
    return true;
}

static bool create(FILE *out, const struct stat *archive, char *const *paths) {
    for (; *paths; paths++) {
        struct frame *frame = NULL;
        char *name = strdup(*paths);
        if (!name)
            err(1, "path");
        bool ok = normalize(name) && write_entry(out, archive, &frame, name);
        if (!frame)
            free(name);
        while (ok && frame) {
            errno = 0;
            struct dirent *entry = readdir(frame->directory);
            if (!entry) {
                ok = !errno;
                struct frame *done = frame;
                frame = frame->parent;
                if (closedir(done->directory))
                    ok = false;
                free(done->name);
                free(done);
                continue;
            }
            if (!strcmp(entry->d_name, ".") || !strcmp(entry->d_name, ".."))
                continue;
            if (asprintf(&name, "%s%s%s", frame->name, *frame->name ? "/" : "", entry->d_name) < 0)
                err(1, "path");
            struct frame *previous = frame;
            ok = write_entry(out, archive, &frame, name);
            if (frame == previous)
                free(name);
        }
        while (frame) {
            struct frame *done = frame;
            frame = frame->parent;
            closedir(done->directory);
            free(done->name);
            free(done);
        }
        if (!ok)
            return false;
    }
    static const char end[BLOCK * 2];
    return write_exact(out, end, sizeof(end));
}

/* Extraction retains exclusive directory handles. Only a handle created by
 * this invocation or the selected extraction root can become a parent.
 * A later rename or symlink publication cannot redirect a child open. */
struct directory {
    struct directory *next, *children;
    uint64_t handle;
    char name[];
};

static struct directory *subdir(struct directory *parent, const char *leaf) {
    for (struct directory *child = parent->children; child; child = child->next)
        if (!strcmp(leaf, child->name))
            return child;
    struct directory *child = malloc(sizeof(*child) + strlen(leaf) + 1);
    if (!child)
        return NULL;
    int64_t handle = native_create_child(parent->handle, leaf, true);
    if (handle < 0) {
        free(child);
        return NULL;
    }
    child->handle = handle;
    child->children = NULL;
    child->next = parent->children;
    strcpy(child->name, leaf);
    parent->children = child;
    return child;
}

static void close_tree(struct directory *parent) {
    while (parent->children) {
        struct directory *child = parent->children;
        parent->children = child->next;
        close_tree(child);
        gultall_handle_close(child->handle);
        free(child);
    }
}

static bool unpack_entry(FILE *input, char *path, struct directory *root,
                         bool directory, uint64_t size) {
    char *name = path;
    for (char *slash; (slash = strchr(name, '/')); name = slash + 1) {
        *slash = '\0';
        root = subdir(root, name);
        *slash = '/';
        if (!root)
            return false;
    }
    if (directory)
        return subdir(root, name) != NULL;
    int64_t handle = native_create_child(root->handle, name, false);
    if (handle < 0)
        return false;
    struct native_stream stream = {(uint64_t)handle, 0};
    FILE *output = native_output(&stream);
    bool ok = output && spill(input, output, size);
    if (output && fclose(output) == EOF)
        ok = false;
    if (!ok) {
        int saved = ferror(input) ? EIO : errno;
        if (native_remove(handle))
            warn("cannot remove incomplete %s", path);
        errno = saved ? saved : EIO;
    }
    gultall_handle_close(handle);
    return ok;
}

static bool consume(FILE *input, struct directory *root) {
    const struct header blank = {0};
    struct header header;
    while (fread(&header, 1, BLOCK, input) == BLOCK) {
        if (!memcmp(&header, &blank, BLOCK))
            return fread(&header, 1, BLOCK, input) == BLOCK && !memcmp(&header, &blank, BLOCK);
        uint64_t expected, size;
        if (!unpack_number(header.checksum, sizeof(header.checksum), &expected) ||
            checksum(&header) != expected || memcmp(header.magic, "ustar", 5) ||
            !unpack_number(header.size, sizeof(header.size), &size))
            return false;
        char path[PREFIX + NAME + 2];
        snprintf(path, sizeof(path), "%.*s%s%.*s", PREFIX, header.prefix, *header.prefix ? "/" : "",
                 NAME, header.name);
        bool directory = header.type == '5';
        if (!normalize(path) || (!*path && !directory) || (directory && size)) {
            warnx("invalid archive path or directory: %s", path);
            return false;
        }
        if (!root) {
            if (puts(*path ? path : ".") == EOF || !spill(input, NULL, size))
                return false;
        } else if ((header.type != '0' && header.type != '\0' && !directory) ||
                   (*path && !unpack_entry(input, path, root, directory, size))) {
            warnx("cannot extract %s", path);
            return false;
        }
        if (!spill(input, NULL, (BLOCK - size % BLOCK) % BLOCK))
            return false;
    }
    return false;
}

int main(int argc, char **argv) {
    int mode = 0;
    const char *path = "-", *directory = NULL;
    int option;
    if (argc > 1 && argv[1][0] != '-' && argv[1][0] &&
        strspn(argv[1], "cxtfC") == strlen(argv[1])) {
        if (asprintf(&argv[1], "-%s", argv[1]) < 0)
            err(1, "options");
    }
    while ((option = getopt(argc, argv, "+cxtf:C:")) != -1) {
        switch (option) {
        case 'c': case 'x': case 't':
            if (mode)
                errx(1, "choose exactly one tar operation");
            mode = option;
            break;
        case 'f': path = optarg; break;
        case 'C': directory = optarg; break;
        default: return 1;
        }
    }
    if (!mode || (mode == 'c' ? optind == argc : optind != argc))
        errx(1, "usage: tar -c|-x|-t [-f archive] [-C directory] [file ...]");
    if (!strcmp(path, "-") && mode != 'c' && isatty(STDIN_FILENO))
        errx(1, "a tar archive requires byte input from a file or pipe");
    bool standard = !strcmp(path, "-");
    FILE *file = mode == 'c' ? stdout : stdin;
    int64_t archive = -1;
    struct native_stream stream;
    struct stat identity = {0};
    if (mode == 'c' && !standard) {
        archive = native_open(path, GULTALL_FS_CREATE, GULTALL_FS_WRITE | GULTALL_FS_METADATA);
        if (archive < 0)
            err(1, "%s", path);
        gultall_fs_metadata metadata;
        if (native_stat(archive, &metadata)) {
            warn("%s", path);
            file = NULL;
        } else {
            identity.st_dev = metadata.instance;
            identity.st_ino = metadata.inode;
            stream = (struct native_stream){(uint64_t)archive, 0};
            file = native_output(&stream);
            if (!file)
                warn("%s", path);
        }
    } else if (mode == 'c') {
        fstat(STDOUT_FILENO, &identity);
    } else if (!standard) {
        file = fopen(path, "rb");
        if (!file)
            err(1, "%s", path);
    }
    bool ok = false;
    if (directory && chdir(directory)) {
        warn("%s", directory);
    } else if (file && mode == 'c') {
        ok = create(file, &identity, argv + optind);
    } else if (file && mode == 't') {
        ok = consume(file, NULL);
    } else if (file) {
        int64_t handle = native_open(".", GULTALL_FS_DIRECTORY | GULTALL_FS_HOSTED_CURSOR, 0);
        if (handle < 0) {
            warn("extraction directory");
        } else {
            struct directory root = {.handle = handle};
            ok = consume(file, &root);
            close_tree(&root);
            gultall_handle_close(handle);
        }
    }
    if (!standard && file && fclose(file) == EOF)
        ok = false;
    if (archive >= 0) {
        if (!ok && native_remove(archive))
            warn("cannot remove incomplete %s", path);
        gultall_handle_close(archive);
    }
    if (!ok)
        warnx("tar: archive operation failed");
    return finish_output(!ok);
}
