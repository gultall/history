/* Toybox 0.8.12 toys/other/which.c and lib/lib.c PATH search.
 * Copyright 2006 Rob Landley <rob@landley.net>
 */
#include "gultall.h"
#include "../../payloads/lib/command_lookup.h"

static int64_t executable_format(gultall_posix_file *file) {
    unsigned char bytes[64];
    size_t count = 0;
    while (count < sizeof bytes) {
        int64_t result = gultall_posix_read(file, bytes + count, sizeof bytes - count);
        if (result < 0) return result;
        if (!result) break;
        count += result;
    }
    if (count >= 2 && bytes[0] == '#' && bytes[1] == '!') return 1;
    if (count != sizeof bytes) return 0;
    static const unsigned char ident[] = {127, 'E', 'L', 'F', 2, 1, 1};
    static const unsigned char machine[] = {0, 62, 0, 1, 0, 0, 0};
    static const unsigned char shape[] = {0, 0, 0, 0, 64, 0, 56, 0};
    if (bytes_compare(bytes, sizeof ident, ident, sizeof ident, false) ||
        (bytes[16] != 2 && bytes[16] != 3) ||
        (bytes[7] != 0 && (bytes[7] != 3 || bytes[16] != 3)) || bytes[8] != 0 ||
        bytes_compare(bytes + 17, sizeof machine, machine, sizeof machine, false) ||
        bytes_compare(bytes + 48, sizeof shape, shape, sizeof shape, false)) return 0;
    gultall_fs_metadata st;
    int64_t result = metadata(file->handle, &st);
    if (result < 0) return result;
    uint64_t offset;
    memcpy(&offset, bytes + 32, sizeof offset);
    unsigned programs = bytes[56] | (unsigned)bytes[57] << 8;
    if (!programs || programs == 65535 || offset > st.bytes || programs * 56u > st.bytes - offset)
        return 0;
    if (bytes[16] == 2) return 1;
    file->offset = offset;
    for (unsigned i = 0; i < programs; ++i) {
        unsigned char program[56];
        result = gultall_posix_read(file, program, sizeof program);
        if (result < 0) return result;
        if (result != sizeof program) return 0;
        uint32_t type;
        memcpy(&type, program, sizeof type);
        if (type == 3) {
            uint64_t start, length;
            memcpy(&start, program + 8, sizeof start);
            memcpy(&length, program + 32, sizeof length);
            return length > 1 && start <= st.bytes && length <= st.bytes - start;
        }
    }
    return 0;
}

static int64_t executable(const char *path) {
    gultall_posix_file file;
    int64_t result = gultall_posix_open(path, GULTALL_POSIX_RDONLY, &file);
    if (result < 0) return result;
    result = executable_format(&file);
    gultall_posix_close(&file);
    return result;
}

static int64_t working_directory(user_buffer *directory) {
    for (;;) {
        if (directory->capacity > UINT64_MAX / 2 ||
            !user_grow(directory, directory->capacity ? directory->capacity * 2 : 4096)) return -12;
        int64_t result = gultall_posix_getcwd((char *)directory->data, directory->capacity);
        if (result == -34) continue;
        if (result >= 0) directory->length = result;
        return result;
    }
}

int payload_main(const gultall_startup *startup) {
    const char *const *argv = (const void *)startup->argv;
    const char *search = NULL;
    const char *const *env = gultall_environment_strings(startup);
    for (uint64_t i = 0; i < gultall_environment_count(startup); ++i) {
        const char *entry = env[i];
        if (user_strlen(entry) >= 5 &&
            !bytes_compare((const unsigned char *)entry, 5, (const unsigned char *)"PATH=", 5, false)) {
            search = entry + 5;
            break;
        }
    }
    user_buffer path = {0}, directory = {0};
    int status = 0;
    for (uint64_t i = 1; i < startup->argc && !output_failed; ++i) {
        command_lookup lookup = command_lookup_begin(argv[i], search, search ? user_strlen(search) : 0, search != NULL);
        bool found = false;
        int next;
        while ((next = command_lookup_next(&lookup, &path)) > 0) {
            const char *candidate = (const char *)path.data;
            int64_t result = executable(candidate);
            if (result == -12 || result == -5) { next = result; break; }
            if (result <= 0) continue;
            if (!lookup.explicit_path && user_equal(candidate, argv[i])) {
                if (!directory.length) {
                    int64_t dir = working_directory(&directory);
                    if (dir < 0) { next = dir; break; }
                }
                put(directory.data, directory.length);
                text("/");
            }
            text(candidate);
            text("\n");
            found = true;
            if (!flag("all") || output_failed) break;
        }
        if (next < 0) status = error("which", argv[i], next);
        else if (!found) status = 1;
    }
    user_free(&path);
    user_free(&directory);
    return finish(status);
}
