#include "font.h"
#include "../user_memory.h"
#include "jsonc.h"

static int64_t open_path(const char *path, uint64_t flags, uint64_t rights) {
    gultall_fs_open_desc d = {sizeof(d), 1, flags, (uintptr_t)path, user_strlen(path), rights};
    return gultall_fs_open((uintptr_t)&d);
}

/* A small policy file may occupy up to one page. The extra byte distinguishes
 * an exact-size file from a truncated prefix. */
static int read_config(const char *path, user_buffer *buffer) {
    int64_t handle = open_path(path, 0, GULTALL_FS_READ);
    if (handle < 0)
        return (int)handle;
    const uint64_t limit = 4096;
    int rc = user_grow(buffer, limit + 1) ? 0 : -12;
    while (!rc && buffer->length <= limit) {
        gultall_fs_io_desc d = {sizeof(d), 1, 0, handle,
            (uintptr_t)(buffer->data + buffer->length), limit + 1 - buffer->length, buffer->length};
        int64_t n = gultall_fs_read((uintptr_t)&d);
        if (n <= 0) {
            rc = (int)n;
            break;
        }
        buffer->length += (uint64_t)n;
    }
    gultall_handle_close(handle);
    return rc ? rc : buffer->length > limit ? -27 : 0;
}

static int parse_config(user_buffer *buffer, const char *key, const char **path, bool *natural_scroll_out) {
    json_parser p = {.at = buffer->data, .end = buffer->data + buffer->length};
    json_next(&p);
    if (!json_take(&p, '{'))
        return -74;
    bool version = false, scroll_seen = false, natural_scroll = false;
    while (p.token != '}') {
        if (p.token != J_STRING)
            return -74;
        const char *field = p.text;
        json_next(&p);
        if (!json_take(&p, ':'))
            return -74;
        if (user_equal(field, "version") && !version && p.token == J_NUMBER && p.number == 1)
            version = true;
        else if (user_equal(field, key) && !*path && p.token == J_STRING && p.text[0] == '/' && p.text[1])
            *path = p.text;
        else if (natural_scroll_out && user_equal(field, "natural_scroll") && !scroll_seen &&
                 (p.token == J_TRUE || p.token == J_FALSE)) {
            scroll_seen = true;
            natural_scroll = p.token == J_TRUE;
        } else
            return -74;
        json_next(&p);
        if (!json_separator(&p, '}'))
            return -74;
    }
    if (!json_take(&p, '}') || p.token != J_END || !version)
        return -74;
    if (natural_scroll_out)
        *natural_scroll_out = natural_scroll;
    return 0;
}

static int configured(const char *file, const char *key, bool optional,
                      size_t work, size_t cache, gultall_font **out, bool *natural_scroll) {
    user_buffer buffer = {0};
    const char *path = NULL;
    int rc = read_config(file, &buffer);
    if (rc == -2 && optional)
        rc = 0;
    else if (!rc) {
        rc = parse_config(&buffer, key, &path, natural_scroll);
        if (!rc && path)
            rc = gultall_font_open((const uint8_t *)path, user_strlen(path), work, cache, out);
        else if (!rc && !optional)
            rc = -74;
    }
    user_free(&buffer);
    return rc;
}

int gultall_font_open_default(size_t work, size_t cache, gultall_font **out) {
    *out = NULL;
    return configured("/etc/fonts.jsonc", "default_font", false, work, cache, out, NULL);
}

int gultall_font_open_chrome(size_t work, size_t cache, gultall_font **out, bool *natural_scroll) {
    *natural_scroll = false;
    *out = NULL;
    int rc = configured("/etc/compositor.jsonc", "font", true, work, cache, out, natural_scroll);
    return rc || *out ? rc : gultall_font_open_default(work, cache, out);
}

/* NUL-delimited absolute paths in directory cookie order. The caller owns the
 * successful output buffer and releases its exact mapping capacity. */
int gultall_font_list(user_buffer *out) {
    *out = (user_buffer){0};
    static const char directory[] = "/usr/fonts";
    static const char prefix[] = "/usr/fonts/";
    int64_t handle = open_path(directory, GULTALL_FS_DIRECTORY, GULTALL_FS_ENUMERATE);
    if (handle < 0)
        return (int)handle;
    user_buffer name = {0};
    int rc = user_grow(&name, 4096) ? 0 : -12;
    for (uint64_t cookie = 0; !rc;) {
        gultall_fs_entry entry;
        gultall_fs_enumerate_desc d = {sizeof(d), 1, 0, handle, cookie,
            (uintptr_t)name.data, name.capacity, (uintptr_t)&entry};
        int64_t n = gultall_fs_enumerate((uintptr_t)&d);
        if (n == -34 && name.capacity <= UINT64_MAX / 2 && user_grow(&name, name.capacity * 2))
            continue;
        if (n <= 0) {
            rc = n == -34 ? -12 : (int)n;
            break;
        }
        cookie = entry.next_cookie;
        const uint64_t len = entry.name_bytes;
        if (entry.kind == GULTALL_FS_FILE_KIND && len > 4 &&
            name.data[len - 4] == '.' && name.data[len - 3] == 't' &&
            name.data[len - 2] == 't' && name.data[len - 1] == 'f') {
            const uint8_t zero = 0;
            if (!user_append(out, prefix, sizeof(prefix) - 1) ||
                !user_append(out, name.data, len) || !user_append(out, &zero, 1))
                rc = -12;
        }
    }
    user_free(&name);
    gultall_handle_close(handle);
    if (rc)
        user_free(out);
    return rc;
}

void gultall_font_list_free(user_buffer *buffer) {
    user_free(buffer);
}
