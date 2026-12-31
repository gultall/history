#include "../support.h"
#undef check
#define check(condition) do { if (!(condition)) { hook(0x1ff, __LINE__); __builtin_trap(); } } while (0)

static const uint64_t replacement = 0x46a09876;

THREAD_ENTRY(fill) {
    uint64_t expected = (argument & 1) ? 0x464c457fU : replacement;
    uint64_t address = argument & ~(uint64_t)1;
    uint64_t observed = WORD(address);
    check((argument & 1) ? ((uint32_t)observed == (uint32_t)expected) : (observed == expected));
    return 0;
}

int payload_main(const gultall_startup *startup) {
    (void)startup;
    static const char library[] = "/tests/vm_image_source.so";
    for (uint64_t mode = 1; mode <= 4; ++mode) {
        char name[64];
        gultall_image_map_result image = {
            .size = sizeof image, .version = 1,
            .path = (uintptr_t)name, .path_capacity = sizeof name,
        };
        check(gultall_image_map((uintptr_t)library, sizeof library - 1, 0, 0,
                                  (uintptr_t)&image) == 0);
        check(gultall_raw(0x12b, mode, image.base, 0) == 0);
        uint64_t reader = spawn(fill_entry, image.base | (mode == 3 ? 1 : 0));
        hook(0x12c, 0);
        if (mode == 4)
            gultall_exit_status(0);
        check(gultall_munmap(image.base, image.span_bytes) == 0);
        if (mode == 3) {
            gultall_image_map_result reloaded = {
                .size = sizeof reloaded, .version = 1,
                .path = (uintptr_t)name, .path_capacity = sizeof name,
            };
            check(gultall_image_map((uintptr_t)library, sizeof library - 1, image.base, 1,
                                      (uintptr_t)&reloaded) == 0);
            check(reloaded.base == image.base && reloaded.span_bytes == image.span_bytes);
            hook(0x12d, 0);
            check(gultall_thread_join(reader) == 0);
            check(gultall_handle_close(reader) == 0);
            check(gultall_munmap(reloaded.base, reloaded.span_bytes) == 0);
        } else {
            check(gultall_mmap(image.base, 4096, 3,
                                 GULTALL_MAP_PRIVATE | GULTALL_MAP_ANONYMOUS
                                 | GULTALL_MAP_FIXED_NOREPLACE, UINT64_MAX, 0)
                  == (int64_t)image.base);
            WORD(image.base) = replacement;
            hook(0x12d, 0);
            check(gultall_thread_join(reader) == 0);
            check(gultall_handle_close(reader) == 0);
            check(gultall_munmap(image.base, 4096) == 0);
        }
    }
    fail();
}
