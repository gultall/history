#include <unistd.h>

__attribute__((constructor)) static void poison_ctor(void) {
    _exit(99);
}

int m46a_poison_symbol(void) {
    return 99;
}
