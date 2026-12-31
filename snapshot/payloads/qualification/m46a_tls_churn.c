#include "../lib/gultall.h"
#include <dlfcn.h>
#include <inttypes.h>
#include <link.h>
#include <pthread.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

enum {
    active_workers = 2,
    sleeping_workers = 2,
    workers = active_workers + sleeping_workers,
    warmup_cycles = 48,
    test_cycles = 2000,
};

__attribute__((weak)) extern void __gultall_test_rtld_budget(size_t budget);
__attribute__((weak)) extern size_t __gultall_test_rtld_allocations(void);

static const char plugin_path[] = "/lib/libm46a_hosted_tls.so";
typedef uint64_t *(*tls_slot)(void);

struct shared {
    pthread_mutex_t lock;
    pthread_cond_t progress;
    pthread_cond_t active;
    pthread_cond_t sleeping;
    tls_slot probe;
    unsigned epoch;
    unsigned ready;
    unsigned done;
    bool awaken;
    bool stop;
    bool failed;
};

struct worker {
    struct shared *shared;
    unsigned index;
};

struct measurements {
    uint64_t resident;
    unsigned images;
    size_t allocations;
};

static bool use_tls(tls_slot probe, unsigned index) {
    uint64_t *value = probe();
    if (!value || (uintptr_t)value % 64 || *value != UINT64_C(0x46a5c001))
        return false;
    *value = index + 1;
    return probe() == value && *value == index + 1;
}

static void *thread(void *argument) {
    const struct worker *worker = argument;
    struct shared *shared = worker->shared;
    bool ok = use_tls(shared->probe, worker->index);
    pthread_mutex_lock(&shared->lock);
    shared->failed |= !ok;
    ++shared->ready;
    pthread_cond_signal(&shared->progress);

    if (worker->index >= active_workers) {
        // Never receive a wakeup from any of the churn cycles.
        while (!shared->awaken && !shared->stop)
            pthread_cond_wait(&shared->sleeping, &shared->lock);
        if (!shared->stop) {
            tls_slot probe = shared->probe;
            pthread_mutex_unlock(&shared->lock);
            ok = use_tls(probe, worker->index);
            pthread_mutex_lock(&shared->lock);
            shared->failed |= !ok;
            ++shared->done;
            pthread_cond_signal(&shared->progress);
        }
    } else {
        unsigned seen = 0;
        while (true) {
            while (shared->epoch == seen && !shared->stop)
                pthread_cond_wait(&shared->active, &shared->lock);
            if (shared->stop)
                break;
            seen = shared->epoch;
            tls_slot probe = shared->probe;
            pthread_mutex_unlock(&shared->lock);
            ok = use_tls(probe, worker->index);
            pthread_mutex_lock(&shared->lock);
            shared->failed |= !ok;
            ++shared->done;
            pthread_cond_signal(&shared->progress);
        }
    }

    pthread_mutex_unlock(&shared->lock);
    return NULL;
}

static bool cycle(struct shared *shared, bool awaken) {
    void *plugin = dlopen(plugin_path, RTLD_NOW | RTLD_LOCAL);
    if (!plugin) {
        printf("M46A TLS churn load failed: %s\n", dlerror());
        return false;
    }

    tls_slot probe = dlsym(plugin, "m46a_tls_churn_slot");
    if (!probe) {
        dlclose(plugin);
        return false;
    }

    pthread_mutex_lock(&shared->lock);
    shared->probe = probe;
    shared->done = 0;
    unsigned expected = awaken ? sleeping_workers : active_workers;
    if (awaken) {
        shared->awaken = true;
        pthread_cond_broadcast(&shared->sleeping);
    } else {
        ++shared->epoch;
        pthread_cond_broadcast(&shared->active);
    }
    while (shared->done != expected)
        pthread_cond_wait(&shared->progress, &shared->lock);
    bool workers_ok = !shared->failed;
    pthread_mutex_unlock(&shared->lock);

    bool caller_ok = use_tls(probe, workers);
    return dlclose(plugin) == 0 && workers_ok && caller_ok;
}

static int count_image(struct dl_phdr_info *info, size_t bytes, void *argument) {
    (void)bytes;
    const char *name = strrchr(info->dlpi_name, '/');
    if (!strcmp(name ? name + 1 : info->dlpi_name, "libm46a_hosted_tls.so"))
        return 1;
    ++*(unsigned *)argument;
    return 0;
}

static bool measure(struct measurements *result) {
    result->allocations = __gultall_test_rtld_allocations
        ? __gultall_test_rtld_allocations() : 0;
    result->images = 0;
    int walk = dl_iterate_phdr(count_image, &result->images);
    if (walk) {
        printf("M46A TLS churn loader accounting failed: %d\n", walk);
        return false;
    }

    // Generated reports use the native streaming handle, not the
    // regular-file cursor requested by a hosted O_RDONLY open.
    static const char path[] = "/sys/processes";
    gultall_fs_open_desc open = {
        sizeof(open), 1, 0, (uintptr_t)path, sizeof(path) - 1, GULTALL_FS_READ,
    };
    int64_t handle = gultall_fs_open((uintptr_t)&open);
    if (handle < 0) {
        printf("M46A TLS churn process report open failed: %" PRId64 "\n", handle);
        return false;
    }

    char row[1024], chunk[512];
    gultall_fs_io_desc io = {
        sizeof(io), 1, 0, handle, (uintptr_t)chunk, sizeof(chunk), 0,
    };
    size_t used = 0;
    bool found = false;
    bool valid = true;
    int64_t count;
    while (valid && (count = gultall_fs_read((uintptr_t)&io)) > 0) {
        for (size_t i = 0; i < (size_t)count; ++i) {
            if (chunk[i] != '\n') {
                if (used == sizeof(row) - 1) {
                    valid = false;
                    break;
                }
                row[used++] = chunk[i];
                continue;
            }
            row[used] = 0;
            used = 0;
            if (!strstr(row, "\"name\":\"m46a_tls_churn\""))
                continue;
            const char key[] = "\"resident_bytes\":";
            char *number = strstr(row, key);
            if (found || !number) {
                valid = false;
                break;
            }
            char *end;
            number += sizeof(key) - 1;
            result->resident = strtoull(number, &end, 10);
            found = end != number && *end == ',';
            valid = found;
        }
    }
    bool closed = gultall_handle_close(handle) == 0;
    if (!valid || !found || count < 0)
        printf("M46A TLS churn process row unavailable: %" PRId64 "\n", count);
    return valid && found && count == 0 && closed;
}

int main(void) {
    struct shared shared = {
        .lock = PTHREAD_MUTEX_INITIALIZER,
        .progress = PTHREAD_COND_INITIALIZER,
        .active = PTHREAD_COND_INITIALIZER,
        .sleeping = PTHREAD_COND_INITIALIZER,
    };
    void *initial = dlopen(plugin_path, RTLD_NOW | RTLD_LOCAL);
    if (!initial) {
        printf("M46A TLS churn initial load failed: %s\n", dlerror());
        return 1;
    }
    shared.probe = dlsym(initial, "m46a_tls_churn_slot");
    if (!shared.probe || !use_tls(shared.probe, workers)) {
        dlclose(initial);
        return 1;
    }

    struct worker states[workers];
    pthread_t threads[workers];
    unsigned created = 0;
    for (; created < workers; ++created) {
        states[created] = (struct worker){&shared, created};
        if (pthread_create(&threads[created], NULL, thread, &states[created]))
            break;
    }
    pthread_mutex_lock(&shared.lock);
    while (shared.ready != created)
        pthread_cond_wait(&shared.progress, &shared.lock);
    bool ready = created == workers && !shared.failed;
    pthread_mutex_unlock(&shared.lock);

    int status = 0;
    struct measurements baseline = {0}, final = {0};
    if (dlclose(initial) || !ready) {
        status = 2;
        goto finish;
    }
    for (unsigned i = 0; i < warmup_cycles; ++i) {
        if (!cycle(&shared, false)) {
            status = 3;
            goto finish;
        }
    }
    puts("M46A starting allocation rollback and churn");
    // Warm the report reader itself before capturing the baseline.
    if (!measure(&baseline) || !measure(&baseline)) {
        status = 4;
        goto finish;
    }
    // With all workers registered and idle, fail every rtld allocator call in
    // a warmed transaction, including relocation-provider and per-thread TLS
    // storage. A successful budget ends the sweep.
    bool have_budget = __gultall_test_rtld_budget != NULL;
    bool have_allocs = __gultall_test_rtld_allocations != NULL;
    if (have_budget != have_allocs) {
        status = 9;
        goto finish;
    }
    if (have_budget) {
        for (size_t budget = 0;; ++budget) {
            dlerror();
            __gultall_test_rtld_budget(budget);
            void *image = dlopen(plugin_path, RTLD_NOW | RTLD_GLOBAL);
            __gultall_test_rtld_budget(SIZE_MAX);
            if (image) {
                if (!budget || dlclose(image)) {
                    status = 10;
                    goto finish;
                }
                printf("M46A rtld allocation rollback: PASS (%zu sites)\n", budget);
                break;
            }
            if (!dlerror() || !measure(&final) || final.allocations != baseline.allocations
                || final.images != baseline.images || final.resident != baseline.resident) {
                printf("M46A rollback mismatch at budget %zu: rtld=%zu/%zu images=%u/%u resident=%"
                       PRIu64 "/%" PRIu64 "\n", budget, final.allocations, baseline.allocations,
                       final.images, baseline.images, final.resident, baseline.resident);
                status = 11;
                goto finish;
            }
        }
        // Hold slot 1 occupied so loading the plugin requires growing every
        // registered thread's DTV and owner cache to slot 2, then sweep budgets.
        void *holder = dlopen("/lib/libm46a_tls_register.so", RTLD_NOW | RTLD_LOCAL);
        if (!holder || !measure(&baseline) || !measure(&baseline)) {
            if (holder)
                dlclose(holder);
            status = 12;
            goto finish;
        }
        for (size_t budget = 0;; ++budget) {
            dlerror();
            __gultall_test_rtld_budget(budget);
            void *image = dlopen(plugin_path, RTLD_NOW | RTLD_LOCAL);
            __gultall_test_rtld_budget(SIZE_MAX);
            if (image) {
                if (!budget || dlclose(image)) {
                    dlclose(holder);
                    status = 13;
                    goto finish;
                }
                printf("M46A rtld slot-growth rollback: PASS (%zu sites)\n", budget);
                break;
            }
            if (!dlerror() || !measure(&final) || final.allocations != baseline.allocations
                || final.images != baseline.images) {
                printf("M46A slot-growth rollback mismatch at budget %zu: rtld=%zu/%zu images=%u/%u\n",
                       budget, final.allocations, baseline.allocations, final.images, baseline.images);
                dlclose(holder);
                status = 14;
                goto finish;
            }
        }
        if (dlclose(holder)) {
            status = 15;
            goto finish;
        }
        // Flush any lazy slot-2 TLS block retirement on the active workers and
        // re-capture baseline before running the 2,000 fixed-occupancy cycles.
        if (!cycle(&shared, false) || !measure(&baseline) || !measure(&baseline)) {
            status = 16;
            goto finish;
        }
    } else {
        puts("M46A rtld test hooks: omitted (production ld.so)");
    }
    for (unsigned i = 0; i < test_cycles; ++i) {
        if (!cycle(&shared, false)) {
            status = 5;
            goto finish;
        }
    }
    if (!measure(&final)) {
        status = 6;
        goto finish;
    }
    printf("M46A TLS churn resident bytes %" PRIu64 " -> %" PRIu64
            ", committed images %u -> %u, rtld allocations %zu -> %zu\n",
            baseline.resident, final.resident, baseline.images, final.images,
            baseline.allocations, final.allocations);
    if (final.resident != baseline.resident || final.images != baseline.images
        || final.allocations != baseline.allocations) {
        status = 7;
        goto finish;
    }
    if (!cycle(&shared, true))
        status = 8;

finish:
    pthread_mutex_lock(&shared.lock);
    shared.stop = true;
    pthread_cond_broadcast(&shared.active);
    pthread_cond_broadcast(&shared.sleeping);
    pthread_mutex_unlock(&shared.lock);
    for (unsigned i = 0; i < created; ++i) {
        if (pthread_join(threads[i], NULL))
            status = 9;
    }
    if (status)
        printf("M46A TLS churn failed: %d\n", status);
    else
        puts("M46A TLS churn and sleeping-thread refresh: PASS");
    return status;
}
