#include "support.h"
#ifdef MIGRATE
__attribute__((naked, noinline)) static void machine_migration_probe(void) {
    __asm__ volatile(
        "push %rbx\npush %rbp\npush %r12\npush %r13\npush %r14\npush %r15\n"
        ".intel_syntax noprefix\n"
        "    mov ax, 27\n"
        "    mov ds, ax\n"
        "    mov es, ax\n"
        "    mov fs, ax\n"
        "    mov gs, ax\n"
        "    mov r12, 0x1122334455667788\n"
        "    mov r13, 0x2233445566778899\n"
        "    mov r14, 0x33445566778899aa\n"
        "    mov r15, 0x445566778899aabb\n"
        "    push r12\n"
        "    fld1\n"
        "    pcmpeqb xmm0, xmm0\n"
        "    pcmpeqb xmm1, xmm1\n"
        "    pcmpeqb xmm2, xmm2\n"
        "    pcmpeqb xmm3, xmm3\n"
        "    pcmpeqb xmm4, xmm4\n"
        "    pcmpeqb xmm5, xmm5\n"
        "    pcmpeqb xmm6, xmm6\n"
        "    pcmpeqb xmm7, xmm7\n"
        "    pcmpeqb xmm8, xmm8\n"
        "    pcmpeqb xmm9, xmm9\n"
        "    pcmpeqb xmm10, xmm10\n"
        "    pcmpeqb xmm11, xmm11\n"
        "    pcmpeqb xmm12, xmm12\n"
        "    pcmpeqb xmm13, xmm13\n"
        "    pcmpeqb xmm14, xmm14\n"
        "    pcmpeqb xmm15, xmm15\n"
        "    mov eax, 0x102\n"
        "    syscall\n"
        "    mov ax, ds\n"
        "    cmp ax, 27\n"
        "    jne 9f\n"
        "    mov ax, es\n"
        "    cmp ax, 27\n"
        "    jne 9f\n"
        "    mov ax, fs\n"
        "    cmp ax, 27\n"
        "    jne 9f\n"
        "    mov ax, gs\n"
        "    cmp ax, 27\n"
        "    jne 9f\n"
        "    pop rax\n"
        "    cmp rax, r12\n"
        "    jne 9f\n"
        "    mov rax, 0x1122334455667788\n"
        "    cmp rax, r12\n"
        "    jne 9f\n"
        "    mov rax, 0x2233445566778899\n"
        "    cmp rax, r13\n"
        "    jne 9f\n"
        "    mov rax, 0x33445566778899aa\n"
        "    cmp rax, r14\n"
        "    jne 9f\n"
        "    mov rax, 0x445566778899aabb\n"
        "    cmp rax, r15\n"
        "    jne 9f\n"
        "    sub rsp, 8\n"
        "    fistp qword ptr [rsp]\n"
        "    cmp qword ptr [rsp], 1\n"
        "    jne 9f\n"
        "    add rsp, 8\n"
        ".macro check_xmm reg\n"
        "    pmovmskb eax, \\reg\n"
        "    cmp eax, 65535\n"
        "    jne 9f\n"
        ".endm\n"
        "    check_xmm xmm0\n"
        "    check_xmm xmm1\n"
        "    check_xmm xmm2\n"
        "    check_xmm xmm3\n"
        "    check_xmm xmm4\n"
        "    check_xmm xmm5\n"
        "    check_xmm xmm6\n"
        "    check_xmm xmm7\n"
        "    check_xmm xmm8\n"
        "    check_xmm xmm9\n"
        "    check_xmm xmm10\n"
        "    check_xmm xmm11\n"
        "    check_xmm xmm12\n"
        "    check_xmm xmm13\n"
        "    check_xmm xmm14\n"
        "    check_xmm xmm15\n"
        "    jmp 8f\n"
        "9: mov eax, 0x1ff\n"
        " syscall\n"
        " ud2\n"
        "8:\n"
        ".att_syntax prefix\n"
        "pop %r15\npop %r14\npop %r13\npop %r12\npop %rbp\npop %rbx\nret"
    );
}
#endif
int payload_main(const gultall_startup *startup __attribute__((unused))) {
#ifdef DRIVER
    hook(0x100, 0);
#elif defined(BUSY)
    volatile uint64_t value = 0;
    for (unsigned i = 0; i < 150000000; ++i) value = value * 1664525 + 1013904223;
#elif defined(SURVIVOR)
    hook(0x107, 0);
#elif defined(PEER)
    hook(0x101, 0);
#elif defined(POINTERS)
    check(hook(9999, 0) == -38);
    const uint64_t pointers[] = {0, UINT64_MAX, 0x800000000000, 0x200000, 0x600fff, 0xffffffff80000000};
    for (unsigned i = 0; i < 6; ++i) check(gultall_console_write(pointers[i], 2) == -14);
    check(gultall_console_write(0x600000, 0) == 0);
    uint64_t flags, number = 9999;
    /* Set DF only inside this block; C code requires it clear. */
    __asm__ volatile("std\nsyscall\npushfq\npop %1\ncld" : "+a"(number), "=&r"(flags) : : "rcx", "r11", "cc", "memory");
    check(flags & 1024);
    hook(0x103, 0);
#elif defined(BAD_RSP)
    __asm__ volatile("mov $0x800000000000,%%rsp\nmov $9999,%%eax\nsyscall\nud2" ::: "memory");
    __builtin_unreachable();
#elif defined(PRIVILEGED)
    __asm__ volatile("cli"); fail();
#elif defined(KERNEL_READ)
    (void)WORD(0xffffffff80000000); fail();
#elif defined(KERNEL_WRITE)
    WORD(0xffffffff80000000) = 0; fail();
#elif defined(TEXT_WRITE)
    BYTE(0x400000) = 0; fail();
#elif defined(PRIVATE_READ)
    (void)WORD(0xa00000); fail();
#elif defined(PRIVATE_WRITE)
    WORD(0xa00000) = 0; fail();
#elif defined(STACK_EXEC)
    execute(0x800000); fail();
#elif defined(MIGRATE)
    machine_migration_probe(); hook(0x104, 0);
#elif defined(VICTIM)
    check(WORD(0xa00000) == 0xdeadbeefcafe1234); hook(0x106, 0);
#elif defined(ZERO_STATE)
    unsigned mask;
    __asm__ volatile("pmovmskb %%xmm0,%0" : "=r"(mask));
    check(mask == 0); hook(0x105, 0);
#elif defined(PARALLEL0) || defined(PARALLEL1)
#ifdef PARALLEL0
    uint64_t own = 0xb00000, peer = 0xb00040;
#else
    uint64_t own = 0xb00040, peer = 0xb00000;
#endif
    __atomic_store_n((uint64_t *)(own+8), 1, __ATOMIC_SEQ_CST);
    while (__atomic_load_n((uint64_t *)(peer+8), __ATOMIC_ACQUIRE) != 1) {}
    for (unsigned i = 0; i < 100000000; ++i) ++WORD(own);
    __atomic_store_n((uint64_t *)(own+16), 1, __ATOMIC_RELEASE);
#endif

    return 0;
}
