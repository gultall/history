/* Only the embedded regex engine uses this allocator. Each block owns a
 * mapping and a failed resize leaves the previous block live. */
#include "../../user_memory.h"

typedef union {
    max_align_t align;
    size_t length;
} Block;

void *gultall_onig_malloc(size_t length) {
    if (!length) length = 1;
    if (length > SIZE_MAX - sizeof(Block) - 4095) return NULL;
    size_t bytes = (length + sizeof(Block) + 4095) & ~(size_t)4095;
    int64_t address = gultall_allocate(0, bytes, 3);
    if (address < 0) return NULL;
    Block *block = (void *)(uintptr_t)address;
    block->length = length;
    return block + 1;
}

void gultall_onig_free(void *address) {
    if (!address) return;
    Block *block = (Block *)address - 1;
    size_t bytes = (block->length + sizeof(Block) + 4095) & ~(size_t)4095;
    gultall_release((uintptr_t)block, bytes);
}

void *gultall_onig_calloc(size_t count, size_t length) {
    if (length && count > SIZE_MAX / length) return NULL;
    /* Anonymous mappings start zeroed. */
    return gultall_onig_malloc(count * length);
}

void *memcpy(void *dest, const void *source, size_t length);

void *gultall_onig_realloc(void *address, size_t length) {
    if (!address) return gultall_onig_malloc(length);
    Block *block = (Block *)address - 1;
    if (length <= block->length) return address;
    void *replacement = gultall_onig_malloc(length);
    if (!replacement) return NULL;
    memcpy(replacement, address, block->length);
    gultall_onig_free(address);
    return replacement;
}

size_t gultall_onig_strlen(const char *text) {
    const char *end = text;
    while (*end) ++end;
    return (size_t)(end - text);
}

int gultall_onig_strcmp(const char *left, const char *right) {
    while (*left && *left == *right) {
        ++left;
        ++right;
    }
    return (unsigned char)*left - (unsigned char)*right;
}
