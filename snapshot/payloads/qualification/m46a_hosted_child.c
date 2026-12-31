#include <pthread.h>
#include <unistd.h>

extern int m46a_ctor_result(void);
extern int m46a_hosted_next(void);

static void *worker(void *value) {
    volatile char check[32];
    check[0] = 'T';
    return check[0] == 'T' ? value : 0;
}

int main(void) {
    char byte;
    static const char ready[] = "R";
    static const char output[] = "M46A main stdout\n";
    static const char diagnostic[] = "M46A main stderr\n";
    if (!m46a_ctor_result() || m46a_hosted_next() != 1)
        return 1;
    if (write(STDOUT_FILENO, ready, 1) != 1)
        return 4;
    if (read(5, &byte, 1) != 1 || byte != 'M' || m46a_hosted_next() != 2)
        return 5;
    pthread_t thread;
    void *result;
    if (pthread_create(&thread, NULL, worker, &byte)
            || pthread_join(thread, &result) || result != &byte)
        return 2;
    if (write(STDOUT_FILENO, output, sizeof(output) - 1) != sizeof(output) - 1
            || write(STDERR_FILENO, diagnostic, sizeof(diagnostic) - 1)
                    != sizeof(diagnostic) - 1)
        return 3;
    return 0;
}
