#include "input.h"

/* Single-continuation commands can opt into line editing on the native
 * seat. Keep an entire line editable even across short stdio reads. */
struct line_input {
    char *data;
    size_t capacity, length, next;
    int echo_fd;
};

static ssize_t line_read(void *cookie, char *dst, size_t size) {
    struct line_input *line = cookie;
    if (!size)
        return 0;
    if (line->next == line->length) {
        line->next = line->length = 0;
        fflush(stdout);
        for (;;) {
            char ch;
            ssize_t n = console_cookie_read(NULL, &ch, 1);
            if (n < 0)
                return -1;
            if (!n)
                break;
            if (ch == '\b') {
                if (!line->length)
                    continue;
                /* A pasted scalar may span several UTF-8 bytes. */
                do {
                    --line->length;
                } while (line->length && (line->data[line->length] & 0xc0) == 0x80);
            } else {
                if (line->length == line->capacity) {
                    size_t capacity = line->capacity ? line->capacity * 2 : 256;
                    if (capacity < line->capacity) {
                        errno = ENOMEM;
                        return -1;
                    }
                    char *data = realloc(line->data, capacity);
                    if (!data)
                        return -1;
                    line->data = data;
                    line->capacity = capacity;
                }
                line->data[line->length++] = ch;
            }
            if (line->echo_fd >= 0)
                (void)write(line->echo_fd, &ch, 1);
            if (ch == '\n')
                break;
        }
    }
    size_t n = line->length - line->next;
    if (n > size)
        n = size;
    if (n)
        memcpy(dst, line->data + line->next, n);
    line->next += n;
    return n;
}

static int line_close(void *cookie) {
    struct line_input *line = cookie;
    free(line->data);
    return hosted_command_console_close(NULL);
}

void hosted_line_input(void) {
    static struct line_input line;
    if (!isatty(STDIN_FILENO))
        return;
    line.echo_fd = isatty(STDERR_FILENO) ? STDERR_FILENO
                 : isatty(STDOUT_FILENO) ? STDOUT_FILENO : -1;
    stdin = fopencookie(&line, "r", (cookie_io_functions_t){.read = line_read, .close = line_close});
    if (!stdin)
        err(1, "console input");
}
