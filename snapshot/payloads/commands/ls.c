#include "common.h"
#include "../lib/environment.h"
#include "../lib/jsonc.h"
#include "../lib/settings.h"
#include "../lib/timezone.h"

enum { EXECUTABLE_STYLE = GULTALL_FS_SYMLINK_KIND + 1 };
static const char *const palette_keys[] = {
    [GULTALL_FS_FILE_KIND] = "file",
    [GULTALL_FS_DIRECTORY_KIND] = "directory",
    [GULTALL_FS_DEVICE_KIND] = "device",
    [GULTALL_FS_SYMLINK_KIND] = "symlink",
    [EXECUTABLE_STYLE] = "executable",
};

typedef struct {
    bool enabled;
    unsigned foreground[sizeof palette_keys / sizeof *palette_keys];
} listing_style;

static bool parse_color(const char *name, unsigned *code) {
    static const char *const colors[] = {
        "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
        "bright-black", "bright-red", "bright-green", "bright-yellow",
        "bright-blue", "bright-magenta", "bright-cyan", "bright-white",
    };
    if (user_equal(name, "default")) {
        *code = 0;
        return true;
    }
    for (unsigned i = 0; i < sizeof colors / sizeof *colors; ++i) {
        if (user_equal(name, colors[i])) {
            *code = i < 8 ? 30 + i : 90 + i - 8;
            return true;
        }
    }
    return false;
}

static bool parse_palette(json_parser *parser, listing_style *style) {
    if (!json_take(parser, '{')) return false;
    while (parser->token != '}') {
        if (parser->token != J_STRING) return false;
        unsigned kind = GULTALL_FS_FILE_KIND;
        while (kind <= EXECUTABLE_STYLE &&
               !user_equal(parser->text, palette_keys[kind])) ++kind;
        if (kind > EXECUTABLE_STYLE) return false;
        json_next(parser);
        if (!json_take(parser, ':') || parser->token != J_STRING ||
            !parse_color(parser->text, &style->foreground[kind])) return false;
        json_next(parser);
        if (!json_separator(parser, '}')) return false;
    }
    return json_take(parser, '}');
}

/* The settings library merges layers and validates JSONC before this
 * callback. Publish the palette only after validating the complete schema. */
static int64_t consume_settings(void *context, const unsigned char *bytes, size_t length) {
    user_buffer source = {0};
    if (!user_append(&source, bytes, length)) return -12;
    json_parser parser = {.at = source.data, .end = source.data + source.length};
    listing_style style = {0};
    bool version = false;
    int64_t result = -74;
    json_next(&parser);
    if (!json_take(&parser, '{')) goto done;
    while (parser.token != '}') {
        if (parser.token != J_STRING) goto done;
        const char *field = parser.text;
        json_next(&parser);
        if (!json_take(&parser, ':')) goto done;
        if (user_equal(field, "version") && parser.token == J_NUMBER && parser.number == 1) {
            version = true;
            json_next(&parser);
        } else if (user_equal(field, "color") && (parser.token == J_TRUE || parser.token == J_FALSE)) {
            style.enabled = parser.token == J_TRUE;
            json_next(&parser);
        } else if (user_equal(field, "colors")) {
            if (!parse_palette(&parser, &style)) goto done;
        } else {
            goto done;
        }
        if (!json_separator(&parser, '}')) goto done;
    }
    if (json_take(&parser, '}') && parser.token == J_END && version) {
        *(listing_style*)context = style;
        result = 0;
    }
done:
    user_free(&source);
    return result;
}

static listing_style load_style(const gultall_startup *startup) {
    listing_style style = {0};
    int64_t features = gultall_console_control(3);
    if (features < 0 || !((uint64_t)features & GULTALL_CONSOLE_FEATURE_ANSI)) return style;

    static const char *const keys[] = {"color", "colors"};
    const unsigned char *const *env = (const void*)gultall_environment_strings(startup);
    gultall_settings_personal personal;
    const gultall_settings_personal *policy = NULL;
    for (uint64_t i = 0; i < gultall_environment_count(startup); ++i) {
        if (gultall_env_matches(env[i], "HOME", 4) && env[i][5] == '/') {
            personal = (gultall_settings_personal){
                env[i] + 5, user_strlen((const char*)env[i] + 5), keys, sizeof keys / sizeof *keys,
            };
            policy = &personal;
            break;
        }
    }
    int64_t result = gultall_settings_load("ls.jsonc", policy, consume_settings, &style);
    if (result < 0 && result != -2) error("ls", "ls.jsonc (using plain output)", result);
    return style;
}

/* Names are data within an ANSI stream. Write printable runs directly and
 * render control bytes visibly so a name cannot introduce an escape. */
static void show_name(const unsigned char *bytes, uint64_t length) {
    static const char hex[] = "0123456789abcdef";
    uint64_t start = 0;
    for (uint64_t i = 0; i < length; ++i) {
        unsigned char c = bytes[i];
        if (c >= 32 && c != 127) continue;
        if (i != start) put(bytes + start, i - start);
        char escaped[] = {'\\', 'x', hex[c >> 4], hex[c & 15]};
        put(escaped, sizeof escaped);
        start = i + 1;
    }
    if (start < length) put(bytes + start, length - start);
}

static void show_entry(const listing_style *style, uint64_t kind, uint64_t flags,
                       const unsigned char *name, uint64_t length) {
    unsigned code = 0;
    if (style->enabled && kind >= GULTALL_FS_FILE_KIND && kind <= GULTALL_FS_SYMLINK_KIND) {
        uint64_t index = kind;
        if (kind == GULTALL_FS_FILE_KIND && (flags & GULTALL_FS_EXECUTABLE_HINT))
            index = EXECUTABLE_STYLE;
        code = style->foreground[index];
    }
    if (code) {
        text("\x1b[");
        number(code);
        text("m");
    }
    show_name(name, length);
    if (kind == GULTALL_FS_DIRECTORY_KIND) text("/");
    if (code) text("\x1b[0m");
}

static void details(const gultall_fs_metadata_v5 *info) {
    const char kinds[] = "?-dcl";
    uint64_t kind = info->base.base.base.kind;
    char mode[] = "----------";
    mode[0] = kind < sizeof kinds - 1 ? kinds[kind] : '?';
    for (unsigned i = 0; i < 9; ++i)
        if (info->permissions & (0400u >> i)) mode[i + 1] = "rwx"[i % 3];
    text(mode);
    text(" ");
    uint64_t size = info->base.base.base.bytes;
    for (uint64_t place = 100000000; place > 1 && size < place; place /= 10) text(" ");
    number(size);
    text(" ");

    // Adjacent installed files frequently have the same modification time.
    static int64_t last = INT64_MIN;
    static char stamp[224];
    int64_t modified = info->base.modified;
    if (modified != INT64_MIN && modified != last) {
        bool fallback;
        last = gultall_timezone_format(modified, stamp, sizeof stamp, &fallback) >= 16
            ? modified : INT64_MIN;
    }
    if (last != INT64_MIN && last == modified) put(stamp, 16);
    else text("               -");
    text(" ");
}

static int64_t stat_path(const char *path, uint64_t kind, const gultall_fs_entry *expected,
                         gultall_fs_metadata_v5 *info, user_buffer *link) {
    uint64_t flags = GULTALL_FS_NOFOLLOW;
    if (kind == GULTALL_FS_DIRECTORY_KIND) flags |= GULTALL_FS_DIRECTORY;
    int64_t handle = open_path(path, flags, GULTALL_FS_METADATA);
    if (handle < 0) return handle;
    gultall_fs_metadata_desc request = {sizeof request, 5, 0, handle, PTR(info)};
    int64_t result = gultall_fs_stat(PTR(&request));
    if (!result) {
        gultall_fs_metadata *meta = &info->base.base.base;
        if (expected && (meta->inode != expected->inode || meta->kind != expected->kind))
            result = -116;
        else if (link && meta->kind == GULTALL_FS_SYMLINK_KIND) {
            if (!user_grow(link, meta->bytes)) result = -12;
            else {
                result = gultall_fs_read_link(handle, link->data, link->capacity);
                if (result >= 0) link->length = result;
            }
        }
    }
    gultall_handle_close(handle);
    return result;
}

typedef struct {
    listing_style style;
    bool long_format;
    user_buffer name, path, link;
} listing;

static int64_t display(listing *ls, const char *path, const gultall_fs_entry_v2 *entry) {
    const unsigned char *name = entry ? ls->name.data : (const unsigned char *)path;
    uint64_t length = entry ? entry->base.name_bytes : user_strlen(path);
    uint64_t kind = entry ? entry->base.kind : 0;
    uint64_t flags = entry ? entry->flags : 0;
    bool required = !entry || ls->long_format;
    // Unmarked files may carry execute rights in an explicit ACL. Short
    // listings still work with enumeration alone if metadata is unavailable.
    if (required || (ls->style.enabled && kind == GULTALL_FS_FILE_KIND &&
                     !(flags & GULTALL_FS_EXECUTABLE_HINT))) {
        if (entry) {
            ls->path.length = 0;
            uint64_t n = user_strlen(path);
            if (!user_append(&ls->path, path, n) ||
                (n && path[n - 1] != '/' && !user_append(&ls->path, "/", 1)) ||
                !user_append(&ls->path, name, length) || !user_append(&ls->path, "", 1))
                return -12;
            path = (const char *)ls->path.data;
        }
        gultall_fs_metadata_v5 info;
        int64_t result = stat_path(path, kind, entry ? &entry->base : NULL, &info,
                                   ls->long_format ? &ls->link : NULL);
        if (result < 0) {
            if (required) return result;
        } else {
            kind = info.base.base.base.kind;
            flags = info.base.base.flags;
            if (info.permissions & 0101) flags |= GULTALL_FS_EXECUTABLE_HINT;
            if (ls->long_format) details(&info);
        }
    }
    show_entry(&ls->style, kind, flags, name, length);
    if (ls->long_format && kind == GULTALL_FS_SYMLINK_KIND) {
        text(" -> ");
        show_name(ls->link.data, ls->link.length);
    }
    text("\n");
    return 0;
}

static int list_path(listing *ls, const char *path, bool header) {
    uint64_t flags = GULTALL_FS_DIRECTORY | (ls->long_format ? GULTALL_FS_NOFOLLOW : 0);
    int64_t h = open_path(path, flags, GULTALL_FS_ENUMERATE);
    // A file may allow metadata but deny the read right used to enumerate.
    // A dangling or looping final link can itself still be listed.
    if (h == -20 || h == -13 || h == -2 || h == -40) {
        int64_t result = display(ls, path, NULL);
        if (result == -21) result = h;
        return result < 0 ? error("ls", path, result) : 0;
    }
    if (h < 0) return error("ls", path, h);
    if (header) {
        show_name((const unsigned char *)path, user_strlen(path));
        text(":\n");
    }
    int status = 0;
    uint64_t cookie = 0;
    while (!output_failed) {
        gultall_fs_entry_v2 entry;
        gultall_fs_enumerate_desc d = {
            sizeof d, 2, 0, h, cookie, PTR(ls->name.data), ls->name.capacity, PTR(&entry)
        };
        int64_t result = gultall_fs_enumerate(PTR(&d));
        if (result == -34) {
            if (ls->name.capacity <= UINT64_MAX / 2 &&
                user_grow(&ls->name, ls->name.capacity * 2)) continue;
            result = -12;
        }
        if (result <= 0) {
            if (result < 0) status = error("ls", path, result);
            break;
        }
        result = display(ls, path, &entry);
        if (result < 0) {
            status = error("ls", path, result);
            if (result == -12) break;
        }
        cookie = entry.base.next_cookie;
    }
    gultall_handle_close(h);
    return status;
}

int payload_main(const gultall_startup *startup) {
    const char *const *paths = (const void *)native_command_result.operands.data;
    uint64_t count = native_command_result.operands.length / sizeof *paths;
    listing ls = {
        .style = load_style(startup),
        .long_format = command_get(&native_command_result, "long")->count != 0,
    };
    if (!user_grow(&ls.name, 4096)) return error("ls", "allocation", -12);
    int status = 0;
    if (!count) status = list_path(&ls, ".", false);
    for (uint64_t i = 0; i < count && !output_failed; ++i)
        status |= list_path(&ls, paths[i], count > 1);
    user_free(&ls.link);
    user_free(&ls.path);
    user_free(&ls.name);
    return finish(status);
}
