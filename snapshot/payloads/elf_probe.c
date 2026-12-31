#include "support.h"
static volatile unsigned char initialized[9000] = {[0]=17,[8999]=29};
static volatile unsigned char zeroed[13000];
__attribute__((naked,noinline)) static void distant_text(void) {
    __asm__ volatile("jmp 1f\n.fill 6000,1,0x90\n1: ret");
}
int payload_main(const gultall_startup *startup __attribute__((unused))) {
    distant_text();
#ifdef ELF_DATA_NX
    execute((uint64_t)initialized); fail();
#endif
#ifdef ELF_TEXT_WRITE
    BYTE((uint64_t)distant_text)=0; fail();
#endif
    for (unsigned i=0;i<13000;++i) check(zeroed[i]==0);
    for (unsigned i=0;i<9000;++i) check(initialized[i]==(i==0?17:i==8999?29:0));
    initialized[8999]=71; zeroed[12999]=93;
    check(initialized[8999]==71 && zeroed[12999]==93);
    hook(0x14c,0);

    return 0;
}
