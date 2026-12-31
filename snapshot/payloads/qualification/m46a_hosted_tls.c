#include <dlfcn.h>
#include <errno.h>
#include <link.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/mman.h>
#include <time.h>

struct worker_state {
    pthread_mutex_t mutex;
    pthread_cond_t condition;
    int initialized;
    int may_exit;
    int trace[4];
    pthread_key_t key;
    void (*setup)(int *);
    void (*cleanup)(void *);
    void (*key_destructor)(void *);
};

static void key_destructor(void *pointer) {
    struct worker_state *state = pointer;
    state->key_destructor(state);
}

static void *worker(void *pointer) {
    struct worker_state *state = pointer;
    state->setup(state->trace);
    pthread_cleanup_push(state->cleanup, state);
    pthread_mutex_lock(&state->mutex);
    state->initialized = pthread_setspecific(state->key, state) ? -1 : 1;
    pthread_cond_signal(&state->condition);
    while (!state->may_exit)
        pthread_cond_wait(&state->condition, &state->mutex);
    pthread_mutex_unlock(&state->mutex);
    pthread_exit(NULL);
    pthread_cleanup_pop(0);
    return NULL;
}

struct image_span {
    uintptr_t base;
    size_t bytes;
};

static int capture_image_span(struct dl_phdr_info *info, size_t bytes, void *pointer) {
    (void)bytes;
    const char *name = strrchr(info->dlpi_name, '/');
    if (strcmp(name ? name + 1 : info->dlpi_name, "libm46a_hosted_tls.so"))
        return 0;

    uintptr_t start = UINTPTR_MAX, end = 0;
    for (size_t i = 0; i < info->dlpi_phnum; ++i) {
        const Elf64_Phdr *header = &info->dlpi_phdr[i];
        if (header->p_type != PT_LOAD || !header->p_memsz)
            continue;
        uintptr_t base = info->dlpi_addr + header->p_vaddr;
        uintptr_t limit = base + header->p_memsz;
        base &= ~(uintptr_t)4095;
        limit = (limit + 4095) & ~(uintptr_t)4095;
        if (start > base)
            start = base;
        if (end < limit)
            end = limit;
    }
    if (start >= end || !(info->dlpi_tls_modid >> 32) || !info->dlpi_tls_data)
        return -1;
    struct image_span *span = pointer;
    span->base = start;
    span->bytes = end - start;
    return 1;
}

int main(void) {
    struct worker_state state = {
        .mutex = PTHREAD_MUTEX_INITIALIZER,
        .condition = PTHREAD_COND_INITIALIZER,
    };
    void *plugin = dlopen("/lib/libm46a_hosted_tls.so", RTLD_NOW | RTLD_LOCAL);
    if (!plugin) {
        printf("M46A TLS plugin load failed: %s\n", dlerror());
        return 1;
    }
    state.setup = dlsym(plugin, "m46a_tls_setup");
    state.cleanup = dlsym(plugin, "m46a_tls_cleanup");
    state.key_destructor = dlsym(plugin, "m46a_tls_key_destructor");
    if (!state.setup || !state.cleanup || !state.key_destructor
            || pthread_key_create(&state.key, key_destructor))
        return 2;

    pthread_t thread;
    if (pthread_create(&thread, NULL, worker, &state))
        return 3;
    pthread_mutex_lock(&state.mutex);
    while (!state.initialized)
        pthread_cond_wait(&state.condition, &state.mutex);
    pthread_mutex_unlock(&state.mutex);
    struct image_span span;
    if (state.initialized != 1 || dlclose(plugin)
            || dl_iterate_phdr(capture_image_span, &span) != 1) {
        puts("M46A TLS image did not retain its startup destructor pin");
        return 4;
    }

    pthread_mutex_lock(&state.mutex);
    state.may_exit = 1;
    pthread_cond_signal(&state.condition);
    pthread_mutex_unlock(&state.mutex);

    // Leaving the public loader list is not enough to establish that unmap
    // completed. Reserve the old image's full span exactly, before joining.
    void *reservation = MAP_FAILED;
    for (int retries = 0; retries != 2000; ++retries) {
        reservation = mmap((void *)span.base, span.bytes, PROT_NONE,
                MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE, -1, 0);
        if (reservation != MAP_FAILED || errno != EEXIST)
            break;
        const struct timespec delay = {.tv_nsec = 1000000};
        nanosleep(&delay, NULL);
    }
    if (reservation != (void *)span.base) {
        printf("M46A TLS image span was not reclaimed before join: %d\n", errno);
        return 5;
    }
    if (munmap(reservation, span.bytes) || pthread_join(thread, NULL) || pthread_key_delete(state.key))
        return 5;
    for (int i = 0; i < 4; ++i) {
        if (state.trace[i] != i + 1) {
            printf("M46A TLS exit ordering failed at %d: %d\n", i, state.trace[i]);
            return 6;
        }
    }
    puts("M46A C++ TLS cleanup before join: PASS");
    return 0;
}
