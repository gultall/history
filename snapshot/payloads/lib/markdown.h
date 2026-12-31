#ifndef GULTALL_MARKDOWN_H
#define GULTALL_MARKDOWN_H
#include "../user_memory.h"
/* Version-1 semantic parser/layout. Borrowed UTF-8 input must be valid and NUL
 * terminated. Every buffer is caller-owned and may be cleared after any result.
 * No output syscalls or terminal changes. Width >= 1; rich substitutes one '?'
 * per non-ASCII scalar, plain retains UTF-8. Error is static and offset is a byte
 * offset into source; NULL error means allocation/size exhaustion. Independent
 * invocations share no state. Inline nesting is bounded by the format (16).
 * All fields outside prose must use markdown_literal, never syntax parsing. */
typedef struct { const char *message; uint64_t offset; } markdown_error;
/* Logical position of each rendered row, independent of wrapping width. */
typedef struct { uint64_t block, cell; } markdown_position;
typedef struct { user_buffer positions; uint64_t block; } markdown_rows;
bool markdown_render(const char *, uint64_t, bool, user_buffer *, markdown_error *);
bool markdown_literal(const char *, uint64_t, bool, bool, user_buffer *);
bool markdown_render_rows(const char *, uint64_t, bool, user_buffer *, markdown_error *, markdown_rows *);
bool markdown_literal_rows(const char *, uint64_t, bool, bool, user_buffer *, markdown_rows *);
bool markdown_blank_row(user_buffer *, markdown_rows *);
#endif
