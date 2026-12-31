/* The kernel supplies RDI=startup and no return address. */
#include "lib/gultall.h"
extern int payload_main(const gultall_startup *);
__attribute__((used, noinline)) static _Noreturn void enter(const gultall_startup *s) {
    if(!gultall_startup_valid(s)) gultall_exit_status(127);
    gultall_exit_status((uint32_t)payload_main(s));
}
__attribute__((naked, section(".text.entry"))) void _start(void) {
    __asm__ volatile("and $-16,%rsp\ncall enter\nud2");
}
