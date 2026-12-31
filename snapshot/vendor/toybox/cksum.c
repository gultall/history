/* Toybox 0.8.12 toys/posix/cksum.c and lib/lib.c.
 * Copyright 2008 Rob Landley <rob@landley.net>
 */
#include "gultall.h"

static void crc_init(unsigned table[256], bool little_endian) {
    for (unsigned i = 0; i < 256; ++i) {
        unsigned c = little_endian ? i : i << 24;
        for (unsigned j = 0; j < 8; ++j)
            if (little_endian) c = c & 1 ? (c >> 1) ^ 0xedb88320 : c >> 1;
            else c = c & 0x80000000 ? (c << 1) ^ 0x04c11db7 : c << 1;
        table[i] = c;
    }
}

static int64_t do_cksum(input *source, const char *name, size_t operands) {
#ifdef TOYBOX_CRC32
    const bool hex = true, preinvert = true, little = true, no_length = true, postinvert = true;
#else
    bool hex = flag("hex"), preinvert = flag("preinvert"), little = flag("little");
    bool no_length = flag("no-length"), postinvert = !flag("no-invert");
#endif
    unsigned table[256], crc = preinvert ? ~0u : 0;
    uint64_t length = 0;
    static unsigned char bytes[4096];
    crc_init(table, little);
    for (;;) {
        int64_t size = input_read(source, bytes, sizeof bytes);
        if (size < 0) return size;
        bool done = size == 0;
        if (done) {
            if (no_length) break;
            for (uint64_t value = length; value; value >>= 8) bytes[size++] = value;
        } else {
            if ((uint64_t)size > UINT64_MAX - length) return -75;
            length += size;
        }
        for (int64_t i = 0; i < size; ++i)
            crc = little ? table[(crc ^ bytes[i]) & 255] ^ (crc >> 8)
                         : (crc << 8) ^ table[(crc >> 24) ^ bytes[i]];
        if (done) break;
    }
    if (postinvert) crc = ~crc;
    if (hex) hex_number(crc, 8);
    else number(crc);
    if (!no_length) { text(" "); number(length); }
#ifdef TOYBOX_CRC32
    // The upstream crc32 alias suppresses the name for one explicit operand.
    bool named = operands > 1;
#else
    bool named = operands != 0;
#endif
    if (named) { text(" "); text(name); }
    text("\n");
    return 0;
}

int payload_main(const gultall_startup *startup) {
#ifdef TOYBOX_CRC32
    return filter_inputs(startup, "crc32", do_cksum);
#else
    return filter_inputs(startup, "cksum", do_cksum);
#endif
}
