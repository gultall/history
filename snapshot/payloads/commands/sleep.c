#include "common.h"
int payload_main(const gultall_startup *s) {
    const char **v=(void*)s->argv;
    uint64_t c=s->argc;
    int64_t i=operands(c,v);
    uint64_t seconds;
    if(i<0||(uint64_t)i+1!=c||!decimal(v[i],&seconds))return usage("sleep [--] <seconds>");
    uint64_t start=gultall_monotonic_time();
    if(seconds>(UINT64_MAX-start)/1000000000)return usage("sleep [--] <seconds> (duration overflow)");
    gultall_wait_result r= {
        0
    };
    gultall_wait_desc d= {
        64,1,1,0,0,start+seconds*1000000000,PTR(&r),0
    };
    int64_t n=gultall_process_wait(PTR(&d));
    return n==-110?0:error("sleep","wait",n);
}
