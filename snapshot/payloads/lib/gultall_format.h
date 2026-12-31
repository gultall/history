/* Native executable associations. See docs/SYSCALLS.md calls 75–76. */
#ifndef GULTALL_FORMAT_H
#define GULTALL_FORMAT_H
#include "gultall.h"

enum { GULTALL_FORMAT_ADD = 1, GULTALL_FORMAT_REMOVE = 2, GULTALL_FORMAT_MAX = 32 };
typedef struct {
    uint64_t size, version, operation, signature, signature_bytes, launcher, launcher_bytes;
} gultall_format_desc;
_Static_assert(sizeof(gultall_format_desc) == 56, "executable format ABI");

/* Administrator only. Both counted inputs must remain readable through return.
 * Pass NULL and zero for the launcher when removing an exact signature. */
static inline int64_t gultall_format_update(uint64_t operation, const void *signature,
                                            size_t bytes, const char *launcher, size_t length) {
    gultall_format_desc d = {sizeof d, 1, operation, (uintptr_t)signature, bytes,
                             (uintptr_t)launcher, length};
    return gultall_raw(75, (uintptr_t)&d, 0, 0);
}

/* Only in the launcher. Keep output writable and exclusive for the call.
 * Returns bytes copied, zero at EOF or negative errno. Discard output on error. */
static inline int64_t gultall_format_read(uint64_t offset, void *output, size_t length) {
    return gultall_raw(76, offset, (uintptr_t)output, length);
}
#endif
