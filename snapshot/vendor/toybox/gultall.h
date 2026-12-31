#ifndef GULTALL_TOYBOX_PORT_H
#define GULTALL_TOYBOX_PORT_H
#include "../../payloads/commands/common.h"
#include "../../payloads/commands/stdin.h"
#include "../../payloads/lib/posix/gultall_posix.h"

static inline bool flag(const char *id) {
    return command_get(&native_command_result, id)->count != 0;
}

static inline uint64_t option_number(const char *id) {
    uint64_t value = 0;
    command_u64(command_get(&native_command_result, id)->value, &value);
    return value;
}

typedef struct {
    gultall_posix_file file;
    unsigned char bytes[4096];
    size_t start, end;
} input;

static inline int64_t input_open(input *source, const char *name) {
    source->file = (gultall_posix_file){0};
    source->start = source->end = 0;
    return user_equal(name, "-") ? 0 : gultall_posix_open(name, GULTALL_POSIX_RDONLY, &source->file);
}

static inline int64_t input_read(input *source, void *data, size_t capacity) {
    return source->file.handle ? gultall_posix_read(&source->file, data, capacity)
                               : command_stdin(data, capacity);
}

static inline void input_close(input *source) {
    if (source->file.handle) gultall_posix_close(&source->file);
}

// Read one record including its delimiter. Preserve an unterminated final record.
static inline int64_t input_line(input *source, user_buffer *line, unsigned char delimiter) {
    line->length = 0;
    for (;;) {
        if (source->start == source->end) {
            int64_t read = input_read(source, source->bytes, sizeof source->bytes);
            if (read <= 0) return read < 0 ? read : (line->length != 0);
            source->start = 0;
            source->end = read;
        }
        size_t start = source->start;
        while (source->start < source->end && source->bytes[source->start++] != delimiter) {}
        if (!user_append(line, source->bytes + start, source->start - start)) return -12;
        if (source->bytes[source->start - 1] == delimiter) return 1;
    }
}

typedef int64_t (*toybox_filter)(input *, const char *, size_t);

static inline int filter_inputs(const gultall_startup *startup, const char *name, toybox_filter filter) {
    const char *const *argv = (const void *)startup->argv;
    bool named = startup->argc > 1;
    int status = 0;
    static input source;
    for (uint64_t i = 1; i < startup->argc || (!named && i == 1); ++i) {
        const char *path = named ? argv[i] : "-";
        int64_t result = input_open(&source, path);
        if (!result) result = filter(&source, path, startup->argc ? startup->argc - 1 : 0);
        input_close(&source);
        if (result < 0) status = error(name, path, result);
        else if (result > 0) status = 1;
        if (output_failed) break;
    }
    command_stdin_close();
    return finish(status);
}

static inline unsigned char ascii_lower(unsigned char byte) {
    return byte >= 'A' && byte <= 'Z' ? byte + ('a' - 'A') : byte;
}

static inline bool ascii_space(unsigned char byte) {
    return byte == ' ' || (byte >= '\t' && byte <= '\r');
}

static inline int bytes_compare(const unsigned char *left, size_t left_size,
                                const unsigned char *right, size_t right_size, bool fold) {
    size_t size = left_size < right_size ? left_size : right_size;
    for (size_t i = 0; i < size; ++i) {
        unsigned char a = fold ? ascii_lower(left[i]) : left[i];
        unsigned char b = fold ? ascii_lower(right[i]) : right[i];
        if (a != b) return (int)a - (int)b;
    }
    return (left_size > right_size) - (left_size < right_size);
}

typedef struct { uint64_t handle, offset; } sink;

static inline int64_t sink_open(sink *out, const char *name, uint64_t input_handle) {
    *out = (sink){0};
    if (!name || user_equal(name, "-")) return 0;
    int64_t handle = destination(name);
    if (handle < 0) return handle;
    int64_t result = 0;
    if (input_handle) {
        gultall_fs_metadata from, to;
        result = metadata(input_handle, &from);
        if (!result) result = metadata(handle, &to);
        if (!result && from.instance == to.instance && from.inode == to.inode) result = -22;
    }
    if (!result) result = truncate_file(handle);
    if (result < 0) {
        gultall_handle_close(handle);
        return result;
    }
    out->handle = handle;
    return 0;
}

static inline int64_t sink_write(sink *out, const void *data, size_t bytes) {
    if (!out->handle) return put(data, bytes) ? 0 : -5;
    const unsigned char *cursor = data;
    while (bytes) {
        int64_t count = io(30, out->handle, (void *)cursor, bytes, out->offset);
        if (count <= 0) return count < 0 ? count : -5;
        out->offset += count;
        cursor += count;
        bytes -= count;
    }
    return 0;
}

static inline void sink_close(sink *out) {
    if (out->handle) gultall_handle_close(out->handle);
}

static inline void hex_number(uint64_t value, unsigned width) {
    static const char digits[] = "0123456789abcdef";
    char buffer[16];
    size_t start = sizeof buffer;
    do {
        buffer[--start] = digits[value & 15];
        value >>= 4;
    } while (value || sizeof buffer - start < width);
    put(buffer + start, sizeof buffer - start);
}
#endif
