#ifndef GULTALL_FAT_VOLUME_STRING_H
#define GULTALL_FAT_VOLUME_STRING_H

#include <stddef.h>

void *memcpy(void *destination, const void *source, size_t count);
void *memset(void *destination, int value, size_t count);
int memcmp(const void *left, const void *right, size_t count);
int strcmp(const char *left, const char *right);
size_t strlen(const char *text);
char *strchr(const char *text, int character);

#endif
