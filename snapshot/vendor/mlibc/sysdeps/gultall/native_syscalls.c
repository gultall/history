#include "native.h"
#include "gultall.h"

#include <errno.h>
#include <limits.h>
#include <stdint.h>
#include <sys/mman.h>
#include <time.h>

static int error(int64_t result) {
    return result < 0 ? (int)-result : 0;
}

static int duration_ns(time_t seconds, long nanoseconds, uint64_t *duration) {
    const uint64_t second = 1000000000;
    if (seconds < 0 || nanoseconds < 0 || (uint64_t)nanoseconds >= second)
        return EINVAL;
    if ((uint64_t)seconds > (UINT64_MAX - (uint64_t)nanoseconds) / second)
        return EOVERFLOW;
    *duration = (uint64_t)seconds * second + (uint64_t)nanoseconds;
    return 0;
}

static size_t rounded(size_t size) {
    const size_t mask = 4095;
    return size && size <= SIZE_MAX - mask ? (size + mask) & ~mask : 0;
}

int pd_allocate(size_t size, int prot, void **result) {
    size = rounded(size);
    if (!size)
        return EINVAL;
    int64_t address;
    switch (prot) {
    case PROT_NONE:
        address = gultall_reserve(size);
        break;
    case PROT_READ:
    case PROT_READ | PROT_WRITE:
    case PROT_READ | PROT_EXEC:
        // Eager backing makes exhaustion a returning error.
        address = gultall_allocate(0, size, prot);
        break;
    default:
        return EOPNOTSUPP;
    }
    if (address < 0)
        return error(address);
    *result = (void *)(uintptr_t)address;
    return 0;
}

int pd_release(void *address, size_t size) {
    size = rounded(size);
    if (!size)
        return EINVAL;
    return error(gultall_release((uintptr_t)address, size));
}

int pd_tcb_set(void *address) {
    return error(gultall_tcb_set((uintptr_t)address));
}

int pd_futex_wait(int *pointer, int expected, const struct timespec *timeout) {
    uint64_t deadline = UINT64_MAX;
    if (timeout) {
        uint64_t duration;
        int e = duration_ns(timeout->tv_sec, timeout->tv_nsec, &duration);
        if (e && e != EOVERFLOW)
            return e;
        // Keep even a timeout beyond the clock's horizon distinct from infinity.
        if (e || __builtin_add_overflow(gultall_monotonic_time(), duration, &deadline)
            || deadline == UINT64_MAX)
            deadline = UINT64_MAX - 1;
    }
    return error(gultall_futex_wait((uint32_t *)pointer, (uint32_t)expected, deadline));
}

int pd_futex_wake(int *pointer, int all) {
    return error(gultall_futex_wake((uint32_t *)pointer, all ? UINT32_MAX : 1));
}

int pd_clock_get(int clock, time_t *seconds, long *nanoseconds) {
    if (clock == CLOCK_REALTIME) {
        int64_t rtc = gultall_wall_time();
        if (rtc < 0)
            return error(rtc);
        *seconds = rtc;
        *nanoseconds = 0;
    } else if (clock == CLOCK_MONOTONIC) {
        uint64_t ns = gultall_monotonic_time();
        *seconds = ns / 1000000000;
        *nanoseconds = ns % 1000000000;
    } else {
        return EINVAL;
    }
    return 0;
}

void pd_exit(int status) {
    gultall_exit_status((uint32_t)status);
}

int pd_sleep(time_t seconds, long nanoseconds) {
    uint64_t duration;
    int e = duration_ns(seconds, nanoseconds, &duration);
    return e ? e : error(gultall_nanosleep(duration));
}

int pd_vm_map_anonymous(void *hint, size_t size, int prot, int flags, void **result) {
    int64_t address = gultall_mmap((uintptr_t)hint, size, prot, flags, UINT64_MAX, 0);
    if (address < 0)
        return error(address);
    *result = (void *)(uintptr_t)address;
    return 0;
}

int pd_vm_sync(void *pointer, size_t size, int flags) {
    return error(gultall_msync((uintptr_t)pointer, size, flags));
}

int pd_vm_unmap(void *pointer, size_t size) {
    return error(gultall_munmap((uintptr_t)pointer, size));
}

int pd_vm_protect(void *pointer, size_t size, int prot) {
    return error(gultall_mprotect((uintptr_t)pointer, size, prot, 0));
}

int64_t pd_image_map(const char *path, size_t bytes, uintptr_t hint, uint64_t placement,
                     void *result) {
    return gultall_image_map((uintptr_t)path, bytes, hint, placement, (uintptr_t)result);
}

int64_t pd_native_mprotect(uintptr_t base, size_t length, uint64_t prot, uint64_t flags) {
    return gultall_mprotect(base, length, prot, flags);
}

int64_t pd_native_munmap(uintptr_t base, size_t length) {
    return gultall_munmap(base, length);
}

void pd_native_stderr(const char *buffer) {
    size_t length = 0;
    while (buffer[length])
        ++length;
    size_t written = 0;
    while (written != length) {
        int64_t count = gultall_stderr_write(buffer + written, length - written);
        if (count <= 0)
            return;
        written += count;
    }
}
