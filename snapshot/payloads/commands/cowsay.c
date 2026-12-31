#include "common.h"
#include "stdin.h"
#include "../lib/environment.h"

static const char system_cows[] = "/usr/share/cowsay/cows";

/* The renderer borrows all inputs until it returns. Its synchronous sink copies
 * bytes into the command's native stdout buffer. */
extern int cowsay_render(const unsigned char *, size_t, const unsigned char *, size_t,
                         size_t, const char *, const char *);

bool cowsay_write(const unsigned char *bytes, size_t length) {
    return put(bytes, length);
}

static const char *cowpath(const gultall_startup *startup) {
    const char *const *env = gultall_environment_strings(startup);
    for (uint64_t index = 0; index < gultall_environment_count(startup); ++index) {
        if (gultall_env_matches((const unsigned char *)env[index], "COWPATH", 7))
            return env[index] + 8;
    }
    return "";
}

typedef struct {
    const char *next;
    bool defaults;
} cow_directories;

static uint64_t next_directory(cow_directories *dirs, const char **directory) {
    while (*dirs->next) {
        *directory = dirs->next;
        while (*dirs->next && *dirs->next != ':') ++dirs->next;
        uint64_t length = (uint64_t)(dirs->next - *directory);
        if (*dirs->next) ++dirs->next;
        if (length) return length;
    }
    if (!dirs->defaults) return 0;
    dirs->defaults = false;
    *directory = system_cows;
    return sizeof system_cows - 1;
}

static bool cow_extension(const unsigned char *name, uint64_t length) {
    return length > 4 && name[length - 4] == '.' && name[length - 3] == 'c' &&
        name[length - 2] == 'o' && name[length - 1] == 'w';
}

static int64_t open_cow(cow_directories dirs, const char *name) {
    uint64_t name_length = user_strlen(name);
    if (!name_length) return -22;
    for (const char *byte = name; *byte; ++byte) {
        if (*byte == '/') return open_path(name, 0, GULTALL_FS_READ | GULTALL_FS_METADATA);
    }
    user_buffer path = {0};
    const char *directory;
    int64_t handle = -2;
    for (uint64_t length; (length = next_directory(&dirs, &directory));) {
        path.length = 0;
        if (!user_append(&path, directory, length) || !user_append(&path, "/", 1) ||
            !user_append(&path, name, name_length) ||
            (!cow_extension((const unsigned char *)name, name_length) &&
                !user_append(&path, ".cow", 4))) {
            handle = -12;
            break;
        }
        handle = open_counted_path((const char *)path.data, path.length, 0,
                                   GULTALL_FS_READ | GULTALL_FS_METADATA);
        if (handle != -2) break;
    }
    user_free(&path);
    return handle;
}

static int64_t read_cow(cow_directories dirs, const char *name, user_buffer *art) {
    int64_t handle = open_cow(dirs, name);
    if (handle < 0) return handle;
    gultall_fs_metadata info;
    int64_t result = metadata(handle, &info);
    if (result >= 0 && info.kind != GULTALL_FS_FILE_KIND) result = -22;
    while (!result) {
        unsigned char chunk[1024];
        result = io(29, handle, chunk, sizeof chunk, art->length);
        if (result <= 0) break;
        result = user_append(art, chunk, (uint64_t)result) ? 0 : -12;
    }
    gultall_handle_close(handle);
    return result;
}

static bool printable(const unsigned char *bytes, uint64_t length) {
    for (uint64_t index = 0; index < length; ++index) {
        if (bytes[index] < ' ' || bytes[index] > '~') return false;
    }
    return true;
}

static int64_t list_directory(uint64_t handle, user_buffer *name) {
    uint64_t cookie = 0;
    for (;;) {
        gultall_fs_entry entry;
        gultall_fs_enumerate_desc desc = {
            64, 1, 0, handle, cookie, PTR(name->data), name->capacity, PTR(&entry)
        };
        int64_t result = gultall_fs_enumerate(PTR(&desc));
        if (result == -34) {
            if (name->capacity > UINT64_MAX / 2 || !user_grow(name, name->capacity * 2))
                return -12;
            continue;
        }
        if (result <= 0) return result;
        cookie = entry.next_cookie;
        if (entry.kind == GULTALL_FS_FILE_KIND && entry.name_bytes <= name->capacity &&
            cow_extension(name->data, entry.name_bytes) && printable(name->data, entry.name_bytes) &&
            (!put(name->data, entry.name_bytes - 4) || !text("\n")))
            return -5;
    }
}

static int list_cows(cow_directories dirs) {
    user_buffer name = {0};
    int64_t result = user_grow(&name, 4096) ? 0 : -12;
    const char *directory;
    for (uint64_t length; !result && (length = next_directory(&dirs, &directory));) {
        int64_t handle = open_counted_path(directory, length, GULTALL_FS_DIRECTORY,
                                           GULTALL_FS_ENUMERATE);
        if (handle == -2) continue;
        if (handle < 0) {
            result = handle;
        } else {
            result = list_directory(handle, &name);
            gultall_handle_close(handle);
        }
    }
    user_free(&name);
    return finish(result < 0 ? error("cowsay", "listing cowfiles", result) : 0);
}

static bool append_message(user_buffer *message, const unsigned char *raw, uint64_t length,
                           unsigned *column) {
    const unsigned char *start = raw;
    for (uint64_t index = 0; index < length; ++index) {
        const unsigned char *byte = raw + index;
        if (*byte == '\t') {
            if (!user_append(message, start, (uint64_t)(byte - start)) ||
                !user_append(message, "        ", 8 - *column)) return false;
            start = byte + 1;
            *column = 0;
        } else {
            *column = *byte == '\n' ? 0 : (*column + 1) % 8;
        }
    }
    return user_append(message, start, (uint64_t)(raw + length - start));
}

static int64_t read_message(const gultall_startup *startup, user_buffer *message) {
    unsigned column = 0;
    if (startup->argc > 1) {
        const char *const *args = (const void *)startup->argv;
        for (uint64_t index = 1; index < startup->argc; ++index) {
            if ((index != 1 && !append_message(message, (const unsigned char *)" ", 1, &column)) ||
                !append_message(message, (const unsigned char *)args[index],
                                user_strlen(args[index]), &column)) return -12;
        }
        return 0;
    }
    for (;;) {
        unsigned char chunk[1024];
        int64_t count = command_stdin(chunk, sizeof chunk);
        if (count <= 0) {
            command_stdin_close();
            return count;
        }
        if (!append_message(message, chunk, (uint64_t)count, &column)) {
            command_stdin_close();
            return -12;
        }
    }
}

int payload_main(const gultall_startup *startup) {
    cow_directories dirs = {cowpath(startup), true};
    if (command_get(&native_command_result, "list")->count) {
        if (startup->argc > 1) return usage("cowsay -l");
        return list_cows(dirs);
    }

    const char *name = command_get(&native_command_result, "cowfile")->value;
    const char *eyes = command_get(&native_command_result, "eyes")->value;
    const char *tongue = command_get(&native_command_result, "tongue")->value;
    uint64_t width;
    if (!command_u64(command_get(&native_command_result, "width")->value, &width) || !width)
        return usage("cowsay -W requires a positive width");
    if (command_get(&native_command_result, "no-wrap")->count) width = 0;
    if (user_strlen(eyes) != 2 || !printable((const unsigned char *)eyes, 2) ||
        user_strlen(tongue) != 2 || !printable((const unsigned char *)tongue, 2))
        return usage("cowsay -e and -T each require two printable ASCII characters");

    user_buffer art = {0}, message = {0};
    const char *detail = printable((const unsigned char *)name, user_strlen(name)) ? name : "cowfile";
    int64_t result = read_cow(dirs, name, &art);
    if (!result) {
        result = read_message(startup, &message);
        if (result) {
            detail = "message input";
        } else {
            result = cowsay_render(art.data, art.length, message.data, message.length,
                                   width, eyes, tongue);
            if (result == -74) detail = "unsupported or malformed cowfile";
            if (result == -22) detail = "message must be ASCII text";
            if (result == -5) detail = "output";
        }
    }
    user_free(&message);
    user_free(&art);
    return finish(result < 0 ? error("cowsay", detail, result) : 0);
}
