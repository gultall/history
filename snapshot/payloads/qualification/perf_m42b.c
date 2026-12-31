#define _GNU_SOURCE
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <inttypes.h>
#include <pthread.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#include "../lib/gultall.h"

#define CHECK(condition) do { \
    if (!(condition)) { \
        fprintf(stderr, "M42B BENCH ERROR line=%d errno=%d: %s\n", __LINE__, errno, #condition); \
        exit(EXIT_FAILURE); \
    } \
} while (0)

enum { PAGE = 4096, MAX_REQUEST = 65536, MAX_OPS = 64, WORKERS = 4, ITERATIONS = 16 };

static unsigned char buffer[MAX_REQUEST];
static char output_buffer[256 * 1024];
static uint64_t samples[MAX_OPS];

static unsigned char pattern(size_t offset, unsigned salt) {
    return (unsigned char)((offset * 29) ^ (offset >> 9) ^ (offset >> 15) ^ salt);
}

struct device_counts {
    uint64_t reads, writes, read_bytes, write_bytes;
};
static char disk_stats[128];

static uint64_t report_value(const char *report, const char *key) {
    const char *value = strstr(report, key);
    CHECK(value);
    char *end;
    uint64_t parsed = strtoull(value + strlen(key), &end, 10);
    CHECK(end != value + strlen(key));
    return parsed;
}

static void read_report(const char *path, char *report, size_t capacity) {
    gultall_fs_open_desc open_report = {
        sizeof(open_report), 1, 0, (uintptr_t)path, strlen(path), GULTALL_FS_READ
    };
    const int64_t file = gultall_fs_open((uintptr_t)&open_report);
    CHECK(file > 0);
    gultall_fs_io_desc io = {
        sizeof(io), 1, 0, (uint64_t)file, (uintptr_t)report, capacity - 1, 0
    };
    int64_t length = gultall_fs_read((uintptr_t)&io);
    CHECK(length > 0 && (size_t)length < capacity);
    report[length] = 0;
    CHECK(gultall_handle_close(file) == 0);
}

static struct device_counts device_counts(void) {
    char report[1024];
    read_report(disk_stats, report, sizeof(report));
    return (struct device_counts){
        report_value(report, "\"read_operations\":"),
        report_value(report, "\"write_operations\":"),
        report_value(report, "\"read_bytes\":"),
        report_value(report, "\"write_bytes\":")
    };
}

static void storage_pass(int64_t file, const char *phase, size_t size, unsigned count,
                         bool random, bool writing, unsigned salt, bool native) {
    const struct device_counts before = device_counts();
    // An odd multiplier permutes the entire power-of-two range.
    for (unsigned i = 0; i < count; ++i) {
        const size_t index = random ? (i * 37 + 11) & (count - 1) : i;
        const size_t offset = index * size;
        if (writing)
            for (size_t j = 0; j < size; ++j)
                buffer[j] = pattern(offset + j, salt);
        if (!native) CHECK(lseek(file, (off_t)offset, SEEK_SET) == (off_t)offset);
        const uint64_t start = gultall_monotonic_time();
        size_t transferred = 0;
        while (transferred < size) {
            const size_t pending = size - transferred;
            int64_t done;
            if (native) {
                gultall_fs_io_desc io = {56, 1, 0, file, (uintptr_t)(buffer + transferred), pending, offset + transferred};
                done = writing ? gultall_fs_write((uintptr_t)&io) : gultall_fs_read((uintptr_t)&io);
            } else {
                done = writing ? write(file, buffer + transferred, pending)
                               : read(file, buffer + transferred, pending);
            }
            CHECK(done > 0 && (size_t)done <= pending);
            transferred += (size_t)done;
        }
        samples[i] = gultall_monotonic_time() - start;
        if (!writing)
            for (size_t j = 0; j < size; ++j)
                CHECK(buffer[j] == pattern(offset + j, salt));
    }
    const struct device_counts after = device_counts();
    printf("DEVICE %s %zu %s %" PRIu64 " %" PRIu64 " %" PRIu64 " %" PRIu64 "\n",
           phase, size, random ? "random" : "sequential",
           after.reads - before.reads, after.writes - before.writes,
           after.read_bytes - before.read_bytes, after.write_bytes - before.write_bytes);
    for (unsigned i = 0; i < count; ++i)
        printf("IO %s %zu %s %u %" PRIu64 "\n", phase, size,
               random ? "random" : "sequential", i, samples[i]);
}

static void storage(void) {
    // The repeatable VM has one whole disk, reported under its boot-local name.
    DIR *disks = opendir("/sys/disk");
    CHECK(disks);
    struct dirent *entry;
    while ((entry = readdir(disks))) {
        if (entry->d_name[0] == '.')
            continue;
        CHECK(disk_stats[0] == 0);
        int length = snprintf(disk_stats, sizeof(disk_stats), "/sys/disk/%s/stats", entry->d_name);
        CHECK(length > 0 && (size_t)length < sizeof(disk_stats));
    }
    CHECK(closedir(disks) == 0);
    CHECK(disk_stats[0]);
    for (size_t size = PAGE; size <= MAX_REQUEST; size *= 16) {
        const unsigned count = size == PAGE ? MAX_OPS : 16;
        for (unsigned random = 0; random < 2; ++random) {
            char path[64];
            CHECK(snprintf(path, sizeof(path), "/tests/perf-%zu-%u", size, random) > 0);
            int file = open(path, O_RDONLY);
            CHECK(file >= 0);
            storage_pass(file, "first-read", size, count, random, false, 42, false);
            CHECK(close(file) == 0);
            file = open(path, O_RDONLY);
            CHECK(file >= 0);
            storage_pass(file, "repeat-read", size, count, random, false, 42, false);
            CHECK(close(file) == 0);
        }
        const char *paths[] = {"./m42b-benchmark-sync", "./m42b-benchmark-buffered", "/tmp/m42b-benchmark-scratch"};
        for (unsigned target = 0; target < 3; ++target) {
            const char *scratch = paths[target];
            const bool native = target != 2;
            const bool buffered = target == 1;
            const char *phase = !native ? "ramfs-write" : buffered ? "ext4-buffered-write" : "ext4-durable-write";
            const char *verify = !native ? "ramfs-verify" : buffered ? "ext4-buffered-verify" : "ext4-verify";
            const gultall_fs_open_desc descriptor = {
                48, 1, GULTALL_FS_CREATE | (target == 0 ? GULTALL_FS_SYNC : 0),
                (uintptr_t)scratch, strlen(scratch), GULTALL_FS_READ | GULTALL_FS_WRITE
            };
            int64_t file = native ? gultall_fs_open((uintptr_t)&descriptor)
                                  : open(scratch, O_CREAT | O_EXCL | O_RDWR, 0600);
            CHECK(file >= 0);
            // Sequential writes materialize the extent. The random pass
            // overwrites those blocks and isolates access order from hole growth.
            for (unsigned random = 0; random < 2; ++random) {
                unsigned salt = 43 + random;
                storage_pass(file, phase, size, count, random, true, salt, native);
                if (buffered) {
                    uint64_t start = gultall_monotonic_time();
                    CHECK(gultall_fsync(file) == 0);
                    uint64_t elapsed = gultall_monotonic_time() - start;
                    printf("FSYNC %zu %s %" PRIu64 "\n", size, random ? "random" : "sequential", elapsed);
                }
                storage_pass(file, verify, size, count, random, false, salt, native);
            }
            CHECK((native ? gultall_handle_close(file) : close(file)) == 0);
            gultall_fs_path_desc remove = {
                sizeof(remove), 1, 0, (uintptr_t)scratch, strlen(scratch)
            };
            CHECK(gultall_fs_remove((uintptr_t)&remove) == 0);
        }
    }
}

// Measure resident user-buffer copies on a preallocated ramfs file. The
// syscall and ramfs transfer are included, with storage and page faults out
// of the timed interval.
static void user_copies(size_t size) {
    const char scratch[] = "/tmp/m44d-copy-bench";
    const gultall_fs_open_desc open_desc = {
        sizeof(open_desc), 1, GULTALL_FS_CREATE,
        (uintptr_t)scratch, sizeof(scratch) - 1, GULTALL_FS_READ | GULTALL_FS_WRITE
    };
    int64_t file = gultall_fs_open((uintptr_t)&open_desc);
    CHECK(file > 0);
    gultall_fs_io_desc io = {
        sizeof(io), 1, 0, file, (uintptr_t)buffer, size, 0
    };
    for (size_t i = 0; i < size; ++i)
        buffer[i] = pattern(i, 44);
    CHECK(gultall_fs_write((uintptr_t)&io) == (int64_t)size);
    for (unsigned i = 0; i < ITERATIONS; ++i) {
        uint64_t start = gultall_monotonic_time();
        CHECK(gultall_fs_write((uintptr_t)&io) == (int64_t)size);
        uint64_t copy_in = gultall_monotonic_time() - start;
        memset(buffer, 0, size);
        start = gultall_monotonic_time();
        CHECK(gultall_fs_read((uintptr_t)&io) == (int64_t)size);
        uint64_t copy_out = gultall_monotonic_time() - start;
        for (size_t j = 0; j < size; ++j)
            CHECK(buffer[j] == pattern(j, 44));
        printf("COPY %zu %u %" PRIu64 " %" PRIu64 "\n", size, i, copy_in, copy_out);
    }
    CHECK(gultall_handle_close(file) == 0);
    const gultall_fs_path_desc remove = {
        sizeof(remove), 1, 0, (uintptr_t)scratch, sizeof(scratch) - 1
    };
    CHECK(gultall_fs_remove((uintptr_t)&remove) == 0);
}

static uint64_t memory_available(void) {
    char text[1024];
    read_report("/sys/summary", text, sizeof(text));
    return report_value(text, "\"memory_available_bytes\":");
}

struct allocation {
    uint64_t setup, first_touch, second_touch, release;
};
struct worker {
    size_t size;
    bool demand;
    struct allocation samples[ITERATIONS];
};

static pthread_barrier_t ready, touched, reclaim, released;

static void barrier(pthread_barrier_t *b) {
    int error = pthread_barrier_wait(b);
    CHECK(error == 0 || error == PTHREAD_BARRIER_SERIAL_THREAD);
}

static void *allocations(void *arg) {
    struct worker *worker = arg;
    for (unsigned i = 0; i < ITERATIONS; ++i) {
        barrier(&ready);
        uint64_t start = gultall_monotonic_time();
        int64_t base = worker->demand ? gultall_allocate_demand(0, worker->size, 3)
                                     : gultall_allocate(0, worker->size, 3);
        uint64_t mapped = gultall_monotonic_time();
        CHECK(base > 0);
        volatile unsigned char *pages = (void *)(uintptr_t)base;
        for (size_t at = 0; at < worker->size; at += PAGE) {
            CHECK(pages[at] == 0);
            pages[at] = 0x42;
        }
        uint64_t first = gultall_monotonic_time();
        for (size_t at = 0; at < worker->size; at += PAGE)
            CHECK(pages[at] == 0x42);
        uint64_t second = gultall_monotonic_time();
        barrier(&touched);
        barrier(&reclaim);
        uint64_t releasing = gultall_monotonic_time();
        CHECK(gultall_release(base, worker->size) == 0);
        uint64_t done = gultall_monotonic_time();
        worker->samples[i] = (struct allocation){mapped - start, first - mapped,
                                                second - first, done - releasing};
        barrier(&released);
    }
    return NULL;
}

static void memory_case(size_t size, unsigned count, bool demand) {
    struct worker workers[WORKERS] = {0};
    pthread_t threads[WORKERS];
    pthread_barrier_t *const barriers[] = {&ready, &touched, &reclaim, &released};
    for (unsigned b = 0; b < sizeof(barriers) / sizeof(*barriers); ++b)
        CHECK(pthread_barrier_init(barriers[b], NULL, count + 1) == 0);
    for (unsigned i = 0; i < count; ++i) {
        workers[i].size = size;
        workers[i].demand = demand;
        CHECK(pthread_create(&threads[i], NULL, allocations, &workers[i]) == 0);
    }
    uint64_t before[ITERATIONS], resident[ITERATIONS], after[ITERATIONS];
    for (unsigned i = 0; i < ITERATIONS; ++i) {
        before[i] = memory_available();
        barrier(&ready);
        barrier(&touched);
        resident[i] = memory_available();
        barrier(&reclaim);
        barrier(&released);
        after[i] = memory_available();
        // Global counts can drift. At 2 MiB, require at least 90% of the
        // expected data frames back after every synchronized release.
        if (size >= 2 * 1024 * 1024)
            CHECK(after[i] > resident[i] && after[i] - resident[i] >= size * count * 9 / 10);
    }
    for (unsigned i = 0; i < count; ++i)
        CHECK(pthread_join(threads[i], NULL) == 0);
    for (unsigned b = 0; b < sizeof(barriers) / sizeof(*barriers); ++b)
        CHECK(pthread_barrier_destroy(barriers[b]) == 0);
    for (unsigned i = 0; i < ITERATIONS; ++i) {
        printf("RECLAIM %s %zu %u %u %" PRIu64 " %" PRIu64 " %" PRIu64 "\n",
               demand ? "demand" : "committed", size, count, i,
               before[i], resident[i], after[i]);
        for (unsigned w = 0; w < count; ++w) {
            struct allocation sample = workers[w].samples[i];
            printf("MEM %s %zu %u %u %u %" PRIu64 " %" PRIu64 " %" PRIu64 " %" PRIu64 "\n",
                   demand ? "demand" : "committed", size, count, i, w, sample.setup,
                   sample.first_touch, sample.second_touch, sample.release);
        }
    }
}

int main(int argc, char **argv) {
    CHECK(argc == 2);
    CHECK(setvbuf(stdout, output_buffer, _IOFBF, sizeof(output_buffer)) == 0);
    if (strcmp(argv[1], "io") == 0) {
        storage();
        puts("M42B BENCH PASS");
        CHECK(fflush(stdout) == 0);
        return EXIT_SUCCESS;
    }
    CHECK(strcmp(argv[1], "memory") == 0);
    const size_t sizes[] = {PAGE, MAX_REQUEST, 2 * 1024 * 1024};
    for (unsigned i = 0; i < sizeof(sizes) / sizeof(*sizes); ++i)
        for (unsigned count = 1; count <= WORKERS; count *= WORKERS)
            for (unsigned demand = 0; demand < 2; ++demand)
                memory_case(sizes[i], count, demand);
    user_copies(PAGE);
    user_copies(MAX_REQUEST);
    puts("M42B BENCH PASS");
    CHECK(fflush(stdout) == 0);
    return EXIT_SUCCESS;
}
