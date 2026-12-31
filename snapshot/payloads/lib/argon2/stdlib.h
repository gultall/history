#pragma once
#include <stddef.h>

/* Only the unused upstream allocation path refers to these symbols. */
void *gultall_argon2_no_heap(size_t length);
void gultall_argon2_no_free(void *address);
#define malloc gultall_argon2_no_heap
#define free gultall_argon2_no_free
