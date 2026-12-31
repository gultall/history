/* The native and Linux controls fund the same fixed anonymous working set. */
#include <stdint.h>

#ifdef __linux__
#include <stdio.h>
#include <sys/mman.h>
#include <sys/prctl.h>
#include <termios.h>
#include <time.h>
#include <unistd.h>
#else
#include "user_memory.h"
#endif

enum { page = 4096, bytes = 1024 * 1024, count = 1024 };
static unsigned char *regions[count];

static uint64_t now(void) {
#ifdef __linux__
    struct timespec time;
    clock_gettime(CLOCK_MONOTONIC, &time);
    return (uint64_t)time.tv_sec * 1000000000 + time.tv_nsec;
#else
    return gultall_monotonic_time();
#endif
}

static int run(void) {
#ifdef __linux__
    unsigned char *base = mmap(NULL, (uint64_t)count * bytes, PROT_NONE,
                               MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (base == MAP_FAILED || prctl(PR_SET_THP_DISABLE, 1, 0, 0, 0))
        return 1;
#endif
    uint64_t start = now();
    for (unsigned i = 0; i < count; ++i) {
#ifdef __linux__
        unsigned char *p = mmap(base + (uint64_t)i * bytes, bytes, PROT_READ | PROT_WRITE,
                                MAP_FIXED | MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
        if (p == MAP_FAILED || madvise(p, bytes, MADV_POPULATE_WRITE))
            return 2;
#else
        int64_t address = gultall_allocate(0, bytes, 3);
        if (address < 0)
            return 2;
        unsigned char *p = (void *)(uintptr_t)address;
#endif
        regions[i] = p;
    }
    uint64_t allocation = now() - start;
    for (unsigned i = 0; i < count; ++i) {
        for (unsigned offset = 0; offset < bytes; offset += sizeof(uint64_t)) {
            const volatile uint64_t *word = (const volatile void *)(regions[i] + offset);
            if (*word != 0)
                return 3;
        }
    }
    start = now();
    for (unsigned i = count; i > 0; --i) {
#ifdef __linux__
        if (munmap(regions[i - 1], bytes))
#else
        if (gultall_release((uintptr_t)regions[i - 1], bytes))
#endif
            return 4;
    }
    uint64_t release = now() - start;
#ifdef __linux__
    if (printf("M46C VM %llu %llu\n", (unsigned long long)allocation,
               (unsigned long long)release) < 0 || fflush(stdout) != 0)
        return 5;
    (void)tcdrain(STDOUT_FILENO);
#else
    char line[64] = "M46C VM ";
    unsigned pos = 8;
    uint64_t values[] = {allocation, release};
    for (unsigned i = 0; i < 2; ++i) {
        char digits[20];
        unsigned n = 0;
        do {
            digits[n++] = '0' + values[i] % 10;
            values[i] /= 10;
        } while (values[i]);
        while (n)
            line[pos++] = digits[--n];
        line[pos++] = i == 0 ? ' ' : '\n';
    }
    if (gultall_console_write((uintptr_t)line, pos) != pos)
        return 5;
#endif
    return 0;
}

#ifdef __linux__
int main(void) {
    int status = run();
    if (status != 0) {
        fprintf(stderr, "M46C VM ERROR %d\n", status);
        (void)fflush(stderr);
        (void)tcdrain(STDERR_FILENO);
        return status;
    }
    if (getpid() == 1) {
        for (;;)
            pause();
    }
    return 0;
}
#else
int payload_main(void) {
    return run();
}
#endif
