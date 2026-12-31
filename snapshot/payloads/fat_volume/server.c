// Confined one-volume server for the VFS data-only FUSE protocol.
#include "disk.h"
#include "string.h"

enum {
    LOOKUP = 1, FORGET = 2, GETATTR = 3, SETATTR = 4, MKNOD = 8, MKDIR = 9,
    UNLINK = 10, RMDIR = 11, OPEN = 14, READ = 15,
    RELEASE = 18, INIT = 26, OPENDIR = 27, READDIR = 28, RELEASEDIR = 29,
    LOCAL_WRITE = 0x1000, LOCAL_RENAME = 0x1001, LOCAL_UNLINK_EXPECTED = 0x1002,
    INPUT_HEADER = 40, OUTPUT_HEADER = 16, ATTR_BYTES = 88, NAME_LIMIT = 255,
    DIRECTORY = 0040000, REGULAR = 0100000,
};

typedef struct Node Node;
struct Node {
    Node *next;
    Node *parent;
    char *name;
    uint64_t id;
    uint64_t references;
};

typedef struct Open Open;
struct Open {
    Open *next;
    Node *node;
    uint64_t id;
    uint64_t offset;
    bool directory;
    union { FIL file; DIR directory; } object;
};

static FATFS filesystem;
static bool ready;
static Node root = {.id = 1};
static Node *nodes;
static Open *opens;
static uint64_t next_open = 1;
static uint64_t next_backup;
static uint8_t input[FAT_MESSAGE_BYTES];
static uint8_t output[FAT_MESSAGE_BYTES];
static FILINFO info;
static const uint8_t zeroes[512];

static uint32_t get32(const void *bytes) {
    uint32_t value;
    memcpy(&value, bytes, sizeof value);
    return value;
}

static uint64_t get64(const void *bytes) {
    uint64_t value;
    memcpy(&value, bytes, sizeof value);
    return value;
}

static void put32(void *bytes, uint32_t value) { memcpy(bytes, &value, sizeof value); }
static void put64(void *bytes, uint64_t value) { memcpy(bytes, &value, sizeof value); }

static int failure(FRESULT result) {
    switch (result) {
    case FR_OK: return 0;
    case FR_NO_FILE: case FR_NO_PATH: return -2;
    case FR_INVALID_NAME: case FR_INVALID_PARAMETER: return -22;
    case FR_DENIED: return -13;
    case FR_EXIST: return -17;
    case FR_WRITE_PROTECTED: return -30;
    case FR_NO_FILESYSTEM: return -95;
    case FR_NOT_ENOUGH_CORE: return -12;
    case FR_TOO_MANY_OPEN_FILES: return -24;
    case FR_LOCKED: return -16;
    default: return -5;
    }
}

static Node *node_by_id(uint64_t id) {
    if (id == root.id) return &root;
    for (Node *node = nodes; node != NULL; node = node->next) {
        if (node->id == id) return node;
    }
    return NULL;
}

static Node *named_node(Node *parent, const char *name) {
    for (Node *node = nodes; node != NULL; node = node->next) {
        if (node->parent == parent && strcmp(node->name, name) == 0) return node;
    }
    return NULL;
}

static char *copy_name(const char *name) {
    size_t bytes = strlen(name) + 1;
    char *copy = volume_allocate(bytes);
    if (copy != NULL) memcpy(copy, name, bytes);
    return copy;
}

static void retain(Node *node) {
    if (node != &root) node->references++;
}

static void release(Node *node) {
    while (node != NULL && node != &root && --node->references == 0) {
        Node **at = &nodes;
        while (*at != node) at = &(*at)->next;
        *at = node->next;
        Node *parent = node->parent;
        volume_free(node->name);
        volume_free(node);
        node = parent;
    }
}

static uint64_t stable_node_id(const Node *parent, const char *name) {
    uint64_t hash = UINT64_C(0xcbf29ce484222325);
    uint64_t parent_id = parent->id;
    for (size_t i = 0; i < 8; i++) {
        hash ^= (parent_id >> (i * 8)) & 0xff;
        hash *= UINT64_C(0x100000001b3);
    }
    hash ^= 0xff;
    hash *= UINT64_C(0x100000001b3);
    for (const unsigned char *p = (const unsigned char *)name; *p; p++) {
        hash ^= *p;
        hash *= UINT64_C(0x100000001b3);
    }
    if (hash < 2) hash += 2;
    while (node_by_id(hash) != NULL) {
        hash++;
        if (hash < 2) hash = 2;
    }
    return hash;
}

static Node *remember(Node *parent, const char *name) {
    Node *node = named_node(parent, name);
    if (node == NULL) {
        node = volume_allocate(sizeof *node);
        if (node == NULL) return NULL;
        char *canonical = copy_name(name);
        if (canonical == NULL) {
            volume_free(node);
            return NULL;
        }
        *node = (Node){
            .next = nodes,
            .parent = parent,
            .name = canonical,
            .id = stable_node_id(parent, canonical),
        };
        nodes = node;
        retain(parent);
    }
    retain(node);
    return node;
}

static bool attached(const Node *node) {
    while (node != &root) {
        if (node == NULL) return false;
        node = node->parent;
    }
    return true;
}

// FatFs accepts backslashes and drive prefixes. Pass only one component
// at a time to the path builder to preserve the VFS name boundaries.
static const char *component(const uint8_t *bytes, size_t length, size_t *used) {
    size_t len = 0;
    for (; len < length && bytes[len]; len++) {
        if (bytes[len] < ' ' || bytes[len] == '/' || bytes[len] == '\\' || bytes[len] == ':')
            return NULL;
    }
    if (len == length || len == 0 || len > NAME_LIMIT ||
        (len == 1 && bytes[0] == '.') || (len == 2 && bytes[0] == '.' && bytes[1] == '.'))
        return NULL;
    *used = len + 1;
    return (const char *)bytes;
}

static bool native_name(const char *name) {
    size_t bytes = strlen(name) + 1;
    size_t used;
    return component((const uint8_t *)name, bytes, &used) != NULL && used == bytes;
}

static char *path_for(Node *node, const char *child) {
    size_t length = child == NULL ? 0 : strlen(child);
    for (Node *at = node; at != &root; at = at->parent) {
        size_t name = strlen(at->name);
        if (length > SIZE_MAX - name - 5) return NULL;
        length += name + (length != 0);
    }
    if (length > SIZE_MAX - 4) return NULL;
    char *path = volume_allocate(length + 4);
    if (path == NULL) return NULL;
    char *end = path + length + 3;
    *end = 0;
    if (child != NULL) {
        end -= strlen(child);
        memcpy(end, child, strlen(child));
    }
    for (Node *at = node; at != &root; at = at->parent) {
        if (end != path + length + 3) *--end = '/';
        size_t name = strlen(at->name);
        end -= name;
        memcpy(end, at->name, name);
    }
    memcpy(path, "0:/", 3);
    return path;
}

static uint32_t mode(const FILINFO *item) {
    if (item->fattrib & AM_DIR) return DIRECTORY | 0777;
    return REGULAR | (item->fattrib & AM_RDO ? 0444 : 0666);
}

static void attributes(uint8_t *out, uint64_t id, const FILINFO *item) {
    memset(out, 0, ATTR_BYTES);
    uint64_t stamp = volume_unpack_time(item->fdate, item->ftime);
    put64(out, id);
    put64(out + 8, (item->fattrib & AM_DIR) ? 0 : item->fsize);
    put64(out + 24, (uint64_t)INT64_MIN);
    put64(out + 32, stamp);
    put64(out + 40, (uint64_t)INT64_MIN);
    put32(out + 60, mode(item));
    put32(out + 64, 1);
    put32(out + 80, 512);
}

static FRESULT stat_node(Node *node) {
    if (node == &root) {
        memset(&info, 0, sizeof info);
        info.fattrib = AM_DIR;
        return FR_OK;
    }
    char *path = path_for(node, NULL);
    if (path == NULL) return FR_NOT_ENOUGH_CORE;
    FRESULT status = f_stat(path, &info);
    volume_free(path);
    return status;
}

static int lookup(Node *parent, uint32_t op, const uint8_t *body, size_t bytes, uint8_t *out) {
    size_t fixed = op == MKNOD ? 16 : op == MKDIR ? 8 : 0;
    size_t used;
    const char *name = bytes > fixed ? component(body + fixed, bytes - fixed, &used) : NULL;
    if (name == NULL || used != bytes - fixed) return -22;
#ifdef GULTALL_M45A_FS_TESTS
    if (op == LOOKUP && strcmp(name, ".m45a-stop-worker") == 0)
        gultall_exit_status(77);
#endif
    if (op != LOOKUP && volume_readonly()) return -30;
    char *path = path_for(parent, name);
    if (path == NULL) return -12;
    FRESULT status = FR_OK;
    if (op == MKDIR) {
        status = f_mkdir(path);
    } else if (op == MKNOD) {
        FIL file;
        status = f_open(&file, path, FA_WRITE | FA_CREATE_NEW);
        if (status == FR_OK) status = f_close(&file);
    }
    if (status == FR_OK) status = f_stat(path, &info);
    volume_free(path);
    if (status != FR_OK) return failure(status);
    if (!native_name(info.fname)) return -95;
    Node *node = remember(parent, info.fname);
    if (node == NULL) return -12;
    memset(out, 0, 40);
    put64(out, node->id);
    put64(out + 8, node->id);
    attributes(out + 40, node->id, &info);
    return 40 + ATTR_BYTES;
}

static bool file_in_use(Node *node) {
    if (node == NULL) return false;
    for (Open *entry = opens; entry != NULL; entry = entry->next) {
        if (entry->node == node && !entry->directory) return true;
    }
    return false;
}

static void detach_node(Node *node) {
    if (node != NULL) {
        Node *parent = node->parent;
        node->parent = NULL;
        release(parent);
    }
}

static int unlink_node(Node *parent, bool directory, const uint8_t *body, size_t bytes) {
    if (volume_readonly()) return -30;
    size_t used;
    const char *name = component(body, bytes, &used);
    if (name == NULL || bytes != used) return -22;
    char *path = path_for(parent, name);
    if (path == NULL) return -12;
    FRESULT status = f_stat(path, &info);
    int error = failure(status);
    if (status == FR_OK) {
        if (((info.fattrib & AM_DIR) != 0) != directory) {
            error = directory ? -20 : -21;
        } else {
            Node *removed = named_node(parent, info.fname);
            if (file_in_use(removed)) {
                error = -16;
            } else {
                status = f_unlink(path);
                error = directory && status == FR_DENIED ? -39 : failure(status);
                if (status == FR_OK) detach_node(removed);
            }
        }
    }
    volume_free(path);
    return error;
}

// Call immediately after a successful source stat, while info.fname
// still holds the canonical FAT name. A retained node pins its identity.
static bool matches_identity(Node *parent, Node *node, uint64_t expected) {
    return node != NULL ? node->id == expected
        : (node_by_id(expected) == NULL && stable_node_id(parent, info.fname) == expected);
}

static int unlink_expected_node(Node *parent, const uint8_t *body, size_t bytes) {
    if (volume_readonly()) return -30;
    if (bytes <= 16 || get64(body + 8) > 1) return -22;
    uint64_t expected_id = get64(body);
    bool directory = body[8] != 0;
    size_t used;
    const char *name = component(body + 16, bytes - 16, &used);
    if (name == NULL || bytes - 16 != used) return -22;
    char *path = path_for(parent, name);
    if (path == NULL) return -12;
    FRESULT status = f_stat(path, &info);
    int error = failure(status);
    if (status == FR_OK) {
        Node *removed = named_node(parent, info.fname);
        if (!matches_identity(parent, removed, expected_id)) {
            error = -116;
        } else if (((info.fattrib & AM_DIR) != 0) != directory) {
            error = directory ? -20 : -21;
        } else if (file_in_use(removed)) {
            error = -16;
        } else {
            status = f_unlink(path);
            error = directory && status == FR_DENIED ? -39 : failure(status);
            if (status == FR_OK) detach_node(removed);
        }
    }
    volume_free(path);
    return error;
}

static int empty_directory(const char *path) {
    DIR directory;
    FRESULT status = f_opendir(&directory, path);
    if (status != FR_OK) return failure(status);
    status = f_readdir(&directory, &info);
    int result = status == FR_OK && info.fname[0] ? -39 : failure(status);
    FRESULT closed = f_closedir(&directory);
    return result == 0 ? failure(closed) : result;
}

static int move_destination(Node *parent, const char *path, char **backup) {
    static const char hex[] = "0123456789abcdef";
    char leaf[] = "GULTALL-RENAME-0000000000000000.BAK";
    for (;;) {
        if (next_backup == UINT64_MAX) return -75;
        uint64_t token = next_backup++;
        for (size_t digit = 0; digit < 16; digit++) {
            leaf[sizeof("GULTALL-RENAME-") - 1 + 15 - digit] = hex[token & 15];
            token >>= 4;
        }
        char *candidate = path_for(parent, leaf);
        if (candidate == NULL) return -12;
        FRESULT status = f_stat(candidate, &info);
        if (status == FR_OK) status = FR_EXIST;
        else if (status == FR_NO_FILE) status = f_rename(path, candidate);
        if (status == FR_OK) {
            *backup = candidate;
            return 0;
        }
        volume_free(candidate);
        if (status != FR_EXIST) return failure(status);
    }
}

// A single worker excludes observers during all three FatFs operations.
// If moving the source fails, put the original destination back. In case
// of media failure during rollback, retain the backup for recovery.
static int replace_destination(
    Node *parent, const char *from, const char *to, bool source_directory, Node **replaced, bool *moved
) {
    FRESULT status = f_stat(to, &info);
    if (status != FR_OK) return failure(status);
    bool directory = (info.fattrib & AM_DIR) != 0;
    if (directory != source_directory) return directory ? -21 : -20;
    if (info.fattrib & AM_RDO) return -13;
    Node *node = named_node(parent, info.fname);
    if (file_in_use(node)) return -16;
    if (directory) {
        int error = empty_directory(to);
        if (error < 0) return error;
    }
    char *backup = NULL;
    int error = move_destination(parent, to, &backup);
    if (error < 0) return error;
#ifdef GULTALL_M45A_FS_TESTS
    const char *leaf = from;
    for (const char *at = from; *at; at++) {
        if (*at == '/') leaf = at + 1;
    }
    status = strcmp(leaf, ".m45a-fail-rename") == 0 ? FR_DENIED : f_rename(from, to);
#else
    status = f_rename(from, to);
#endif
    if (status != FR_OK) {
        FRESULT rollback = f_rename(backup, to);
        volume_free(backup);
        return rollback == FR_OK ? failure(status) : -5;
    }
    *replaced = node;
    *moved = true;
    FRESULT discarded = f_unlink(backup);
    volume_free(backup);
    return failure(discarded);
}

static int rename_node(Node *parent, const uint8_t *body, size_t bytes) {
    if (volume_readonly()) return -30;
    if (bytes <= 24 || get64(body + 8) > 7) return -22;
    bool require_directory = (body[8] & 1) != 0;
    bool no_replace = (body[8] & 2) != 0;
    bool match_source = (body[8] & 4) != 0;
    uint64_t expected = get64(body + 16);
    Node *target = node_by_id(get64(body));
    if (!attached(target)) return -2;
    size_t first, second;
    const char *old = component(body + 24, bytes - 24, &first);
    if (old == NULL) return -22;
    const char *name = component(body + 24 + first, bytes - 24 - first, &second);
    if (name == NULL || first + second + 24 != bytes) return -22;
    char *from = path_for(parent, old);
    char *to = path_for(target, name);
    char *new_name = volume_allocate(sizeof info.fname);
    int error = -12;
    if (from && to && new_name) {
        FRESULT status = f_stat(from, &info);
        error = failure(status);
        if (status == FR_OK) {
            Node *node = named_node(parent, info.fname);
            bool directory = (info.fattrib & AM_DIR) != 0;
            if (match_source && !matches_identity(parent, node, expected)) {
                error = -116;
                goto done;
            }
            if (require_directory && !directory) { error = -20; goto done; }
            if (file_in_use(node)) { error = -16; goto done; }
            for (Node *at = target; at != &root; at = at->parent) {
                if (at == node) { error = -22; goto done; }
            }
            // FatFs permits a rename onto the same directory entry.
            // NO_REPLACE must also reject that case and case-folded aliases.
            if (no_replace) {
                status = f_stat(to, &info);
                if (status != FR_NO_FILE) {
                    error = status == FR_OK ? -17 : failure(status);
                    goto done;
                }
            }
            status = f_rename(from, to);
            error = failure(status);
            Node *replaced = NULL;
            bool moved = status == FR_OK;
            if (!no_replace && status == FR_EXIST) {
                error = replace_destination(target, from, to, directory, &replaced, &moved);
            }
            if (moved) detach_node(replaced);
            if (moved && node != NULL) {
                const char *canonical = f_stat(to, &info) == FR_OK && native_name(info.fname)
                    ? info.fname : name;
                memcpy(new_name, canonical, strlen(canonical) + 1);
                retain(target);
                node->parent = target;
                release(parent);
                volume_free(node->name);
                node->name = new_name;
                new_name = NULL;
            }
        }
    }
done:
    volume_free(from);
    volume_free(to);
    volume_free(new_name);
    return error;
}

static Open *opened(Node *node, uint64_t id) {
    for (Open *entry = opens; entry != NULL; entry = entry->next) {
        if (entry->id == id && entry->node == node) return entry;
    }
    return NULL;
}

static int open_node(Node *node, bool directory, uint32_t flags, uint8_t *out) {
    if (flags > 1 || (directory && flags != 0)) return -22;
    if (flags == 1 && volume_readonly()) return -30;
    if (next_open == UINT64_MAX) return -75;
    FRESULT status = stat_node(node);
    if (status != FR_OK) return failure(status);
    if (((info.fattrib & AM_DIR) != 0) != directory) return directory ? -20 : -21;
    char *path = path_for(node, NULL);
    if (path == NULL) return -12;
    Open *entry = volume_allocate(sizeof *entry);
    if (entry == NULL) {
        volume_free(path);
        return -12;
    }
    status = directory ? f_opendir(&entry->object.directory, path) :
        f_open(&entry->object.file, path, flags == 0 ? FA_READ : FA_WRITE);
    volume_free(path);
    if (status != FR_OK) {
        volume_free(entry);
        return failure(status);
    }
    retain(node);
    entry->node = node;
    entry->id = next_open++;
    entry->offset = 0;
    entry->directory = directory;
    entry->next = opens;
    opens = entry;
    put64(out, entry->id);
    put64(out + 8, 0);
    return 16;
}

static int close_node(Open *entry, bool directory) {
    if (entry == NULL || entry->directory != directory) return -22;
    FRESULT status = directory ? f_closedir(&entry->object.directory) : f_close(&entry->object.file);
    Open **at = &opens;
    while (*at != entry) at = &(*at)->next;
    *at = entry->next;
    release(entry->node);
    volume_free(entry);
    return failure(status);
}

static int directory_entry(Open *entry, uint64_t offset, size_t capacity, uint8_t *out) {
    if (offset < entry->offset) {
        FRESULT status = f_rewinddir(&entry->object.directory);
        if (status != FR_OK) return failure(status);
        entry->offset = 0;
    }
    for (;;) {
        FRESULT status = f_readdir(&entry->object.directory, &info);
        if (status != FR_OK) return failure(status);
        if (!info.fname[0]) return 0;
        size_t len = strlen(info.fname);
        uint64_t next = ++entry->offset;
        if (next <= offset || !native_name(info.fname)) continue;
        size_t record = (24 + len + 7) & ~(size_t)7;
        if (capacity < record) return -22;
        memset(out, 0, record);
        put64(out, 1);
        put64(out + 8, next);
        put32(out + 16, (uint32_t)len);
        put32(out + 20, (info.fattrib & AM_DIR) ? 4 : 8);
        memcpy(out + 24, info.fname, len);
        return (int)record;
    }
}

// FatFs may allocate unwritten clusters when seeking past EOF. Extend with
// explicit zero writes so the new file range never exposes previous contents.
static int seek_write(FIL *file, uint64_t offset) {
    if ((filesystem.fs_type != FS_EXFAT && offset > UINT32_MAX) || offset > INT64_MAX)
        return -27;
    if (offset <= f_size(file)) return failure(f_lseek(file, offset));
    FRESULT status = f_lseek(file, f_size(file));
    if (status != FR_OK) return failure(status);
    while (f_tell(file) < offset) {
        uint64_t remaining = offset - f_tell(file);
        UINT requested = remaining < sizeof zeroes ? (UINT)remaining : sizeof zeroes;
        UINT written = 0;
        status = f_write(file, zeroes, requested, &written);
        if (status != FR_OK || written < requested) return status == FR_OK ? -28 : failure(status);
    }
    return 0;
}

static int file_io(Open *entry, uint32_t op, const uint8_t *body, size_t bytes, uint8_t *out) {
    if (entry == NULL || bytes != 40) return -22;
    uint64_t offset = get64(body + 8);
    uint32_t count = get32(body + 16);
    if (count > FAT_MESSAGE_BYTES - OUTPUT_HEADER) return -22;
    if (op == READDIR) return entry->directory ? directory_entry(entry, offset, count, out) : -20;
    if (entry->directory) return -21;
    FIL *file = &entry->object.file;
    if (offset >= f_size(file)) return 0;
    UINT actual = 0;
    FRESULT status = f_lseek(file, offset);
    if (status == FR_OK) status = f_read(file, out, count, &actual);
    return status == FR_OK ? (int)actual : failure(status);
}

static int write_node(Node *node, const uint8_t *body, size_t bytes, uint8_t *out) {
    if (volume_readonly()) return -30;
    if (bytes < 8 || bytes > 8 + FAT_LOCAL_TRANSFER) return -22;
    char *path = path_for(node, NULL);
    if (path == NULL) return -12;
    FIL file;
    FRESULT status = f_open(&file, path, FA_WRITE);
    volume_free(path);
    if (status != FR_OK) return failure(status);
    uint64_t offset = get64(body);
    if (offset == UINT64_MAX) offset = f_size(&file);
    uint64_t maximum = filesystem.fs_type == FS_EXFAT ? INT64_MAX : UINT32_MAX;
    UINT count = (UINT)(bytes - 8);
    UINT actual = 0;
    int error = offset > maximum || count > maximum - offset ? -27 : seek_write(&file, offset);
    if (error == 0) error = failure(f_write(&file, body + 8, count, &actual));
    int closed = failure(f_close(&file));
    if (error == 0) error = closed;
    if (error != 0) return error;
    if (actual == 0 && count != 0) return -28;
    memset(out, 0, 8);
    put32(out, actual);
    return 8;
}

static int setattr(Node *node, const uint8_t *body, size_t bytes, uint8_t *out) {
    if (volume_readonly()) return -30;
    if (bytes != 88 || node == &root) return -22;
    uint32_t valid = get32(body);
    if (valid & ~((1u << 3) | (1u << 5))) return -95;
    char *path = path_for(node, NULL);
    if (path == NULL) return -12;
    int error = 0;
    if (valid & (1u << 3)) {
        FIL file;
        FRESULT status = f_open(&file, path, FA_WRITE);
        error = failure(status);
        if (status == FR_OK) {
            error = seek_write(&file, get64(body + 16));
            if (error == 0) error = failure(f_truncate(&file));
            int closed = failure(f_close(&file));
            if (error == 0) error = closed;
        }
    }
    if (error == 0 && (valid & (1u << 5))) {
        DWORD stamp = volume_pack_time((int64_t)get64(body + 40));
        info.fdate = (WORD)(stamp >> 16);
        info.ftime = (WORD)stamp;
        error = failure(f_utime(path, &info));
    }
    volume_free(path);
    if (error < 0) return error;
    error = failure(stat_node(node));
    if (error < 0) return error;
    memset(out, 0, 16);
    attributes(out + 16, node->id, &info);
    return 16 + ATTR_BYTES;
}

static int dispatch(uint32_t op, uint64_t id, const uint8_t *body, size_t bytes, uint8_t *out) {
    if (op == INIT) {
        if (bytes != 16 || get32(body) != 7 || get32(body + 4) < 31 || ready)
            return -22;
        if (!volume_geometry()) return -5;
#ifdef GULTALL_M45A_FS_TESTS
        if (!volume_isolation_check()) return -5;
#endif
        FRESULT status = f_mount(&filesystem, "0:", 1);
        if (status != FR_OK) return failure(status);
        if (filesystem.fs_type != FS_FAT32 && filesystem.fs_type != FS_EXFAT) return -95;
        ready = true;
        memset(out, 0, 64);
        put32(out, 7);
        put32(out + 4, 31);
        put32(out + 20, FAT_LOCAL_TRANSFER);
        return 64;
    }
    if (!ready) return -5;
    Node *node = node_by_id(id);
    if (node == NULL) return -2;
    if (op == FORGET) {
        if (bytes == 8 && node != &root && get64(body) == 1) release(node);
        return 0;
    }
    if (op == RELEASE || op == RELEASEDIR)
        return bytes == 24 ? close_node(opened(node, get64(body)), op == RELEASEDIR) : -22;
    if (!attached(node)) return -2;
    switch (op) {
    case LOOKUP: case MKNOD: case MKDIR:
        return lookup(node, op, body, bytes, out);
    case UNLINK: case RMDIR:
        return unlink_node(node, op == RMDIR, body, bytes);
    case LOCAL_UNLINK_EXPECTED:
        return unlink_expected_node(node, body, bytes);
    case LOCAL_RENAME:
        return rename_node(node, body, bytes);
    case GETATTR: {
        if (bytes != 16) return -22;
        int error = failure(stat_node(node));
        if (error < 0) return error;
        memset(out, 0, 16);
        attributes(out + 16, id, &info);
        return 16 + ATTR_BYTES;
    }
    case SETATTR:
        return setattr(node, body, bytes, out);
    case OPEN: case OPENDIR:
        return bytes == 8 ? open_node(node, op == OPENDIR, get32(body), out) : -22;
    case LOCAL_WRITE:
        return write_node(node, body, bytes, out);
    case READ: case READDIR:
        return bytes >= 8 ? file_io(opened(node, get64(body)), op, body, bytes, out) : -22;
    default:
        return -38;
    }
}

int payload_main(const gultall_startup *startup) {
    (void)startup;
    for (;;) {
        int64_t count = volume_call(GULTALL_VOLUME_RECEIVE, 0, input, sizeof input);
        if (count < INPUT_HEADER || (uint64_t)count > sizeof input || get32(input) != count)
            return 1;
        uint32_t op = get32(input + 4);
        int result = dispatch(
            op, get64(input + 16), input + INPUT_HEADER, count - INPUT_HEADER, output + OUTPUT_HEADER);
        if (op == FORGET) continue;
        put32(output, OUTPUT_HEADER + (result > 0 ? (uint32_t)result : 0));
        put32(output + 4, result < 0 ? (uint32_t)result : 0);
        put64(output + 8, get64(input + 8));
        if (volume_call(GULTALL_VOLUME_REPLY, 0, output, get32(output)) != 0)
            return 1;
    }
}
