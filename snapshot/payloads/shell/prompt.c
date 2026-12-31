#include "shell.h"
#include "../lib/jsonc.h"
#include "../lib/settings.h"

/* A shell takes a private startup snapshot of this small policy file.
 * The segment templates borrow from the snapshot, which never relocates. */
enum { TEMPLATE_CWD = 1 };
typedef struct {
    const char *text;
    unsigned foreground;
    bool bold;
} prompt_segment;

static user_buffer source, segments;
static bool needs_cwd, ansi;
static uint64_t prompt_columns;
static bool edit_viewport;
static uint64_t prompt_cells;

static int64_t copy_config(void *unused, const unsigned char *bytes, size_t length) {
    (void)unused;
    return user_append(&source, bytes, length) ? 0 : -12;
}

static bool parse_foreground(const char *name, unsigned *code) {
    static const char *const colors[] = {
        "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
        "bright-black", "bright-red", "bright-green", "bright-yellow",
        "bright-blue", "bright-magenta", "bright-cyan", "bright-white",
    };
    if (user_equal(name, "default")) {
        *code = 0;
        return true;
    }
    for (unsigned i = 0; i < sizeof colors / sizeof *colors; i++) {
        if (user_equal(name, colors[i])) {
            *code = i < 8 ? 30 + i : 90 + i - 8;
            return true;
        }
    }
    return false;
}

/* Compile in place. Every replacement shrinks the token, and the sole
 * internal opcode cannot occur in a valid literal. */
static bool compile_template(char *text) {
    char *out = text;
    for (char *at = text; *at; at++) {
        unsigned char byte = *at;
        if (byte < ' ' || byte > '~') return false;
        if (byte == '{' && at[1] == 'c' && at[2] == 'w' && at[3] == 'd' && at[4] == '}') {
            *out++ = TEMPLATE_CWD;
            needs_cwd = true;
            at += 4;
        } else {
            if (byte == '{' || byte == '}') {
                if (at[1] != byte) return false;
                at++;
            }
            *out++ = byte;
        }
    }
    *out = 0;
    return true;
}

static int parse_segment(json_parser *p) {
    if (!json_take(p, '{')) return -74;
    prompt_segment segment = {0};
    bool foreground = false, bold = false;
    while (p->token != '}') {
        if (p->token != J_STRING) return -74;
        const char *field = p->text;
        json_next(p);
        if (!json_take(p, ':')) return -74;
        if (user_equal(field, "text") && !segment.text && p->token == J_STRING) {
            if (!compile_template(p->text)) return -74;
            segment.text = p->text;
        } else if (user_equal(field, "foreground") && !foreground && p->token == J_STRING) {
            if (!parse_foreground(p->text, &segment.foreground)) return -74;
            foreground = true;
        } else if (user_equal(field, "bold") && !bold && (p->token == J_TRUE || p->token == J_FALSE)) {
            segment.bold = p->token == J_TRUE;
            bold = true;
        } else {
            return -74;
        }
        json_next(p);
        if (!json_separator(p, '}')) return -74;
    }
    if (!segment.text) return -74;
    json_next(p);
    return user_append(&segments, &segment, sizeof segment) ? 0 : -12;
}

static int parse_config(void) {
    json_parser p = {.at = source.data, .end = source.data + source.length};
    json_next(&p);
    if (!json_take(&p, '{')) return -74;
    bool version = false;
    while (p.token != '}') {
        if (p.token != J_STRING) return -74;
        const char *field = p.text;
        json_next(&p);
        if (!json_take(&p, ':')) return -74;
        if (user_equal(field, "version") && !version && p.token == J_NUMBER && p.number == 1) {
            version = true;
            json_next(&p);
        } else if (user_equal(field, "prompt") && !segments.length && json_take(&p, '[')) {
            do {
                int result = parse_segment(&p);
                if (result) return result;
                if (!json_separator(&p, ']')) return -74;
            } while (p.token != ']');
            json_next(&p);
        } else {
            return -74;
        }
        if (!json_separator(&p, '}')) return -74;
    }
    return json_take(&p, '}') && p.token == J_END && version ? 0 : -74;
}

void shell_prompt_start(const gultall_environment *environment) {
    static const char *const keys[] = {"prompt"};
    gultall_arg home;
    const gultall_settings_personal *personal = NULL;
    gultall_settings_personal policy;
    if (gultall_env_get(environment, "HOME", 4, &home) == 1 && home.bytes) {
        policy = (gultall_settings_personal){
            (const unsigned char *)home.address, home.bytes, keys, 1,
        };
        personal = &policy;
    }
    int64_t result = gultall_settings_load("shell.jsonc", personal, copy_config, NULL);
    if (result == -22) result = -74;
    if (!result) result = parse_config();
    if (result) {
        shell_prompt_end();
        if (result != -2) error("shell", "shell.jsonc (using built-in prompt)", result);
    } else if (segments.length) {
        int64_t features = gultall_console_control(3);
        ansi = features >= 0 && ((uint64_t)features & GULTALL_CONSOLE_FEATURE_ANSI);
    } else {
        shell_prompt_end();
    }
}

void shell_prompt_end(void) {
    user_free(&segments);
    user_free(&source);
    needs_cwd = ansi = false;
}

static void display_cwd(const user_buffer *path) {
    if (!path) {
        static const char unavailable[] = "<cwd unavailable>";
        put(unavailable, sizeof unavailable - 1);
        prompt_cells += sizeof unavailable - 1;
        return;
    }
    // Keep the editor's one-cell-per-byte behavior for ordinary paths.
    static const char hex[] = "0123456789abcdef";
    for (uint64_t i = 0; i < path->length; i++) {
        unsigned char c = path->data[i];
        if (c < 32 || c == 127) {
            char escaped[] = {'\\', 'x', hex[c >> 4], hex[c & 15]};
            put(escaped, sizeof escaped);
            prompt_cells += sizeof escaped;
        } else {
            put(&c, 1);
            prompt_cells++;
        }
    }
}

void shell_prompt(void) {
    int64_t columns = gultall_console_control(1);
    prompt_columns = columns > 0 ? (uint64_t)columns : 0;
    edit_viewport = false;
    static const prompt_segment builtin = {"gultall:\1 $ ", 0, false};
    const prompt_segment *spans = segments.length ? (const void *)segments.data : &builtin;
    uint64_t count = segments.length ? segments.length / sizeof *spans : 1;
    user_buffer path = {0};
    bool have_cwd = (!segments.length || needs_cwd) && cwd(&path) == 0;
    prompt_cells = 0;
    for (uint64_t i = 0; i < count; i++) {
        const prompt_segment *span = &spans[i];
        bool styled = ansi && (span->foreground || span->bold);
        if (styled) {
            text("\x1b[0");
            if (span->foreground) {
                text(";");
                number(span->foreground);
            }
            if (span->bold) text(";1");
            text("m");
        }
        for (const char *at = span->text; *at; at++) {
            if (*at == TEMPLATE_CWD) display_cwd(have_cwd ? &path : NULL);
            else {
                put(at, 1);
                prompt_cells++;
            }
        }
        if (styled) text("\x1b[0m");
    }
    flush();
    user_free(&path);
}

void shell_redraw(uint64_t old_length, const unsigned char *line, uint64_t length) {
    // Destructive Backspace clamps at the first visible cell. Repaint even
    // if long pending input scrolled its original prompt off-screen.
    for (uint64_t i = 0; i < old_length; i++) text("\b");
    for (uint64_t i = 0; i < prompt_cells; i++) text("\b");
    flush();
    shell_prompt();
    put(line, length);
    flush();
}

static void cursor_column(uint64_t column) {
    text("\x1b[");
    number(column + 1);
    text("G");
}

bool shell_edit_display(const unsigned char *line, uint64_t length, uint64_t cursor) {
    int64_t width = gultall_console_control(1);
    // The terminal accepts CSI parameters only through 65535.
    if (width < 4 || width > UINT16_MAX) return false;
    int64_t features = gultall_console_control(3);
    if (features < 0 || !((uint64_t)features & GULTALL_CONSOLE_FEATURE_ANSI)) return false;
    if (edit_viewport && !length) {
        text("\r\x1b[2K");
        if (!flush()) return false;
        shell_prompt();
        return true;
    }
    uint64_t columns = (uint64_t)width;
    if (!edit_viewport && columns == prompt_columns && prompt_cells < columns &&
        length < columns - prompt_cells) {
        cursor_column(prompt_cells);
        text("\x1b[K");
        put(line, length);
        cursor_column(prompt_cells + cursor);
    } else {
        // The original echo can span wrapped or scrolled rows. Use one fresh
        // row for editing without moving into scrollback or limiting input.
        if (!edit_viewport || columns != prompt_columns) text("\n");
        edit_viewport = true;
        prompt_columns = columns;
        uint64_t visible = columns - 3;
        uint64_t start = cursor > visible ? cursor - visible : 0;
        uint64_t count = length - start < visible ? length - start : visible;
        text("\r\x1b[2K");
        text(start ? "<" : " ");
        put(line + start, count);
        if (length - start > count) text(">");
        cursor_column(1 + cursor - start);
    }
    return flush();
}
