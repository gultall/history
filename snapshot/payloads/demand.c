#include "support.h"
#if defined(DEMAND_WORKER) || defined(DEMAND_RETIRE)
/* The missing-page load itself must preserve DF/CF, XMM0 and the seed GPR.
   Keep the entire probe in one compiler-visible instruction block, clearing DF
   before returning to C. The kernel may migrate the suspended fault handler. */
static uint64_t fault_read(uint64_t address, uint64_t seed) {
    uint64_t value, flags, simd;
    __asm__ volatile("movq %[seed],%%xmm0\nstc\nstd\nmov (%[address]),%[value]\npushfq\npop %[flags]\ncld\nmovq %%xmm0,%[simd]"
        : [value] "=&r"(value), [flags] "=&r"(flags), [simd] "=&r"(simd)
        : [address] "r"(address), [seed] "r"(seed) : "xmm0", "memory", "cc");
    check((flags & 0x401) == 0x401 && simd == seed);
    return value;
}
#endif
int payload_main(const gultall_startup *startup __attribute__((unused))) {
#ifdef DEMAND_SURVIVOR
    int64_t base = gultall_allocate(0, 257*4096, 3); check(base > 0);
    hook(0x125, 0);
    for (unsigned off = 0; off < 257*4096; off += 4096) {
        check(WORD(base+off) == 0 && WORD(base+off+4088) == 0);
        WORD(base+off) = WORD(base+off+4088) = off;
    }
    for (unsigned off = 0; off < 257*4096; off += 4096)
        check(WORD(base+off) == off && WORD(base+off+4088) == off);
    hook(0x126, 0);
    while (!hook(0x124, 0)) {}
#else
#if defined(DEMAND_RO_WRITE) || defined(DEMAND_RO_PRESENT)
    uint64_t permissions = 1;
#elif defined(DEMAND_RX)
    uint64_t permissions = 5;
#else
    uint64_t permissions = 3;
#endif
    int64_t base = gultall_allocate_demand(0, 1ULL<<40, permissions); check(base > 0);
#if defined(DEMAND_WORKER) || defined(DEMAND_RETIRE)
    uint64_t seed = hook(0x120, 0);
    for (uint64_t off = 0; off < (128ULL<<32); off += 1ULL<<32) {
        check(fault_read(base+off, seed) == 0 && WORD(base+off+4088) == 0);
        WORD(base+off) = WORD(base+off+4088) = seed ^ off;
    }
    for (uint64_t off = 0; off < (128ULL<<32); off += 1ULL<<32)
        check(WORD(base+off) == (seed^off) && WORD(base+off+4088) == (seed^off));
#ifndef DEMAND_RETIRE
    check(gultall_release(base, 1ULL<<40) == 0);
#endif
    hook(0x121, 0);
#elif defined(DEMAND_OOM)
    hook(0x123, 0); BYTE(base+(1ULL<<39)) = 1; fail();
#elif defined(DEMAND_COPY) || defined(DEMAND_COPY_OOM)
#ifdef DEMAND_COPY_OOM
    hook(0x123, 0);
    check(gultall_console_write(base+(1ULL<<39)+4095, 2) == -12);
#else
    check(gultall_console_write(base+4095, 2) == 2);
    check(BYTE(base+4095) == 0 && BYTE(base+4096) == 0);
#endif
    hook(0x121, 0);
#elif defined(DEMAND_RO_WRITE)
    BYTE(base) = 1; fail();
#elif defined(DEMAND_RO_PRESENT)
    (void)WORD(base); BYTE(base) = 1; fail();
#elif defined(DEMAND_NX)
    execute(base); fail();
#elif defined(DEMAND_NX_PRESENT)
    (void)WORD(base); execute(base); fail();
#elif defined(DEMAND_RX)
    execute(base); fail();
#elif defined(DEMAND_RELEASED)
    (void)WORD(base); check(gultall_release(base, 1ULL<<40) == 0); (void)WORD(base); fail();
#elif defined(DEMAND_BOUNDARY)
    (void)WORD(base+(1ULL<<40)); fail();
#endif
#endif

    return 0;
}
