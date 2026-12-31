#include "platform.h"

size_t gultall_ft_strlen(const char *text) {
    const char *end = text;
    while (*end)
        ++end;
    return (size_t)(end - text);
}

int gultall_ft_strcmp(const char *left, const char *right) {
    while (*left && *left == *right) {
        ++left;
        ++right;
    }
    return (unsigned char)*left - (unsigned char)*right;
}

/* With optional formats disabled, the sole caller sorts at most 255 hdmx
 * records. Insertion sort needs neither stack scratch nor allocation. */
void gultall_ft_sort(void *data, size_t count, size_t size,
                   int (*compare)(const void *, const void *)) {
    unsigned char *bytes = data;
    for (size_t i = 1; i < count; ++i) {
        for (size_t j = i; j && compare(bytes + (j - 1) * size, bytes + j * size) > 0; --j) {
            unsigned char *left = bytes + (j - 1) * size;
            unsigned char *right = left + size;
            for (size_t k = 0; k < size; ++k) {
                unsigned char byte = left[k];
                left[k] = right[k];
                right[k] = byte;
            }
        }
    }
}

const char *gultall_ft_strstr(const char *text, const char *needle) {
    do {
        const char *cursor = text;
        const char *part = needle;
        while (*part && *cursor == *part) {
            ++cursor;
            ++part;
        }
        if (!*part)
            return text;
    } while (*text++);
    return NULL;
}

int gultall_ft_strncmp(const char *left, const char *right, size_t count) {
    for (; count; --count, ++left, ++right) {
        int difference = (unsigned char)*left - (unsigned char)*right;
        if (difference || !*left)
            return difference;
    }
    return 0;
}
