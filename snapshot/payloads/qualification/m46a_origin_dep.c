unsigned m46a_next(void);

#ifdef M46A_ORIGIN_MAIN
#include <stdio.h>

int main(void) {
    if (m46a_next() != 1)
        return 2;
    puts("M46A origin startup: PASS");
    return 0;
}
#else
unsigned m46a_origin_step(void) {
    return m46a_next();
}
#endif
