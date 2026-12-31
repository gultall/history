/* Qualification helpers. Fixed addresses belong to the bootstrap loader ABI. */
#ifndef PAYLOAD_SUPPORT_H
#define PAYLOAD_SUPPORT_H
#include "lib/gultall.h"
#define WORD(a) (*(volatile uint64_t *)(uint64_t)(a))
#define BYTE(a) (*(volatile unsigned char *)(uint64_t)(a))
static inline int64_t hook(uint64_t n, uint64_t a) { return gultall_raw(n, a, 0, 0); }
static inline _Noreturn void fail(void) {
#ifdef PAYLOAD_NORMAL
    static const char message[] = "\nVM demonstration FAIL\n";
    gultall_console_write((uint64_t)message, sizeof(message)-1);
    gultall_exit_status(1);
#else
    hook(0x1ff, 0);
    __builtin_trap();
#endif
}
static inline void check(int condition) { if (!condition) fail(); }
static inline void pause_cpu(void) { __asm__ volatile("pause" ::: "memory"); }
static inline _Noreturn void spin(void) { for (;;) pause_cpu(); }
static inline void delay(uint64_t count) { while (count--) pause_cpu(); }
/* RX zero opcode must execute ADD [RAX],AL; an ordinary C call cannot set RAX. */
static inline void execute(uint64_t address) {
    __asm__ volatile("call *%%rax" : "+a"(address) : : "rcx", "rdx", "rsi", "rdi", "r8", "r9", "r10", "r11", "memory", "cc");
}
/* Enter a C routine on the page-aligned kernel-provided thread stack. */
#define THREAD_ENTRY(name) \
    static uint64_t name(uint64_t); \
    __attribute__((naked, used)) static void name##_entry(void) { \
        __asm__ volatile("call " #name "\nmov %rax,%rdi\nmov $7,%eax\nsyscall\nud2"); \
    } \
    __attribute__((used, noinline)) static uint64_t name(uint64_t argument)
static inline uint64_t spawn(void (*entry)(void), uint64_t argument) {
    gultall_thread_desc d = {48, 1, 0, (uint64_t)entry, argument, 16384};
    int64_t h = gultall_thread_create((uint64_t)&d);
    check(h > 0);
    return h;
}
static inline uint64_t new_mutex(void) {
    gultall_mutex_desc d = {32, 1, 0, 0};
    int64_t h = gultall_mutex_create((uint64_t)&d);
    check(h > 0);
    return h;
}
#endif
