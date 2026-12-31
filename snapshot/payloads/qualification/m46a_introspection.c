#include <dlfcn.h>
#include <link.h>
#include <pthread.h>
#include <stdio.h>
#include <string.h>

#define PLUGIN "/lib/libm46a_hosted_tls.so"

struct walk {
    void *handle;
    pthread_mutex_t mutex;
    pthread_cond_t condition;
    int ready, done, close_status, seen, valid;
    unsigned long long adds, subs;
    size_t module;
};

static int is_plugin(const char *path) {
    const char *base = strrchr(path, '/');
    return !strcmp(base ? base + 1 : path, "libm46a_hosted_tls.so");
}

static int count(struct dl_phdr_info *info, size_t size, void *cookie) {
    struct walk *walk = cookie;
    if (size < sizeof(*info))
        return -1;
    walk->adds = info->dlpi_adds;
    walk->subs = info->dlpi_subs;
    if (is_plugin(info->dlpi_name)) {
        walk->seen++;
        walk->module = info->dlpi_tls_modid;
    }
    return 0;
}

static void *closer(void *cookie) {
    struct walk *walk = cookie;
    pthread_mutex_lock(&walk->mutex);
    while (!walk->ready)
        pthread_cond_wait(&walk->condition, &walk->mutex);
    pthread_mutex_unlock(&walk->mutex);
    int status = dlclose(walk->handle);
    pthread_mutex_lock(&walk->mutex);
    walk->close_status = status;
    walk->done = 1;
    pthread_cond_signal(&walk->condition);
    pthread_mutex_unlock(&walk->mutex);
    return NULL;
}

static int pinned(struct dl_phdr_info *info, size_t size, void *cookie) {
    struct walk *walk = cookie;
    if (!is_plugin(info->dlpi_name))
        return 0;

    walk->seen++;
    walk->adds = info->dlpi_adds;
    walk->subs = info->dlpi_subs;
    walk->module = info->dlpi_tls_modid;
    walk->valid = size >= sizeof(*info) && info->dlpi_phdr && info->dlpi_phnum
            && info->dlpi_tls_modid && info->dlpi_tls_data;
    const ElfW(Phdr) first = info->dlpi_phdr[0];

    // Mutating the loader from its own callback must fail without consuming
    // the handle. An independent sibling can close the handle while we walk.
    dlerror();
    if (dlclose(walk->handle) != -1 || !dlerror())
        walk->valid = 0;
    pthread_mutex_lock(&walk->mutex);
    walk->ready = 1;
    pthread_cond_signal(&walk->condition);
    while (!walk->done)
        pthread_cond_wait(&walk->condition, &walk->mutex);
    pthread_mutex_unlock(&walk->mutex);

    if (!is_plugin(info->dlpi_name) || info->dlpi_phdr[0].p_type != first.p_type
            || info->dlpi_phdr[0].p_vaddr != first.p_vaddr)
        walk->valid = 0;
    return 37;
}

int main(void) {
    struct walk before = {0}, after = {0};
    if (dl_iterate_phdr(count, &before) || before.seen)
        return 1;

    struct walk walk = {
        .mutex = PTHREAD_MUTEX_INITIALIZER,
        .condition = PTHREAD_COND_INITIALIZER,
        .handle = dlopen(PLUGIN, RTLD_NOW | RTLD_LOCAL),
    };
    if (!walk.handle)
        return 2;
    void *function = dlsym(walk.handle, "m46a_tls_setup");
    Dl_info info;
    if (!function || !dladdr(function, &info) || !is_plugin(info.dli_fname)
            || !info.dli_sname || strcmp(info.dli_sname, "m46a_tls_setup")
            || info.dli_saddr != function)
        return 3;

    pthread_t sibling;
    if (pthread_create(&sibling, NULL, closer, &walk))
        return 4;
    if (dl_iterate_phdr(pinned, &walk) != 37 || walk.seen != 1 || !walk.valid
            || pthread_join(sibling, NULL) || walk.close_status)
        return 5;
    if (dl_iterate_phdr(count, &after) || after.seen || walk.adds <= before.adds
            || after.subs <= walk.subs || dladdr(function, &info))
        return 6;

    void *replacement = dlopen(PLUGIN, RTLD_NOW | RTLD_LOCAL);
    struct walk reused = {0};
    if (!replacement || dl_iterate_phdr(count, &reused) || reused.seen != 1
            || (unsigned)reused.module != (unsigned)walk.module
            || reused.module == walk.module || dlclose(replacement))
        return 7;

    dlerror();
    if (dlsym(RTLD_NEXT, "m46a_tls_setup") || !dlerror())
        return 8;
    puts("M46A loader introspection: PASS");
    return 0;
}
