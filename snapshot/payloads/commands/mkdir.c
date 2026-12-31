#include "common.h"
int payload_main(const gultall_startup *s) {
    const char **v=(void*)s->argv;
    uint64_t c=s->argc;
    int64_t i=operands(c,v);
    if(i<0||(uint64_t)i>=c)return usage("mkdir [--] <path>...");
    int status=0;
    for(; (uint64_t)i<c;i++) {
        int64_t r=path_call(28,v[i],0);
        if(r<0)status=error("mkdir",v[i],r);
    }
    return status;
}
