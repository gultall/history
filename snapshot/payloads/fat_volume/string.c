#include "string.h"

int memcmp(const void *left, const void *right, size_t size) {
    const unsigned char *a = left, *b = right;
    for (; size != 0; size--, a++, b++) {
        if (*a != *b) return (int)*a - (int)*b;
    }
    return 0;
}

int strcmp(const char *left, const char *right) {
    while (*left && *left == *right) { left++; right++; }
    return (unsigned char)*left - (unsigned char)*right;
}

size_t strlen(const char *text) {
    const char *end = text;
    while (*end) end++;
    return (size_t)(end - text);
}

char *strchr(const char *text, int character) {
    do {
        if (*text == (char)character) return (char *)text;
    } while (*text++);
    return NULL;
}
