#include "gultall.h"

extern int payload_main(const gultall_startup *);
extern void __dlapi_exit(void);

__attribute__((used, noinline)) static _Noreturn void native_start(const uintptr_t *stack) {
    const uintptr_t *entry = stack + 2 + stack[0];
    while (*entry++)
        ;
    const gultall_dynamic_startup *dynamic = NULL;
    for (; entry[0]; entry += 2) {
        if (entry[0] == AT_GULTALL_STARTUP) {
            dynamic = (const gultall_dynamic_startup *)entry[1];
            break;
        }
    }
    if (!dynamic || dynamic->size != sizeof(*dynamic) || dynamic->version != 1
        || dynamic->flags != 0)
        gultall_exit_status(127);
    const gultall_startup *native = (const gultall_startup *)dynamic->native_startup;
    if (!native || !gultall_startup_valid(native))
        gultall_exit_status(127);
    int status = payload_main(native);
    __dlapi_exit();
    gultall_exit_status((uint32_t)status);
}

__attribute__((naked, section(".text.entry"))) void _start(void) {
    __asm__ volatile("xor %ebp,%ebp\nmov %rsp,%rdi\ncall native_start\nud2");
}
