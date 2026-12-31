#ifndef MLIBC_GULTALL_RTLD_HPP
#define MLIBC_GULTALL_RTLD_HPP

#if defined(MLIBC_GULTALL) && !defined(MLIBC_STATIC_BUILD)
#include <stdint.h>

extern "C" void *__gultall_rtld_pin_address(const void *);
extern "C" void __gultall_rtld_unpin(void *);
extern "C" void __gultall_rtld_begin_process_exit();

namespace mlibc {

inline bool gultall_pin_refused(const void *pin) {
    return reinterpret_cast<uintptr_t>(pin) == UINTPTR_MAX;
}

}
#endif

#endif
