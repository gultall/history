#include "native.h"
#include "gultall.h"

#include <elf.h>
#include <limits.h>
#include <stdint.h>
#include <sys/auxv.h>
#include <sys/mman.h>
#include <stdlib.h>

extern const Elf64_Ehdr __ehdr_start;
extern _Noreturn void __mlibc_entry(uintptr_t *stack, int (*program)(int, char **, char **));
extern int main(int argc, char **argv, char **envp);
extern void __gultall_mlibc_main_thread(void);
extern const char __gultall_mlibc_stack_bytes[];

_Noreturn void __gultall_mlibc_bootstrap(const gultall_startup *startup) {
    // The native entry stack is sized for a small trampoline. Run hosted
    // startup and main on a managed stack with the native guard pages.
    gultall_thread_desc thread = {
        sizeof(thread), 1, 0, (uintptr_t)__gultall_mlibc_main_thread,
        (uintptr_t)startup, (uintptr_t)__gultall_mlibc_stack_bytes
    };
    int64_t handle = gultall_thread_create((uintptr_t)&thread);
    if (handle < 0) {
        pd_log("mlibc: could not create the hosted main stack\n");
        pd_exit(127);
    }
    gultall_handle_close(handle);
    // The startup block is process-owned, so its strings outlive this thread.
    gultall_thread_exit(0);
}

_Noreturn void __gultall_mlibc_enter(const gultall_startup *startup) {
    if (!gultall_startup_valid(startup) || startup->argc > INT_MAX)
        pd_exit(127);

    const uintptr_t *argv = (const uintptr_t *)startup->argv;
    const uintptr_t *envp = (const uintptr_t *)gultall_environment_strings(startup);
    size_t envc = gultall_environment_count(startup);
    const uintptr_t auxv[] = {
        AT_PHDR, (uintptr_t)&__ehdr_start + __ehdr_start.e_phoff,
        AT_PHENT, __ehdr_start.e_phentsize,
        AT_PHNUM, __ehdr_start.e_phnum,
        AT_ENTRY, __ehdr_start.e_entry,
        AT_PAGESZ, 4096,
        AT_NULL, 0,
    };
    // mlibc retains pointers to this vector and to the kernel's startup
    // strings for the process lifetime. Use VM-backed storage so large valid
    // argument/environment vectors require no variable-size stack frame.
    size_t words;
    if (__builtin_add_overflow(envc, startup->argc + 3 + sizeof(auxv) / sizeof(uintptr_t), &words)
        || words > SIZE_MAX / sizeof(uintptr_t))
        pd_exit(127);
    void *mapping;
    if (pd_allocate(words * sizeof(uintptr_t), PROT_READ | PROT_WRITE, &mapping))
        pd_exit(127);

    uintptr_t *stack = mapping;
    uintptr_t *next = stack;
    *next++ = startup->argc;
    for (size_t i = 0; i < startup->argc; ++i)
        *next++ = argv[i];
    *next++ = 0;
    for (size_t i = 0; i < envc; ++i)
        *next++ = envp[i];
    *next++ = 0;
    for (size_t i = 0; i < sizeof(auxv) / sizeof(uintptr_t); ++i)
        *next++ = auxv[i];

    __mlibc_entry(stack, main);
}
