#include <stdint.h>

namespace {

alignas(64) thread_local int phase;
thread_local int *trace;

struct FirstDestructor {
    ~FirstDestructor() {
        if (phase == 1) {
            trace[0] = 1;
            phase = 2;
        }
    }
};

struct LastDestructor {
    ~LastDestructor() {
        if (phase == 4) {
            trace[3] = 4;
            phase = 5;
        }
    }
};

} // namespace

extern "C" void m46a_tls_setup(int *observed) {
    trace = observed;
    phase = (reinterpret_cast<uintptr_t>(&phase) % 64 == 0) ? 1 : 0;
    static thread_local FirstDestructor destructor;
    (void)&destructor;
}

extern "C" void m46a_tls_cleanup(void *) {
    if (phase == 2) {
        trace[1] = 2;
        phase = 3;
    }
    // Register a new C++ thread-local destructor while pthread_exit is
    // draining the cleanup stack, after its first C++ destructor pass.
    static thread_local LastDestructor destructor;
    (void)&destructor;
}

extern "C" void m46a_tls_key_destructor(void *) {
    if (phase == 3) {
        trace[2] = 3;
        phase = 4;
    }
}

extern "C" uint64_t *m46a_tls_churn_slot(void) {
    alignas(64) static thread_local uint64_t value = UINT64_C(0x46a5c001);
    return &value;
}
