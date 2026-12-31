#include <errno.h>
#include <mlibc/all-sysdeps.hpp>
#include <sys/mman.h>

#include "native.h"

namespace {
using Diagnostic = void (*)(const char *);
Diagnostic hosted_diagnostic;
}

extern "C" void __gultall_rtld_set_diagnostic(Diagnostic callback) {
    hosted_diagnostic = callback;
}

namespace mlibc {

void Sysdeps<LibcPanic>::operator()() {
    sysdep<LibcLog>("mlibc: fatal runtime error\n");
    pd_exit(127);
}

void Sysdeps<LibcLog>::operator()(const char *message) {
    if (hosted_diagnostic) {
        hosted_diagnostic(message);
        return;
    }

    // Before libc imports the hosted table, the kernel owns these streams.
    pd_native_stderr(message);
}

void Sysdeps<Exit>::operator()(int status) {
    pd_exit(status);
}

int Sysdeps<TcbSet>::operator()(void *pointer) {
    return pd_tcb_set(pointer);
}

int Sysdeps<FutexWait>::operator()(int *pointer, int expected, const timespec *timeout) {
    return pd_futex_wait(pointer, expected, timeout);
}

int Sysdeps<FutexWake>::operator()(int *pointer, bool all) {
    return pd_futex_wake(pointer, all);
}

int Sysdeps<AnonAllocate>::operator()(size_t size, void **pointer) {
    return pd_allocate(size, PROT_READ | PROT_WRITE, pointer);
}

int Sysdeps<AnonFree>::operator()(void *pointer, size_t size) {
    return pd_release(pointer, size);
}

int Sysdeps<VmMap>::operator()(void *hint, size_t size, int prot, int flags,
        int fd, off_t offset, void **pointer) {
    if (!(flags & MAP_ANONYMOUS))
        return EOPNOTSUPP;
    if (fd != -1 || offset)
        return EINVAL;
    return pd_vm_map_anonymous(hint, size, prot, flags, pointer);
}

int Sysdeps<VmUnmap>::operator()(void *pointer, size_t size) {
    return pd_vm_unmap(pointer, size);
}

int Sysdeps<VmProtect>::operator()(void *pointer, size_t size, int prot) {
    return pd_vm_protect(pointer, size, prot);
}

}
