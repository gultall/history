/* Guest-only failure injection. Every operation except the selected allocation
 * failure still uses the production native syscall, including all reads/output
 * and allocation releases. This supplies no manual or filesystem functionality. */
#include "lib/gultall.h"
static uint64_t budget=MAN_FAIL_AFTER;
int64_t gultall_test_raw(uint64_t call,uint64_t a,uint64_t b,uint64_t c) {
    if(call==3){if(!budget)return -12;budget--;}
    // Same register/clobber contract as gultall_raw; wrapper callers retain the
    // production descriptor, mapped-buffer and lifetime obligations.
    __asm__ volatile("syscall":"+a"(call):"D"(a),"S"(b),"d"(c):"rcx","r11","memory","cc");
    return (int64_t)call;
}
