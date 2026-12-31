/* Toybox 0.8.12 toys/other/base64.c.
 * Copyright 2014 Rob Landley <rob@landley.net>
 */
#include "gultall.h"

static const char alphabet[] = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

static void wrap(unsigned char byte, uint64_t width, uint64_t *column) {
    put(&byte, 1);
    if (width && ++*column == width) {
        *column = 0;
        text("\n");
    }
}

static int64_t do_base(input *source, const char *name, size_t operands) {
    (void)name;
    (void)operands;
    bool decode = flag("decode"), ignore = flag("ignore");
    uint64_t width = option_number("wrap"), column = 0;
    unsigned out = 0, bits = 0, symbols = 0;
    static unsigned char buffer[4096];
    while (!output_failed) {
        int64_t size = input_read(source, buffer, sizeof buffer);
        if (size < 0) return size;
        if (!size) break;
        for (int64_t i = 0; i < size && !output_failed; ++i) {
            unsigned char byte = buffer[i];
            if (decode) {
                if (byte == '=') return 0;
                unsigned value = 0;
                while (value < 64 && (unsigned char)alphabet[value] != byte) ++value;
                if (value == 64) {
                    if (byte == '\n' || ignore) continue;
                    return -22;
                }
                out = (out << 6) + value;
                bits += 6;
                if (bits >= 8) {
                    unsigned char decoded = out >> (bits -= 8);
                    put(&decoded, 1);
                    out &= (1u << bits) - 1;
                }
            } else {
                out = (out << 8) + byte;
                bits += 8;
                while (bits >= 6) {
                    wrap(alphabet[out >> (bits -= 6)], width, &column);
                    symbols = (symbols + 1) & 3;
                    out &= (1u << bits) - 1;
                }
            }
        }
    }
    if (!decode) {
        if (bits) {
            wrap(alphabet[out << (6 - bits)], width, &column);
            ++symbols;
        }
        while (symbols++ & 3) wrap('=', width, &column);
        if (column) text("\n");
    }
    return 0;
}

int payload_main(const gultall_startup *startup) {
    return filter_inputs(startup, "base64", do_base);
}
