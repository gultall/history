#include <stdio.h>

int main(int argc, char **argv) {
    (void)argv;
    if (argc != 1)
        return 2;

    char buffer[4096];
    size_t count;
    while ((count = fread(buffer, 1, sizeof(buffer), stdin)) != 0) {
        if (fwrite(buffer, 1, count, stdout) != count)
            break;
    }
    if (ferror(stdin) || ferror(stdout) || fflush(stdout) == EOF) {
        fputs("mlibc_copy: stream I/O failed\n", stderr);
        return 1;
    }
    return 0;
}
