/* Toybox 0.8.12 toys/lsb/md5sum.c and lib/hash.c SHA-256 transform.
 * Copyright 2012, 2021 Rob Landley <rob@landley.net>
 */
#include "gultall.h"

typedef struct {
    unsigned state[8];
    union { unsigned words[16]; unsigned char bytes[64]; } block;
    uint64_t length;
} sha256;

static const unsigned round_constants[64] = {
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5,
    0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3,
    0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc,
    0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
    0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
    0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3,
    0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5,
    0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208,
    0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
};

static unsigned ror(unsigned value, unsigned count) {
    return (value >> count) | (value << (32 - count));
}

static void sha2_32_transform(sha256 *hash)
{
  unsigned block[64], s0, s1, S0, S1, ch, maj, temp1, temp2, rot[8];
  int i;

  for (i = 0; i<16; i++) block[i] = __builtin_bswap32(hash->block.words[i]);

  // Extend the message schedule array beyond first 16 words
  for (i = 16; i<64; i++) {
    s0 = ror(block[i-15], 7) ^ ror(block[i-15], 18) ^ (block[i-15] >> 3);
    s1 = ror(block[i-2], 17) ^ ror(block[i-2], 19) ^ (block[i-2] >> 10);
    block[i] = block[i-16] + s0 + block[i-7] + s1;
  }
  // Copy context->state.i32[] to working vars
  for (i = 0; i<8; i++) rot[i] = hash->state[i];
  // 64 rounds
  for (i = 0; i<64; i++) {
    S1 = ror(rot[4],6) ^ ror(rot[4],11) ^ ror(rot[4], 25);
    ch = (rot[4] & rot[5]) ^ ((~ rot[4]) & rot[6]);
    temp1 = rot[7] + S1 + ch + round_constants[i] + block[i];
    S0 = ror(rot[0],2) ^ ror(rot[0],13) ^ ror(rot[0], 22);
    maj = (rot[0] & rot[1]) ^ (rot[0] & rot[2]) ^ (rot[1] & rot[2]);
    temp2 = S0 + maj;
    for (int j = 7; j > 0; --j) rot[j] = rot[j - 1];
    rot[4] += temp1;
    rot[0] = temp1 + temp2;
  }

  // Add the previous values of state.i32[]
  for (i = 0; i<8; i++) hash->state[i] += rot[i];
}

static void hash_update(sha256 *hash, const unsigned char *bytes, size_t count) {
    while (count) {
        size_t start = hash->length % sizeof hash->block.bytes;
        size_t room = sizeof hash->block.bytes - start;
        size_t step = count < room ? count : room;
        memcpy(hash->block.bytes + start, bytes, step);
        hash->length += step;
        bytes += step;
        count -= step;
        if (step == room) sha2_32_transform(hash);
    }
}

static int64_t digest(input *source, char result[64]) {
    sha256 hash = {.state = {0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a,
                             0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19}};
    static unsigned char buffer[4096];
    for (;;) {
        int64_t count = input_read(source, buffer, sizeof buffer);
        if (count < 0) return count;
        if (!count) break;
        if ((uint64_t)count > UINT64_MAX / 8 - hash.length) return -75;
        hash_update(&hash, buffer, count);
    }
    uint64_t length = __builtin_bswap64(hash.length * 8);
    unsigned char padding[64] = {0x80};
    size_t tail = hash.length % 64;
    hash_update(&hash, padding, tail < 56 ? 56 - tail : 120 - tail);
    hash_update(&hash, (const unsigned char *)&length, sizeof length);
    static const char digits[] = "0123456789abcdef";
    for (size_t i = 0; i < 8; ++i)
        for (unsigned j = 0; j < 8; ++j)
            result[i * 8 + j] = digits[(hash.state[i] >> (28 - j * 4)) & 15];
    return 0;
}

static int64_t print_hash(input *source, const char *name, size_t operands) {
    (void)operands;
    bool brief = flag("brief");
    if (!brief) {
        for (const char *p = name; *p; ++p)
            if (*p == '\n') return -22;
    }
    char sum[64];
    int64_t result = digest(source, sum);
    if (result < 0) return result;
    put(sum, sizeof sum);
    if (!brief) { text("  "); text(name); }
    text("\n");
    return 0;
}

static int64_t check_line(user_buffer *line, bool manifest_stdin) {
    if (line->length && line->data[line->length - 1] == '\n') --line->length;
    if (line->length < 66) return -22;
    for (size_t i = 0; i < 64; ++i) {
        unsigned char byte = ascii_lower(line->data[i]);
        if (!((byte >= '0' && byte <= '9') || (byte >= 'a' && byte <= 'f'))) return -22;
    }
    if (!ascii_space(line->data[64])) return -22;
    // The writer emits two spaces. A single whitespace separator also works
    // for hand-written records. Every subsequent byte belongs to the name.
    size_t start = line->data[64] == ' ' && line->data[65] == ' ' ? 66 : 65;
    if (start == line->length) return -22;
    for (size_t i = start; i < line->length; ++i)
        if (!line->data[i]) return -22;
    if (!user_append(line, "", 1)) return -12;
    const char *name = (const char *)line->data + start;
    // A manifest arriving on stdin cannot also use stdin as file data.
    if (manifest_stdin && user_equal(name, "-")) return -22;
    static input item;
    char actual[64];
    int64_t result = input_open(&item, name);
    if (!result) result = digest(&item, actual);
    input_close(&item);
    bool failed = result < 0 ||
        bytes_compare(line->data, 64, (const unsigned char *)actual, 64, true) != 0;
    if (result < 0) error("sha256sum", name, result);
    if (!flag("status")) { text(name); text(failed ? ": FAILED\n" : ": OK\n"); }
    return failed;
}

static int64_t check_manifest(input *source, const char *name, size_t operands) {
    (void)operands;
    user_buffer line = {0};
    bool failed = false, seen = false;
    int64_t result = 0;
    while (!output_failed && (result = input_line(source, &line, '\n')) > 0) {
        seen = true;
        result = check_line(&line, !source->file.handle);
        if (result == -12) break;
        if (result < 0) error("sha256sum", name, result);
        if (result) failed = true;
    }
    user_free(&line);
    if (result < 0) return result;
    return !seen ? -22 : failed;
}

int payload_main(const gultall_startup *startup) {
    bool check = flag("check");
    if (flag("status") && !check) return usage("sha256sum -c [-s] [FILE...]");
    return filter_inputs(startup, "sha256sum", check ? check_manifest : print_hash);
}
