#include <complex.h>
#include <errno.h>
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

#define CHECK(condition) do { \
    if (!(condition)) { \
        fprintf(stderr, "mlibc_probe:%d: %s (errno %d)\n", __LINE__, #condition, errno); \
        exit(EXIT_FAILURE); \
    } \
} while (0)

static _Thread_local volatile unsigned initialized = 41;
static _Thread_local volatile unsigned zeroed;
static unsigned constructor_ran;

__attribute__((constructor)) static void init(void) {
    constructor_ran = initialized;
    zeroed = 1;
}

static void memory_and_time(void) {
    CHECK(constructor_ran == 41 && initialized == 41 && zeroed == 1);
    char *text = malloc(16);
    CHECK(text);
    strcpy(text, "gultall");
    char *grown = realloc(text, 8192);
    CHECK(grown && strlen(grown) == sizeof("gultall") - 1 && !strcmp(grown, "gultall"));
    volatile size_t too_big = SIZE_MAX;
    errno = 0;
    CHECK(!realloc(grown, too_big) && errno == ENOMEM && !strcmp(grown, "gultall"));
    // Beyond the 1 GiB QEMU guest's physical capacity, but within the type
    // and virtual address limits. Exercise native eager-allocation rollback.
    void *(*volatile allocate)(size_t) = malloc;
    errno = 0;
    CHECK(!allocate(UINT64_C(1) << 44) && errno == ENOMEM);
    free(grown);
    volatile double complex input = 1.0 + 2.0 * I;
    double complex conjugate = conj(input);
    double complex norm = input * conjugate;
    CHECK(creal(norm) == 5.0 && cimag(norm) == 0.0);


    struct timespec before, now, utc;
    CHECK(clock_gettime(CLOCK_REALTIME, &utc) == 0 && utc.tv_sec > 0 && utc.tv_nsec == 0);
    CHECK(clock_gettime((clockid_t)-1, &now) == -1 && errno == EINVAL);
    CHECK(clock_gettime(CLOCK_MONOTONIC, &before) == 0);
    initialized++;
    do {
        CHECK(clock_gettime(CLOCK_MONOTONIC, &now) == 0);
        CHECK(initialized == 42 && zeroed == 1 && now.tv_nsec >= 0 && now.tv_nsec < 1000000000);
    } while (now.tv_sec == before.tv_sec && now.tv_nsec - before.tv_nsec < 25000000);
}

static void files(const char *path) {
    int fd = open(path, O_CREAT | O_EXCL | O_RDWR, 0600);
    CHECK(fd >= 3);
    CHECK(open(path, O_CREAT | O_EXCL | O_RDWR, 0600) == -1 && errno == EEXIST);
    CHECK(write(fd, "abcdef", 6) == 6 && lseek(fd, -3, SEEK_END) == 3);
    CHECK(write(fd, "XYZ", 3) == 3 && lseek(fd, 0, SEEK_SET) == 0);
    CHECK(lseek(fd, -1, SEEK_SET) == -1 && errno == EINVAL);
    char data[8] = {0};
    CHECK(read(fd, data, sizeof(data)) == 6 && !strcmp(data, "abcXYZ"));
    CHECK(read(fd, data, sizeof(data)) == 0 && close(fd) == 0);
    CHECK(close(fd) == -1 && errno == EBADF);
    int dirfd = open("/tmp", O_RDONLY);
    CHECK(dirfd >= 0 && close(dirfd) == 0);
    CHECK(open("/tmp", O_WRONLY) == -1 && errno == EISDIR);
    CHECK(open("/tmp", O_RDWR) == -1 && errno == EISDIR);
    CHECK(open("/tmp/m41a-does-not-exist", O_RDONLY) == -1 && errno == ENOENT);

    // Exceed the table's initial allocation and check independently opened
    // descriptors, access mode validation and descriptor-number reuse.
    int handles[40];
    for (unsigned i = 0; i < sizeof(handles) / sizeof(*handles); ++i) {
        handles[i] = open(path, O_RDONLY);
        CHECK(handles[i] == fd + (int)i);
        CHECK(read(handles[i], data, 3) == 3 && !memcmp(data, "abc", 3));
        CHECK(write(handles[i], data, 1) == -1 && errno == EBADF);
    }
    for (unsigned i = 0; i < sizeof(handles) / sizeof(*handles); ++i)
        CHECK(close(handles[i]) == 0);

    FILE *file = fopen(path, "w+");
    CHECK(file && fprintf(file, "%s %d\n", "hosted", 41) == 10);
    CHECK(fseek(file, 0, SEEK_SET) == 0);
    char line[32];
    CHECK(fgets(line, sizeof(line), file) && !strcmp(line, "hosted 41\n"));
    CHECK(!fgets(line, sizeof(line), file) && feof(file) && fclose(file) == 0);
}

int main(int argc, char **argv) {
    const char *path = NULL;
    int option;
    while ((option = getopt(argc, argv, "f:")) != -1) {
        if (option != 'f')
            return 2;
        path = optarg;
    }
    if (!path || optind != argc)
        return 2;

    const char *witness = getenv("M41A_WITNESS");
    CHECK(witness && !strcmp(witness, "two words"));
    memory_and_time();
    files(path);
    CHECK(fputs("M41A HOSTED LIBC PASS\n", stdout) >= 0 && fflush(stdout) == 0);
    CHECK(fputs("M41A HOSTED STDERR PASS\n", stderr) >= 0 && fflush(stderr) == 0);
    return 0;
}
