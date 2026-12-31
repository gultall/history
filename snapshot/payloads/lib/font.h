#ifndef GULTALL_FONT_H
#define GULTALL_FONT_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

typedef struct gultall_font gultall_font;

typedef struct {
    int32_t ascender, descender, height, max_advance;
    uint32_t monospace;
} gultall_font_metrics;

typedef struct {
    int32_t left, top, advance;
    uint32_t width, height, pitch;
    uint32_t missing;
    const uint8_t *coverage;
} gultall_font_glyph;

/* All operations require a 128 KiB thread stack and exclusive access to the
 * font. Coordinates and mask sizes use pixels, advances and metrics use 26.6.
 * Budgets count VM pages. The working budget includes the owned file copy.
 * Open preserves VFS errors. Malformed/unsupported data is -74 and memory
 * exhaustion is -12. Invalid sizes and raster overflow are -22 and -75.
 * A zero cache budget disables caching. Output pointers must be valid. */
int gultall_font_open(const uint8_t *path, size_t length, size_t work_bytes,
                    size_t cache_bytes, gultall_font **out);
/* The chrome resolver checks /etc/compositor.jsonc for an optional override.
 * The scroll output receives the parsed preference even if opening the face fails.
 * Both resolvers return a new face with the same ownership as open by path. */
int gultall_font_open_default(size_t work_bytes, size_t cache_bytes, gultall_font **out);
int gultall_font_open_chrome(size_t work_bytes, size_t cache_bytes, gultall_font **out, bool *natural_scroll);
void gultall_font_close(gultall_font *font);
int gultall_font_get_metrics(gultall_font *font, uint32_t px, gultall_font_metrics *out);
/* Mask storage is borrowed until the next operation or close. Mask rows are
 * top-down and may have padding. Missing scalars use glyph zero. */
int gultall_font_get_glyph(gultall_font *font, uint32_t px, uint32_t scalar,
                         gultall_font_glyph *out);
/* Query the Unicode cmap without setting the size or allocating a mask.
 * False means the face maps the code point to its missing-glyph slot. */
bool gultall_font_covers(gultall_font *font, uint32_t scalar);
int gultall_font_get_advance(gultall_font *font, uint32_t px, uint32_t scalar,
                           int32_t *out);
size_t gultall_font_cache_bytes(const gultall_font *font);
void gultall_font_clear_cache(gultall_font *font);

#endif
