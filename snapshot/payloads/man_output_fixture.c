/* Guest-only one-shot output fault; all accepted writes use the real syscall. */
#include "lib/gultall.h"
static unsigned triggered;
int64_t gultall_test_raw(uint64_t call,uint64_t a,uint64_t b,uint64_t c) {
    if(call==0) {
        const unsigned char *p=(const void*)a;
        if(!triggered&&b&&((MAN_OUTPUT_FAULT==1&&p[0]==24&&b!=12)||
            (MAN_OUTPUT_FAULT==2&&p[0]!=24)||
            (MAN_OUTPUT_FAULT==3&&p[0]==24&&b==12))) {triggered=1;return -5;}
        if(MAN_OUTPUT_FAULT==4&&b>3)b=3;
    }
    __asm__ volatile("syscall":"+a"(call):"D"(a),"S"(b),"d"(c):"rcx","r11","memory","cc");
    return (int64_t)call;
}
