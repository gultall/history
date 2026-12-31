#include "password.h"
#include "../gultall.h"
#include "argon2.h"
#include <stdlib.h>

enum { WORK_BYTES = 64 * 1024 * 1024 };

void *gultall_argon2_no_heap(size_t length __attribute__((unused))) { return NULL; }
void gultall_argon2_no_free(void *address __attribute__((unused))) {}

static void erase(volatile uint8_t *bytes, size_t length) {
    while (length--)
        *bytes++ = 0;
}

static int work_allocate(uint8_t **memory, size_t bytes) {
    *memory = NULL;
    if (bytes != WORK_BYTES)
        return -1;
    int64_t address = gultall_allocate(0, bytes, 3);
    if (address <= 0)
        return -1;
    *memory = (uint8_t *)(uintptr_t)address;
    return 0;
}

static void work_release(uint8_t *memory, size_t bytes) {
    /* Argon2 clears its full workspace before calling this function. */
    gultall_release((uintptr_t)memory, bytes);
}

int gultall_password_hash(uint8_t *password, size_t length, const uint8_t salt[16],
                        uint8_t hash[32]) {
    int result = ARGON2_PWD_TOO_LONG;
    if (length <= UINT32_MAX) {
        uint8_t salt_copy[16];
        for (size_t i = 0; i < sizeof salt_copy; ++i)
            salt_copy[i] = salt[i];
        argon2_context ctx = {
            .out = hash, .outlen = 32, .pwd = password, .pwdlen = (uint32_t)length,
            .salt = salt_copy, .saltlen = sizeof salt_copy, .t_cost = 3,
            .m_cost = WORK_BYTES / 1024, .lanes = 4, .threads = 1,
            .version = ARGON2_VERSION_13, .allocate_cbk = work_allocate,
            .free_cbk = work_release, .flags = ARGON2_FLAG_CLEAR_PASSWORD,
        };
        result = argon2_ctx(&ctx, Argon2_id);
    }
    erase(password, length);
    if (result == ARGON2_OK)
        return 0;
    erase(hash, 32);
    return result == ARGON2_MEMORY_ALLOCATION_ERROR ? -12 : -22;
}
