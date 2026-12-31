#ifndef GULTALL_IMAGE_DECODE_H
#define GULTALL_IMAGE_DECODE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

typedef struct ImageDecoder ImageDecoder;
typedef struct {
    const uint32_t *pixels; // Top-down, tightly packed premultiplied ARGB.
    uint32_t width;
    uint32_t height;
    uint32_t delay_ms; // 0 when no advancement is scheduled.
} ImageFrame;

// Open publishes a decoder and its first complete frame only on success.
// The caller owns the decoder and must call image_close. The same immutable
// source bytes must be provided to every advance, but pointers to the source
// are never retained across calls. Only a GIF retains decoding state.
int image_open(const uint8_t *bytes, size_t length, bool animate,
               ImageDecoder **decoder, ImageFrame *frame);
// Additionally reject dimensions above max_side before allocating or decoding
// the canvas, including the outer canvas of an animated WebP.
int image_open_bounded(const uint8_t *bytes, size_t length, bool animate,
                       uint32_t max_side, ImageDecoder **decoder, ImageFrame *frame);
// Returns 1 for a new frame, 0 for end, or a negative error. Frame storage is
// borrowed until the next advance or close. After an error only close is valid.
// Each decoder is private to one owner. Calls on separate decoders do not share
// mutable state.
int image_advance(ImageDecoder *decoder, const uint8_t *bytes, size_t length,
                  ImageFrame *frame);
void image_close(ImageDecoder *decoder);

enum { IMAGE_INPUT_LIMIT = 64 * 1024 * 1024 };
#endif
