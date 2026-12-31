// Memory-only, per-image interface to the vendored Wuffs decoders.
#include "image_decode.h"
#ifndef GULTALL_IMAGE_HOST
#include "gultall.h"
#endif

#define WUFFS_IMPLEMENTATION
#define WUFFS_CONFIG__STATIC_FUNCTIONS
#define WUFFS_CONFIG__AVOID_CPU_ARCH
#define WUFFS_CONFIG__MODULES
#define WUFFS_CONFIG__MODULE__BASE
#define WUFFS_CONFIG__MODULE__BMP
#define WUFFS_CONFIG__MODULE__CRC32
#define WUFFS_CONFIG__MODULE__ADLER32
#define WUFFS_CONFIG__MODULE__DEFLATE
#define WUFFS_CONFIG__MODULE__GIF
#define WUFFS_CONFIG__MODULE__JPEG
#define WUFFS_CONFIG__MODULE__LZW
#define WUFFS_CONFIG__MODULE__PNG
#define WUFFS_CONFIG__MODULE__VP8
#define WUFFS_CONFIG__MODULE__WEBP
#define WUFFS_CONFIG__MODULE__ZLIB
#include "wuffs-v0.4.c"

enum {
    INVALID_IMAGE = -74,
    LARGE_IMAGE = -27,
    NO_MEMORY = -12,
    UNSUPPORTED_IMAGE = -95,
    MAX_PIXELS = 32 * 1024 * 1024, // Includes an 8K UHD canvas.
    MAX_WORK = 256 * 1024 * 1024,
    MAX_DECODE_BYTES = 320 * 1024 * 1024,
    MIN_FRAME_MS = 20
};

typedef struct {
    wuffs_base__image_decoder *decoder;
    wuffs_base__pixel_buffer target;
    uint8_t *work;
    size_t work_size;
    size_t offset;
    wuffs_base__frame_config last;
    uint32_t plays;
    uint32_t *restore;
} Playback;

struct ImageDecoder {
    Playback *playback;
    uint32_t *pixels;
    size_t pixel_bytes;
    uint32_t width;
    uint32_t height;
    uint32_t max_side;
};

// Fresh native mappings are zeroed. The header belongs to this allocator and
// retains the exact extent for release, including on partial initialization.
static void *allocate(size_t bytes) {
#ifdef GULTALL_IMAGE_HOST
    return calloc(1, bytes);
#else
    const size_t page = 4096;
    const size_t length = (bytes + sizeof(max_align_t) + page - 1) & ~(page - 1);
    int64_t address = gultall_allocate(0, length, 3);
    if (address <= 0)
        return NULL;
    max_align_t *header = (void *)(uintptr_t)address;
    memcpy(header, &length, sizeof(length));
    return header + 1;
#endif
}

static void release(void *ptr) {
    if (!ptr)
        return;
#ifdef GULTALL_IMAGE_HOST
    free(ptr);
#else
    max_align_t *header = (max_align_t *)ptr - 1;
    size_t length;
    memcpy(&length, header, sizeof(length));
    gultall_release((uintptr_t)header, length);
#endif
}

static void stop(ImageDecoder *image) {
    Playback *p = image->playback;
    if (p) {
        release(p->restore);
        release(p->work);
        release(p->decoder);
        release(p);
        image->playback = NULL;
    }
}

void image_close(ImageDecoder *image) {
    if (image) {
        stop(image);
        release(image->pixels);
        release(image);
    }
}

static wuffs_base__io_buffer reader(const uint8_t *bytes, size_t length) {
    // The Wuffs reader does not write to the source slice.
    return wuffs_base__ptr_u8__reader((uint8_t *)bytes, length, true);
}

static int start(Playback *p, int32_t format) {
    wuffs_base__status status;
#define DECODER(type)                                                          \
    do {                                                                       \
        wuffs_##type##__decoder *d = allocate(sizeof(*d));                      \
        if (!d)                                                                \
            return NO_MEMORY;                                                  \
        status = wuffs_##type##__decoder__initialize(                          \
            d, sizeof(*d), WUFFS_VERSION, WUFFS_INITIALIZE__ALREADY_ZEROED);     \
        if (status.repr) {                                                     \
            release(d);                                                        \
            return INVALID_IMAGE;                                              \
        }                                                                      \
        p->decoder = wuffs_##type##__decoder__upcast_as__wuffs_base__image_decoder(d); \
    } while (0)
    switch (format) {
    case WUFFS_BASE__FOURCC__BMP:  DECODER(bmp);  break;
    case WUFFS_BASE__FOURCC__GIF:  DECODER(gif);  break;
    case WUFFS_BASE__FOURCC__JPEG: DECODER(jpeg); break;
    case WUFFS_BASE__FOURCC__PNG:  DECODER(png);  break;
    case WUFFS_BASE__FOURCC__WEBP: DECODER(webp); break;
    default: return UNSUPPORTED_IMAGE;
    }
#undef DECODER
    return 0;
}

static bool canvas_size(uint32_t width, uint32_t height, size_t *length) {
    uint64_t pixels = (uint64_t)width * height;
    if (!pixels || pixels > MAX_PIXELS)
        return false;
    *length = (size_t)pixels * sizeof(uint32_t);
    return true;
}

static int configure(ImageDecoder *image, wuffs_base__io_buffer *input,
                     size_t temporary_bytes) {
    Playback *p = image->playback;
    wuffs_base__image_config image_config = {0};
    if (wuffs_base__image_decoder__decode_image_config(
            p->decoder, &image_config, input).repr ||
        !wuffs_base__image_config__is_valid(&image_config))
        return INVALID_IMAGE;
    image->width = wuffs_base__pixel_config__width(&image_config.pixcfg);
    image->height = wuffs_base__pixel_config__height(&image_config.pixcfg);
    uint64_t work_size = wuffs_base__image_decoder__workbuf_len(p->decoder).max_incl;
    if (image->width > image->max_side || image->height > image->max_side ||
        !canvas_size(image->width, image->height, &image->pixel_bytes) ||
        work_size > MAX_WORK ||
        work_size + image->pixel_bytes + temporary_bytes > MAX_DECODE_BYTES)
        return LARGE_IMAGE;

    image->pixels = allocate(image->pixel_bytes);
    p->work_size = (size_t)work_size;
    p->work = p->work_size ? allocate(p->work_size) : NULL;
    if (!image->pixels || (p->work_size && !p->work))
        return NO_MEMORY;

    wuffs_base__pixel_config__set(&image_config.pixcfg,
        WUFFS_BASE__PIXEL_FORMAT__BGRA_PREMUL,
        WUFFS_BASE__PIXEL_SUBSAMPLING__NONE, image->width, image->height);
    return wuffs_base__pixel_buffer__set_from_slice(
        &p->target, &image_config.pixcfg, wuffs_base__make_slice_u8(
            (uint8_t *)image->pixels, image->pixel_bytes)).repr ? INVALID_IMAGE : 0;
}

static void clear_rect(ImageDecoder *image, wuffs_base__rect_ie_u32 rect, uint32_t color) {
    uint32_t right = rect.max_excl_x < image->width ? rect.max_excl_x : image->width;
    uint32_t bottom = rect.max_excl_y < image->height ? rect.max_excl_y : image->height;
    for (uint32_t y = rect.min_incl_y; y < bottom; ++y)
        for (uint32_t x = rect.min_incl_x; x < right; ++x)
            image->pixels[(size_t)y * image->width + x] = color;
}

static int decode_frame(ImageDecoder *image, wuffs_base__io_buffer *input,
                        bool animate, ImageFrame *frame) {
    Playback *p = image->playback;
    wuffs_base__frame_config next = {0};
    wuffs_base__status status =
        wuffs_base__image_decoder__decode_frame_config(p->decoder, &next, input);
    if (status.repr == wuffs_base__note__end_of_data)
        return 0;
    if (status.repr)
        return INVALID_IMAGE;

    if (!wuffs_base__frame_config__index(&next)) {
        clear_rect(image, wuffs_base__make_rect_ie_u32(0, 0, image->width, image->height),
                   wuffs_base__frame_config__background_color(&next));
    } else {
        switch (wuffs_base__frame_config__disposal(&p->last)) {
        case WUFFS_BASE__ANIMATION_DISPOSAL__RESTORE_BACKGROUND:
            clear_rect(image, wuffs_base__frame_config__bounds(&p->last),
                       wuffs_base__frame_config__background_color(&p->last));
            break;
        case WUFFS_BASE__ANIMATION_DISPOSAL__RESTORE_PREVIOUS:
            memcpy(image->pixels, p->restore, image->pixel_bytes);
            break;
        }
    }

    if (animate && wuffs_base__frame_config__disposal(&next) ==
                   WUFFS_BASE__ANIMATION_DISPOSAL__RESTORE_PREVIOUS) {
        if (image->pixel_bytes * 2 + p->work_size + input->data.len > MAX_DECODE_BYTES)
            return LARGE_IMAGE;
        if (!p->restore)
            p->restore = allocate(image->pixel_bytes);
        if (!p->restore)
            return NO_MEMORY;
        memcpy(p->restore, image->pixels, image->pixel_bytes);
    }
    wuffs_base__pixel_blend blend = wuffs_base__frame_config__overwrite_instead_of_blend(&next)
        ? WUFFS_BASE__PIXEL_BLEND__SRC : WUFFS_BASE__PIXEL_BLEND__SRC_OVER;
    status = wuffs_base__image_decoder__decode_frame(p->decoder, &p->target,
        input, blend, wuffs_base__make_slice_u8(p->work, p->work_size), NULL);
    if (status.repr)
        return INVALID_IMAGE;
    p->last = next;
    p->offset = input->meta.ri;
    uint32_t delay = wuffs_base__frame_config__duration(&next) / WUFFS_BASE__FLICKS_PER_MILLISECOND;
    if (animate && delay < MIN_FRAME_MS)
        delay = MIN_FRAME_MS;
    *frame = (ImageFrame){image->pixels, image->width, image->height, animate ? delay : 0};
    return 1;
}

static uint32_t load_le(const uint8_t *p, unsigned bytes) {
    uint32_t value = 0;
    for (unsigned i = 0; i < bytes; ++i)
        value |= (uint32_t)p[i] << (8 * i);
    return value;
}

static void store_le(uint8_t *p, uint32_t value, unsigned bytes) {
    for (unsigned i = 0; i < bytes; ++i)
        p[i] = (uint8_t)(value >> (8 * i));
}

typedef struct {
    uint32_t width, height;
    uint32_t x, y, w, h;
    size_t bytes;
} WebpCanvas;

// Decode one complete frame with an ordinary RIFF header. A VP8L bitstream
// embeds its own dimensions and alpha. Lossy frames with a separate ALPH
// chunk require a VP8X header.
static int decode_webp_region(ImageDecoder *image, const uint8_t *source,
                              size_t source_length, const uint8_t *chunks,
                              size_t chunks_length, WebpCanvas canvas,
                              ImageFrame *frame) {
    bool lossless = !memcmp(chunks, "VP8L", 4);
    size_t header = lossless ? 12 : 30;
    size_t still_length = header + chunks_length;
    uint8_t *still = allocate(still_length);
    if (!still)
        return NO_MEMORY;
    memcpy(still, source, header);
    store_le(still + 4, (uint32_t)(still_length - 8), 4);
    if (!lossless) {
        still[20] = !memcmp(chunks, "ALPH", 4) ? 0x10 : 0;
        store_le(still + 24, canvas.w - 1, 3);
        store_le(still + 27, canvas.h - 1, 3);
    }
    memcpy(still + header, chunks, chunks_length);
    wuffs_base__io_buffer input = reader(still, still_length);
    bool full = !canvas.x && !canvas.y && canvas.w == canvas.width &&
                canvas.h == canvas.height;
    size_t other = source_length + still_length + (full ? 0 : canvas.bytes);
    int result = configure(image, &input, other);
    if (result == 0) {
        if (image->width != canvas.w || image->height != canvas.h)
            result = INVALID_IMAGE;
        else
            result = decode_frame(image, &input, false, frame);
    }
    release(still);
    if (result <= 0)
        return result == 0 ? INVALID_IMAGE : result;
    if (full)
        return 1;

    // The ANIM background is a display hint. Leave the unused part of the
    // logical canvas transparent, as an ordinary frame decoder would.
    stop(image);
    uint32_t *pixels = allocate(canvas.bytes);
    if (!pixels)
        return NO_MEMORY;
    for (uint32_t row = 0; row < canvas.h; ++row)
        memcpy(pixels + (size_t)(canvas.y + row) * canvas.width + canvas.x,
               image->pixels + (size_t)row * canvas.w, canvas.w * sizeof(uint32_t));
    release(image->pixels);
    image->pixels = pixels;
    image->pixel_bytes = canvas.bytes;
    image->width = canvas.width;
    image->height = canvas.height;
    *frame = (ImageFrame){pixels, canvas.width, canvas.height, 0};
    return 1;
}

// Wuffs exposes a still image decoder. For animation, extract the first
// ANMF frame. Also normalize VP8X+VP8L files that declare alpha in VP8X:
// Wuffs alpha.12 interprets that flag as requiring a lossy ALPH chunk.
static int first_webp_frame(ImageDecoder *image, const uint8_t *bytes, size_t length,
                            ImageFrame *frame) {
    if (length < 30 || memcmp(bytes + 12, "VP8X", 4) || !(bytes[20] & 0x12))
        return 0; // Ordinary WebP.
    bool animated = (bytes[20] & 2) != 0;
    uint64_t extent = (uint64_t)load_le(bytes + 4, 4) + 8;
    if (extent > length || extent < 30 || load_le(bytes + 16, 4) != 10 ||
        (bytes[20] & 0xc1) || load_le(bytes + 21, 3))
        return INVALID_IMAGE;
    WebpCanvas canvas = {
        .width = load_le(bytes + 24, 3) + 1,
        .height = load_le(bytes + 27, 3) + 1
    };
    if (canvas.width > image->max_side || canvas.height > image->max_side ||
        !canvas_size(canvas.width, canvas.height, &canvas.bytes))
        return LARGE_IMAGE;

    bool has_anim = false;
    for (size_t pos = 30; extent - pos >= 8;) {
        const uint8_t *chunk = bytes + pos;
        size_t size = load_le(chunk + 4, 4);
        size_t padded = size + (size & 1);
        if (padded > extent - pos - 8)
            return INVALID_IMAGE;
        if (!animated) {
            if (!memcmp(chunk, "ALPH", 4) || !memcmp(chunk, "VP8 ", 4))
                return 0; // Normal extended lossy WebP.
            if (!memcmp(chunk, "VP8L", 4)) {
                canvas.w = canvas.width;
                canvas.h = canvas.height;
                return decode_webp_region(image, bytes, length, chunk, 8 + padded, canvas, frame);
            }
        } else if (!memcmp(chunk, "ANIM", 4)) {
            if (has_anim || size != 6)
                return INVALID_IMAGE;
            has_anim = true;
        } else if (!memcmp(chunk, "ANMF", 4)) {
            const uint8_t *data = chunk + 8;
            if (!has_anim || size < 24 || (size & 1) || (data[15] & 0xfc))
                return INVALID_IMAGE;
            canvas.x = 2 * load_le(data, 3);
            canvas.y = 2 * load_le(data + 3, 3);
            canvas.w = load_le(data + 6, 3) + 1;
            canvas.h = load_le(data + 9, 3) + 1;
            if (canvas.x >= canvas.width || canvas.y >= canvas.height ||
                canvas.w > canvas.width - canvas.x || canvas.h > canvas.height - canvas.y)
                return INVALID_IMAGE;
            return decode_webp_region(image, bytes, length, data + 16, size - 16, canvas, frame);
        }
        pos += 8 + padded;
    }
    return INVALID_IMAGE;
}

int image_open_bounded(const uint8_t *bytes, size_t length, bool animate,
                       uint32_t max_side, ImageDecoder **decoder, ImageFrame *frame) {
    if (!length || length > IMAGE_INPUT_LIMIT)
        return length ? LARGE_IMAGE : INVALID_IMAGE;
    wuffs_base__io_buffer input = reader(bytes, length);
    int32_t format = wuffs_base__magic_number_guess_fourcc(input.data, true);
    ImageDecoder *image = allocate(sizeof(*image));
    if (!image)
        return NO_MEMORY;
    image->max_side = max_side;
    image->playback = allocate(sizeof(*image->playback));
    int result = image->playback ? start(image->playback, format) : NO_MEMORY;
    animate = animate && format == WUFFS_BASE__FOURCC__GIF;
    if (!result && format == WUFFS_BASE__FOURCC__WEBP)
        result = first_webp_frame(image, bytes, length, frame);
    if (!result) {
        result = configure(image, &input, length);
        if (!result) {
            image->playback->plays = 1;
            result = decode_frame(image, &input, animate, frame);
            if (!result)
                result = INVALID_IMAGE;
        }
    }
    if (result < 0) {
        image_close(image);
        return result;
    }
    if (!animate)
        stop(image);
    *decoder = image;
    return 0;
}

int image_open(const uint8_t *bytes, size_t length, bool animate,
               ImageDecoder **decoder, ImageFrame *frame) {
    return image_open_bounded(bytes, length, animate, UINT32_MAX, decoder, frame);
}

int image_advance(ImageDecoder *image, const uint8_t *bytes, size_t length,
                  ImageFrame *frame) {
    Playback *p = image->playback;
    if (!p)
        return 0;
    wuffs_base__io_buffer input = reader(bytes, length);
    input.meta.ri = p->offset;
    int result = decode_frame(image, &input, true, frame);
    if (result != 0)
        return result;
    uint64_t frames = wuffs_base__image_decoder__num_decoded_frame_configs(p->decoder);
    uint32_t plays = wuffs_base__image_decoder__num_animation_loops(p->decoder);
    if (frames <= 1 || (plays && p->plays >= plays)) {
        stop(image);
        return 0;
    }

    // A new play starts from the logical screen background. Keep the buffers
    // and reinitialize the codec rather than caching unbounded decoded frames.
    wuffs_gif__decoder *gif = (wuffs_gif__decoder *)p->decoder;
    input.meta.ri = 0;
    if (wuffs_gif__decoder__initialize(gif, sizeof(*gif), WUFFS_VERSION, 0).repr ||
        wuffs_base__image_decoder__decode_image_config(p->decoder, NULL, &input).repr)
        return INVALID_IMAGE;
    if (plays)
        ++p->plays;
    result = decode_frame(image, &input, true, frame);
    return result == 0 ? INVALID_IMAGE : result;
}
