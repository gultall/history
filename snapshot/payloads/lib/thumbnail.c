// Bounded still-image sampling. One scratch mapping per worker, no shared state.
#include <stdint.h>
#include <stddef.h>
#include <string.h>
#include "tjpgd.h"
#include "zlib.h"

enum { SIDE = 96, MAX_SIDE = 16384, MAX_PIXELS = 64000000, ROW = 4 * MAX_SIDE + 1 };
typedef struct { uint32_t b, g, r, a, count; } Cell;
typedef struct {
    Cell cells[SIDE * SIDE];
    uint8_t rows[2][ROW];
    _Alignas(max_align_t) uint8_t pool[65536];
    size_t used;
    const uint8_t *next;
    size_t left;
    uint32_t w, h, tw, th;
    int (*cancel)(const void *);
    const void *context;
} Sampler;
_Static_assert(sizeof(Sampler) <= 512 * 1024, "thumbnail scratch mapping");

static int dimensions(Sampler *s, uint32_t w, uint32_t h) {
    if (!w || !h || w > MAX_SIDE || h > MAX_SIDE || (uint64_t)w * h > MAX_PIXELS)
        return -27;
    s->w = w;
    s->h = h;
    uint32_t longest = w > h ? w : h;
    if (longest < SIDE) longest = SIDE;
    s->tw = (w * SIDE + longest - 1) / longest;
    s->th = (h * SIDE + longest - 1) / longest;
    return 0;
}

static void sample(Sampler *s, uint32_t x, uint32_t y, const uint8_t *rgb, unsigned a) {
    Cell *c = &s->cells[(y * s->th / s->h) * s->tw + x * s->tw / s->w];
    c->r += (rgb[0] * a + 127) / 255;
    c->g += (rgb[1] * a + 127) / 255;
    c->b += (rgb[2] * a + 127) / 255;
    c->a += a;
    c->count++;
}

static size_t jpeg_read(JDEC *j, uint8_t *out, size_t n) {
    Sampler *s = j->device;
    if (s->cancel(s->context)) return 0;
    if (n > s->left) n = s->left;
    if (out) memcpy(out, s->next, n);
    s->next += n;
    s->left -= n;
    return n;
}

static int jpeg_block(JDEC *j, void *pixels, JRECT *rect) {
    Sampler *s = j->device;
    if (rect->right >= s->w || rect->bottom >= s->h || s->cancel(s->context)) return 0;
    const uint8_t *p = pixels;
    for (unsigned y = rect->top; y <= rect->bottom; ++y)
        for (unsigned x = rect->left; x <= rect->right; ++x, p += 3)
            sample(s, x, y, p, 255);
    return 1;
}

static int jpeg(Sampler *s) {
    JDEC j = {0};
    if (jd_prepare(&j, jpeg_read, s->pool, sizeof(s->pool), s) != JDR_OK) return -95;
    if (dimensions(s, j.width, j.height)) return -27;
    unsigned shift = 0;
    while (shift < 3 && (s->w >> (shift + 1)) >= s->tw && (s->h >> (shift + 1)) >= s->th)
        ++shift;
    s->w >>= shift;
    s->h >>= shift;
    return jd_decomp(&j, jpeg_block, shift) == JDR_OK ? 0 : -95;
}

static void *pool_alloc(void *ctx, unsigned n, unsigned size) {
    Sampler *s = ctx;
    size_t bytes = (size_t)n * size;
    if (bytes > sizeof(s->pool) - s->used) return NULL;
    void *ptr = s->pool + s->used;
    s->used += (bytes + 7) & ~(size_t)7;
    return ptr;
}
static void pool_free(void *ctx, void *p) { (void)ctx; (void)p; }
static uint32_t big(const uint8_t *p) {
    return (uint32_t)p[0] << 24 | (uint32_t)p[1] << 16 | (uint32_t)p[2] << 8 | p[3];
}
static int distance(int x) { return x < 0 ? -x : x; }
static int paeth(int a, int b, int c) {
    int da = distance(b - c), db = distance(a - c), dc = distance(a + b - 2*c);
    return da <= db && da <= dc ? a : db <= dc ? b : c;
}

static int unfilter(Sampler *s, unsigned y, unsigned channels) {
    uint8_t *row = s->rows[y % 2] + 1, *prev = s->rows[1 - y % 2] + 1;
    unsigned filter = row[-1];
    if (filter > 4) return -74;
    for (unsigned i = 0; i < s->w * channels; ++i) {
        int a = i >= channels ? row[i - channels] : 0;
        int b = prev[i], c = i >= channels ? prev[i - channels] : 0;
        switch (filter) {
            case 1: row[i] += a; break;
            case 2: row[i] += b; break;
            case 3: row[i] += (a + b) / 2; break;
            case 4: row[i] += paeth(a, b, c); break;
        }
    }
    for (unsigned x = 0; x < s->w; ++x, row += channels)
        sample(s, x, y, row, channels == 4 ? row[3] : 255);
    return 0;
}

// Non-interlaced RGB8 and RGBA8 only. Other representations go to Wuffs.
static int png(Sampler *s, z_stream *z) {
    const uint8_t *p = s->next;
    size_t n = s->left;
    if (n < 33 || memcmp(p, "\x89PNG\r\n\032\n", 8) || big(p+8) != 13 ||
        memcmp(p+12, "IHDR", 4) || crc32(0, p+12, 17) != big(p+29)) return -74;
    if (dimensions(s, big(p+16), big(p+20))) return -27;
    if (p[24] != 8 || (p[25] != 2 && p[25] != 6) || p[26] || p[27] || p[28]) return -95;
    unsigned channels = p[25] == 2 ? 3 : 4, y = 0;
    unsigned stride = s->w * channels + 1;
    int ended = 0;
    z->next_out = s->rows[0];
    z->avail_out = stride;
    for (size_t pos = 33; n - pos >= 12; ) {
        unsigned size = big(p + pos);
        if (size > n - pos - 12) return -74;
        const uint8_t *type = p + pos + 4;
        pos += size + 12;
        if (s->cancel(s->context)) return -125;
        if (crc32(0, type, size + 4) != big(type + 4 + size)) return -74;
        if (!memcmp(type, "IEND", 4)) return !size && ended && y == s->h ? 0 : -74;
        if (!memcmp(type, "tRNS", 4) || !memcmp(type, "acTL", 4)) return -95;
        if (memcmp(type, "IDAT", 4)) {
            if (!(type[0] & 32) && memcmp(type, "PLTE", 4)) return -74;
            continue;
        }
        z->next_in = (Bytef *)(type + 4);
        z->avail_in = size;
        while (z->avail_in) {
            if (s->cancel(s->context)) return -125;
            if (ended) return -74;
            int rc = inflate(z, Z_NO_FLUSH);
            if (rc != Z_OK && rc != Z_STREAM_END) return -74;
            if (z->total_out > (size_t)stride * s->h) return -74;
            if (!z->avail_out) {
                if (unfilter(s, y++, channels)) return -74;
                z->next_out = s->rows[y % 2];
                z->avail_out = stride;
            }
            ended = rc == Z_STREAM_END;
        }
    }
    return -74;
}

int thumbnail_decode(const uint8_t *data, size_t size, void *scratch, uint32_t *out,
                     uint32_t *width, uint32_t *height, int (*cancel)(const void *), const void *ctx) {
    Sampler *s = scratch; // Fresh zeroed, aligned mapping from caller.
    s->next = data;
    s->left = size;
    s->cancel = cancel;
    s->context = ctx;
    int rc;
    if (size >= 3 && data[0] == 255 && data[1] == 216 && data[2] == 255) {
        rc = jpeg(s);
    } else {
        z_stream z = {.zalloc = pool_alloc, .zfree = pool_free, .opaque = s};
        if (inflateInit(&z) != Z_OK) return -12;
        rc = png(s, &z);
        inflateEnd(&z);
    }
    if (rc) return rc;
    *width = s->tw;
    *height = s->th;
    for (unsigned i = 0; i < s->tw * s->th; ++i) {
        Cell c = s->cells[i];
        if (!c.count) return -74;
        out[i] = (c.a / c.count << 24) | (c.r / c.count << 16) |
                 (c.g / c.count << 8) | (c.b / c.count);
    }
    return 0;
}
