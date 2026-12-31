#include "common.h"
int payload_main(const gultall_startup *s) {
    const char **v=(void*)s->argv;
    uint64_t c=s->argc;
    bool newline=true;
    uint64_t i=1;
    // Conventional echo: only -n is recognized; -- is ordinary text.
    if(i<c&&user_equal(v[i],"-n")) {
        newline=false;
        i++;
    }
    for(uint64_t j=i;j<c;j++) {
        if(j>i)text(" ");
        text(v[j]);
    }
    if(newline)text("\n");
    return finish(0);
}
