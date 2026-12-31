// Bounded memory-only PNG decoding for launcher artwork and native 48-pixel icons.
#include "lodepng.h"
#include <stdint.h>
#ifdef GULTALL_ICON_HOST
#include <stdlib.h>
#else
#include "gultall.h"

// Header records the exact mapping for release. LodePNG may give realloc
// a null pointer or ask it to grow an allocation without replacing it on error.
#ifdef GULTALL_PNG_ENCODER
// Codec vectors can grow beyond the 16 MiB composited input frame.
enum { PAGE = 4096, ALLOCATION_LIMIT = 4 * 16 * 1024 * 1024 };
#else
enum { PAGE = 4096, ALLOCATION_LIMIT = 2 * 1024 * 1024 };
#endif
typedef union {
    size_t length;
    max_align_t alignment;
} Header;
void *memcpy(void *, const void *, size_t);

void *lodepng_malloc(size_t bytes) {
    if (!bytes || bytes > ALLOCATION_LIMIT)
        return NULL;
    size_t length = (bytes + sizeof(Header) + PAGE - 1) & ~(size_t)(PAGE - 1);
    int64_t base = gultall_allocate(0, length, 3);
    if (base <= 0)
        return NULL;
    Header *header = (Header *)(uintptr_t)base;
    header->length = length;
    return header + 1;
}

void lodepng_free(void *block) {
    if (block) {
        Header *header = (Header *)block - 1;
        gultall_release((uintptr_t)header, header->length);
    }
}

void *lodepng_realloc(void *block, size_t bytes) {
    if (!block)
        return lodepng_malloc(bytes);
    if (!bytes) {
        lodepng_free(block);
        return NULL;
    }
    size_t capacity = ((Header *)block - 1)->length - sizeof(Header);
    if (bytes <= capacity)
        return block;
    void *next = lodepng_malloc(bytes);
    if (next) {
        memcpy(next, block, capacity);
        lodepng_free(block);
    }
    return next;
}
#endif

static int decode_icon(const uint8_t *input, size_t length, uint32_t *pixels, uint8_t *large) {
    enum { MAX_SIDE = 256, ICON_SIDE = 24 };
    if (length > 512 * 1024)
        return -27;
    LodePNGState state;
    lodepng_state_init(&state);
    unsigned width = 0, height = 0;
    unsigned error = lodepng_inspect(&width, &height, &state, input, length);
    uint8_t *rgba = NULL;
    if (!error && width && height && width <= MAX_SIDE && height <= MAX_SIDE) {
        // Bound the deflate output from malformed images before allocating.
        // The worst supported sample format is 8 bytes per pixel with
        // scanline filter bytes and padding for the seven interlace passes.
        state.decoder.zlibsettings.max_output_size = 8 * width * height + 8 * height;
        error = lodepng_decode(&rgba, &width, &height, &state, input, length);
    } else if (!error) {
        error = 93;
    }
    if (!error && large) {
        // The applet renderer consumes straight RGBA without a scaling step.
        if (width != 48 || height != 48)
            error = 93;
        else
            for (size_t i = 0; i < 48 * 48 * 4; ++i)
                large[i] = rgba[i];
    } else if (!error) {
        // Center a nearest-neighbor sample of the source without stretching it.
        unsigned major = width > height ? width : height;
        unsigned w = (width * ICON_SIDE + major - 1) / major;
        unsigned h = (height * ICON_SIDE + major - 1) / major;
        unsigned dx = (ICON_SIDE - w) / 2, dy = (ICON_SIDE - h) / 2;
        for (unsigned y = 0; y < h; ++y) {
            for (unsigned x = 0; x < w; ++x) {
                const uint8_t *p = rgba + 4 * ((y * height / h) * width + x * width / w);
                pixels[(y + dy) * ICON_SIDE + x + dx] =
                    (uint32_t)p[3] << 24 | (uint32_t)p[0] << 16 | (uint32_t)p[1] << 8 | p[2];
            }
        }
    }
#ifdef GULTALL_ICON_HOST
    free(rgba);
#else
    lodepng_free(rgba);
#endif
    lodepng_state_cleanup(&state);
    return error == 83 ? -12 : error ? -74 : 0;
}

int gultall_launcher_png(const uint8_t *input, size_t length, uint32_t *pixels) {
    return decode_icon(input, length, pixels, NULL);
}

int gultall_icon48_png(const uint8_t *input, size_t length, uint8_t *pixels) {
    return decode_icon(input, length, NULL, pixels);
}
