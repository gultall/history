// Run in a disposable, writable directory with Clang and LLD in /bin.
// Timings include process startup and teardown. Round zero warms the cache.
#include <spawn.h>
#include <stdio.h>
#include <stdlib.h>
#include <sys/wait.h>
#include <time.h>

static char *env[] = {"PATH=/bin", "TMPDIR=.", "HOME=.", NULL};

static long long now(void) {
    struct timespec ts;
    if (clock_gettime(CLOCK_MONOTONIC, &ts))
        exit(1);
    return ts.tv_sec * 1000000000LL + ts.tv_nsec;
}

static void run(int round, const char *name, char **args) {
    pid_t pid;
    int status;
    long long start = now();
    int error = posix_spawn(&pid, args[0], NULL, NULL, args, env);
    long long launched = now();
    if (error || waitpid(pid, &status, 0) != pid || !WIFEXITED(status) || WEXITSTATUS(status)) {
        fprintf(stderr, "%s failed in round %d (spawn error %d)\n", name, round, error);
        exit(1);
    }
    long long end = now();
    printf("RESULT %d %s %lld %lld\n", round, name, (end - start) / 1000,
           (launched - start) / 1000);
    fflush(stdout);
}

#define RUN(name, ...) run(round, name, (char *[]){__VA_ARGS__, NULL})

int main(void) {
    FILE *f = fopen("tiny.c", "w");
    if (!f || fputs("int main(void){return 0;}\n", f) < 0 || fclose(f))
        return 1;
    f = fopen("mid.c", "w");
    if (!f)
        return 1;
    for (unsigned i = 0; i < 300; ++i)
        if (fprintf(f, "unsigned f%u(unsigned a,unsigned b){for(unsigned j=0;j<32;j++)"
                       "{a=(a^b)*%uu;b+=a>>3;}return a+b;}\n", i, 12345 + i * 2) < 0)
            return 1;
    if (fclose(f))
        return 1;
    for (int round = 0; round < 4; ++round) {
        RUN("clang_start", "/bin/clang", "--version");
        RUN("tiny_obj", "/bin/clang", "-O2", "-fPIC", "-c", "tiny.c", "-o", "tiny.o");
        RUN("ld_start", "/bin/ld.lld", "--version");
        RUN("link_dso", "/bin/ld.lld", "-shared", "tiny.o", "-o", "tiny.so");
#ifdef __linux__
        RUN("tiny_exe", "/bin/clang", "-fuse-ld=lld", "-pie", "-fPIE", "-O2", "tiny.c", "-o", "tiny");
#else
        RUN("tiny_exe", "/bin/clang", "-O2", "tiny.c", "-o", "tiny");
#endif
        RUN("run_exe", "./tiny");
        RUN("medium_obj", "/bin/clang", "-O2", "-fPIC", "-c", "mid.c", "-o", "mid.o");
    }
    return 0;
}
