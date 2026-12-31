#ifndef GULTALL_IMAGE_STRING_H
#define GULTALL_IMAGE_STRING_H
#include <stddef.h>
void *memcpy(void *restrict dst, const void *restrict src, size_t count);
void *memmove(void *dst, const void *src, size_t count);
void *memset(void *dst, int value, size_t count);
int memcmp(const void *left, const void *right, size_t count);
int strcmp(const char *left, const char *right);
#endif
