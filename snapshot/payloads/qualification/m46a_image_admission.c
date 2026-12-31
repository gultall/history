#include "../support.h"

int payload_main(const gultall_startup *startup) {
    (void)startup;
    static const char library[] = "/tests/vm_image_source.so";
    volatile char name[64];
    for (size_t i = 0; i < sizeof name; ++i)
        name[i] = '!';
    gultall_image_map_result image = {
        .size = sizeof image, .version = 1, .base = 0xfeed,
        .path = (uintptr_t)name, .path_capacity = sizeof name,
    };
    check(gultall_image_map((uintptr_t)library + 1, sizeof library - 2, 0, 0,
                              (uintptr_t)&image) == -22);
    check(image.base == 0xfeed && image.path_bytes == 0 && name[0] == '!');
    return gultall_raw(0x12a, (uintptr_t)library, sizeof library - 1, (uintptr_t)&image);
}
