// Memory-only RGB PNG bridge to the vendored LodePNG codec.
#include "lodepng.h"
#include <stdint.h>

#ifdef GULTALL_ICON_HOST
#include <stdlib.h>
#define release_png free
#else
extern void lodepng_free(void *);
#define release_png lodepng_free
#endif

int gultall_encode_rgb_png(const uint8_t *rgb, unsigned width, unsigned height,
                             uint8_t **png, size_t *length) {
    unsigned error = lodepng_encode24(png, length, rgb, width, height);
    if (error) {
        release_png(*png);
        *png = NULL;
        *length = 0;
    }
    return error == 83 ? -12 : error ? -74 : 0;
}

int gultall_encode_rgba_png(const uint8_t *rgba, unsigned width, unsigned height,
                              uint8_t **png, size_t *length) {
    unsigned error = lodepng_encode32(png, length, rgba, width, height);
    if (error) {
        release_png(*png);
        *png = NULL;
        *length = 0;
    }
    return error == 83 ? -12 : error ? -74 : 0;
}

void gultall_release_png(uint8_t *png) {
    release_png(png);
}
