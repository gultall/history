#include <pthread.h>
#include <stdint.h>

static _Thread_local int value = 46;
static int registered;

static void *peer(void *argument) {
    (void)argument;
    if (value != 46)
        return 0;
    value = 61;
    return (void *)(uintptr_t)1;
}

__attribute__((constructor)) static void initialize(void) {
    pthread_t thread;
    void *observed = 0;
    value = 17;
    if (!pthread_create(&thread, 0, peer, 0))
        registered = !pthread_join(thread, &observed) && observed && value == 17;
}

int m46a_registration_ok(void) {
    return registered;
}

int *m46a_registered_tls_ptr(void) {
    return &value;
}
