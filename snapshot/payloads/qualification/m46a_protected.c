#include <dlfcn.h>
#include <elf.h>
#include <spawn.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/auxv.h>
#include <sys/wait.h>

#include "../lib/gultall.h"

extern char **environ;

static int64_t try_image_map(const char *path) {
    char resolved[128];
    gultall_image_map_result result = {
        .size = sizeof(result),
        .version = 1,
        .path = (uintptr_t)resolved,
        .path_capacity = sizeof(resolved),
    };
    int64_t status = gultall_image_map((uintptr_t)path, strlen(path), 0, 0, (uintptr_t)&result);
    if (status == 0)
        gultall_munmap(result.base, result.span_bytes);
    return status;
}

static int check_dlopen_ok(const char *path) {
    void *handle = dlopen(path, RTLD_NOW);
    if (!handle) {
        fprintf(stderr, "dlopen(%s) failed: %s\n", path, dlerror());
        return 0;
    }
    return dlclose(handle) == 0;
}

static int check_dlopen_denied(const char *path, const char *diagnostic) {
    dlerror();
    void *handle = dlopen(path, RTLD_NOW);
    if (handle) {
        dlclose(handle);
        fprintf(stderr, "dlopen(%s) unexpectedly succeeded\n", path);
        return 0;
    }
    const char *error = dlerror();
    if (!error || !strstr(error, path) || !strstr(error, diagnostic)) {
        fprintf(stderr, "dlopen(%s) error mismatch: %s\n", path, error ? error : "<null>");
        return 0;
    }
    return 1;
}

static int check_protected_rules(const char *rel_dso, const char *bob_dso,
                                 const char *fat_dso, const char *admin_dso) {
    int64_t rel_status = try_image_map(rel_dso);
    int64_t bob_status = try_image_map(bob_dso);
    int64_t fat_status = try_image_map(fat_dso);
    if (rel_status != -22 || bob_status != -13 || fat_status != -95) {
        fprintf(stderr, "protected statuses rel=%lld bob=%lld fat=%lld\n",
                (long long)rel_status, (long long)bob_status, (long long)fat_status);
        return 0;
    }
    if (!check_dlopen_denied(bob_dso, "Shared object access denied")
            || !check_dlopen_denied(fat_dso, "Kernel rejected image backing or ELF layout"))
        return 0;
    return check_dlopen_ok("/lib/libm46a_hosted_tls.so") && check_dlopen_ok(admin_dso);
}

int main(int argc, char **argv) {
    if (argc < 2)
        return 1;
    // Direct invocation with a script path as argv[1] when executed as a shebang interpreter.
    if (!strcmp(argv[1], "script") || (argc >= 3 && !strcmp(argv[2], "script"))) {
        const char *execfn = (const char *)getauxval(AT_EXECFN);
        if (getauxval(AT_SECURE) != 1 || !execfn || strcmp(execfn, "/tests/m46a_protected")) {
            fprintf(stderr, "script secure=%lu execfn=%s\n",
                    getauxval(AT_SECURE), execfn ? execfn : "<null>");
            return 2;
        }
        if (try_image_map("./rel/libm46a_rel.so") != -22)
            return 3;
        puts("script:ok");
        return 0;
    }
    if (!strcmp(argv[1], "env-ignored")) {
        if (getauxval(AT_SECURE) != 0) {
            fprintf(stderr, "env-ignored secure=%lu\n", getauxval(AT_SECURE));
            return 12;
        }
        return 0;
    }
    if (!strcmp(argv[1], "wildcard")) {
        if (argc != 5 || getauxval(AT_SECURE) != 0) {
            fprintf(stderr, "wildcard argc=%d secure=%lu\n", argc, getauxval(AT_SECURE));
            return 4;
        }
        if (!check_dlopen_ok(argv[2]) || !check_dlopen_ok(argv[3]) || !check_dlopen_ok(argv[4]))
            return 5;
        if (setenv("LD_LIBRARY_PATH", "/data/shared/poison", 1)
                || setenv("LD_PRELOAD", "/data/shared/poison/libm46a_poison.so", 1))
            return 5;
        pid_t child;
        char *const child_argv[] = {"/tests/m46a_protected", "env-ignored", NULL};
        int status = 0;
        if (posix_spawn(&child, "/tests/m46a_protected", NULL, NULL, child_argv, environ)
                || waitpid(child, &status, 0) != child || !WIFEXITED(status)
                || WEXITSTATUS(status) != 0) {
            fprintf(stderr, "wildcard env-ignored status=%d\n", status);
            return 5;
        }
        puts("wildcard:ok");
        return 0;
    }
    if (!strcmp(argv[1], "protected")) {
        if (argc != 6 || getauxval(AT_SECURE) != 1) {
            fprintf(stderr, "protected argc=%d secure=%lu\n", argc, getauxval(AT_SECURE));
            return 6;
        }
        if (!check_protected_rules(argv[2], argv[3], argv[4], argv[5]))
            return 7;
        pid_t child;
        char *const child_argv[] = {
            "/tests/m46a_protected", "descendant", argv[2], argv[3], argv[4], argv[5], NULL,
        };
        int status = 0;
        if (posix_spawn(&child, "/tests/m46a_protected", NULL, NULL, child_argv, environ)
                || waitpid(child, &status, 0) != child || !WIFEXITED(status)
                || WEXITSTATUS(status) != 0) {
            fprintf(stderr, "protected descendant status=%d\n", status);
            return 8;
        }
        puts("protected:ok");
        return 0;
    }
    if (!strcmp(argv[1], "descendant")) {
        if (argc != 6 || getauxval(AT_SECURE) != 1) {
            fprintf(stderr, "descendant argc=%d secure=%lu\n", argc, getauxval(AT_SECURE));
            return 9;
        }
        return check_protected_rules(argv[2], argv[3], argv[4], argv[5]) ? 0 : 10;
    }
    return 11;
}
