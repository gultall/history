#include <unistd.h>

static int result;
static int private_counter;

__attribute__((constructor)) static void inherited_descriptor(void) {
    char byte;
    static const char marker[] = "M46A constructor stdout\n";
    if (read(5, &byte, 1) != 1 || byte != 'C')
        return;
    if (write(STDOUT_FILENO, marker, sizeof(marker) - 1) != sizeof(marker) - 1)
        return;
    result = 1;
}

int m46a_ctor_result(void) {
    return result;
}

int m46a_hosted_next(void) {
    return ++private_counter;
}
