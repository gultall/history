#pragma once
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

// All borrowed ranges last until the notice closes.
struct crash_info {
    const uint8_t *path, *module_path, *digest;
    size_t length, module_length;
    uint64_t pid, tid, pc, bias, reason, vector;
    uint64_t general[16]; /* AX, BX, CX, DX, SI, DI, BP, SP, R8 through R15 */
    uint64_t flags, cs, ss, error, address;
    int truncated, module_truncated;
};

int watch_crashes(void);
int show_notice(const struct crash_info *);
int personal_match(const uint8_t *digest, uint64_t *pid, uint64_t *tid, uint64_t *pc, uint64_t *bias);

#ifdef __cplusplus
}
#endif
