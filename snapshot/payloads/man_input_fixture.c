/* Guest-only one-shot failure adapters; no synthetic key records. After the
 * initial paint, fail a read or SYNC, or remove geometry to test plain fallback.
 * All other operations invoke the production syscall with unchanged buffers. */
#include <stdbool.h>
#include "lib/gultall.h"
static bool active,triggered;
int64_t gultall_test_raw(uint64_t call,uint64_t a,uint64_t b,uint64_t c) {
    if(MAN_INPUT_FAULT==4&&call==44)return -95;
    if(call==0&&b)active=true;
    if(active&&!triggered&&call==29) {
        triggered=true;
        return MAN_INPUT_FAULT==2?-19:-75;
    }
    if(MAN_INPUT_FAULT==3&&active&&call==37&&b==0x201)return -12;
    __asm__ volatile("syscall":"+a"(call):"D"(a),"S"(b),"d"(c):"rcx","r11","memory","cc");
    return (int64_t)call;
}
