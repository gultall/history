#include "../lib/posix/gultall_posix.h"

#define CHECK(expression) do { if (!(expression)) return __LINE__; } while (0)

enum { PAGE = 4096, PROT = GULTALL_POSIX_PROT_READ | GULTALL_POSIX_PROT_WRITE };

int payload_main(void) {
    gultall_posix_file file;
    CHECK(gultall_posix_open("m46g-sdk-c.data", 3, &file) == -22);
    for (unsigned mode = GULTALL_POSIX_RDONLY; mode <= GULTALL_POSIX_WRONLY; ++mode) {
        CHECK(gultall_posix_open("m46g-sdk-c.data", mode, &file) == 0);
        CHECK(gultall_posix_mmap(NULL, PAGE, PROT, GULTALL_POSIX_MAP_SHARED, &file, PAGE) == -13);
        CHECK(gultall_posix_close(&file) == 0);
    }
    CHECK(gultall_posix_open("m46g-sdk-c.data", GULTALL_POSIX_RDWR, &file) == 0);
    int64_t base = gultall_posix_mmap(NULL, PAGE, PROT, GULTALL_POSIX_MAP_SHARED, &file, PAGE);
    CHECK(base > 0);
    CHECK(gultall_posix_close(&file) == 0);
    volatile unsigned char *page = (void *)(uintptr_t)base;
    CHECK(page[71] == 0);
    page[71] = 'C';
    CHECK(gultall_posix_msync((const void *)page, PAGE, GULTALL_POSIX_MS_SYNC) == 0);
    CHECK(gultall_posix_munmap((const void *)page, PAGE) == 0);
    return 0;
}
