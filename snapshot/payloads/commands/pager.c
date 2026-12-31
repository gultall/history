#include "common.h"
#include "../lib/manual_pager.h"

static bool display_bytes(user_buffer *output, const unsigned char *input, uint64_t count,
                          uint64_t width, uint64_t *column) {
    const char hex[] = "0123456789abcdef";
    for (uint64_t i = 0; i < count; ++i) {
        unsigned char byte = input[i];
        if (byte == '\n') {
            if (!user_append(output, "\n", 1)) return false;
            *column = 0;
            continue;
        }
        unsigned char escaped[4] = {'\\', 'x', hex[byte >> 4], hex[byte & 15]};
        bool visible = byte >= 32 && byte <= 126;
        uint64_t size = visible ? 1 : byte == '\t' ? 8 - *column % 8 : 4;
        const void *piece = visible ? (const void *)&byte : byte == '\t' ? "        " : (void *)escaped;
        if (*column && size > width - *column) {
            if (!user_append(output, "\n", 1)) return false;
            *column = 0;
        }
        if (!user_append(output, piece, size)) return false;
        *column += size;
    }
    return true;
}

int payload_main(const gultall_startup *startup) {
    (void)startup;
    const char *const *operands = (const void *)native_command_result.operands.data;
    const char *path = native_command_result.operands.length ? operands[0] : 0;
    if (path && user_equal(path, "-")) path = 0;
    if (!path && gultall_stdin_is_console() == 1)
        return usage("pager [FILE] (with no file, supply redirected or piped input)");

    int64_t source = path ? open_path(path, GULTALL_FS_REGULAR, GULTALL_FS_READ) : 0;
    if (source < 0) return error("pager", path, source);

    int64_t terminal = gultall_console_open_job_terminal();
    gultall_seat_info info = {.size = 64, .version = 1};
    int64_t width = 0, rows = 0;
    if (terminal >= 0 && gultall_console_session(3, terminal, 0, 0) == 0 &&
        gultall_console_control(3) == GULTALL_CONSOLE_FEATURE_ANSI &&
        gultall_seat_get_info(terminal, &info) == 0 &&
        info.seat && info.record_bytes == sizeof(gultall_input_event) && info.capacity && info.flags == 2) {
        width = gultall_console_control(1);
        rows = gultall_console_control(2);
    }
    bool interactive = width >= 9 && rows >= 2;
    user_buffer rendered = {0};
    static unsigned char buffer[4096];
    uint64_t offset = 0, column = 0;
    int result = 0;
    for (;;) {
        int64_t count = path ? io(29, source, buffer, sizeof buffer, offset)
                             : gultall_stdin_read(buffer, sizeof buffer);
        if (count < 0) { result = error("pager", "read input", count); break; }
        if (count == 0) break;
        offset += (uint64_t)count;
        if (interactive) {
            if (!display_bytes(&rendered, buffer, count, width - 1, &column)) {
                result = error("pager", "buffer input", -12);
                break;
            }
        } else if (!put(buffer, count)) {
            result = 1;
            break;
        }
    }
    if (path) gultall_handle_close(source);
    if (!result && interactive && rendered.length)
        result = manual_output_status(
            manual_pager(&rendered, terminal, width, rows, &info, "pager", "  q:quit PgUp/PgDn", 0));
    user_free(&rendered);
    if (terminal >= 0) gultall_handle_close(terminal);
    return finish(result);
}
