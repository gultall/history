#pragma once
#include <stddef.h>

/* Freestanding declarations for the operations used by the reference core. */
void *memcpy(void *restrict dest, const void *restrict source, size_t length);
void *memset(void *dest, int value, size_t length);
size_t strlen(const char *string);
