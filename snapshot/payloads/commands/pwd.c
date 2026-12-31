#include "common.h"
int payload_main(const gultall_startup *s) {
    const char **v=(void*)s->argv;
    uint64_t c=s->argc;
    int64_t i=operands(c,v);
    if(i<0||(uint64_t)i!=c)return usage("pwd [--]");
    user_buffer b= {
        0
    };
    int64_t rc=cwd(&b);
    if(rc<0) {
        user_free(&b);
        return error("pwd","cwd",rc);
    }
    put(b.data,b.length);
    text("\n");
    user_free(&b);
    return finish(0);
}
