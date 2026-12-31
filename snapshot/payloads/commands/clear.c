#include "common.h"
int payload_main(const gultall_startup *s) {
    const char **v=(void*)s->argv;
    uint64_t c=s->argc;
    int64_t i=operands(c,v);
    if(i<0||(uint64_t)i!=c)return usage("clear [--]");
    int64_t r=gultall_console_control(0);
    return r<0?error("clear","console",r):0;
}
