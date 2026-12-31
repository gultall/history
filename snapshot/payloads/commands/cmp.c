#define GULTALL_COMMAND_FAILURE_STATUS 2
#include "common.h"
/* A positive short read is a committed prefix, not EOF. Fund no storage here:
 * fill one bounded block, retrying its remainder until zero or an actual error.
 * Unequal completed blocks then establish a shorter file, not unequal I/O sizes. */
static int64_t block(uint64_t h,unsigned char *bytes,uint64_t size,uint64_t at) {
    uint64_t used=0;
    while(used<size) {
        int64_t n=io(29,h,bytes+used,size-used,at+used);
        if(n<0)return n;
        if(!n)break;
        used+=n;
    }
    return used;
}
int payload_main(const gultall_startup *s) {
    const char **v=(void*)s->argv;
    uint64_t c=s->argc;
    int64_t i=operands(c,v);
    if(i<0||(uint64_t)i+2!=c)return usage("cmp [--] <file1> <file2>");
    int64_t a=open_path(v[i],0,1),b=open_path(v[i+1],0,1);
    int status=2;
    if(a<0||b<0) {
        error("cmp",a<0?v[i]:v[i+1],a<0?a:b);
        goto done;
    }
    static unsigned char x[4096],y[4096];
    uint64_t at=0;
    for(;;) {
        int64_t n=block(a,x,sizeof x,at),m=block(b,y,sizeof y,at);
        if(n<0||m<0) {
            error("cmp",n<0?v[i]:v[i+1],n<0?n:m);
            break;
        }
        int64_t common=n<m?n:m;
        for(int64_t j=0;j<common;j++)if(x[j]!=y[j]) {
            text("cmp: differ at byte ");
            number(at+j+1);
            text("\n");
            status=1;
            goto done;
        }
        if(n!=m) {
            text("cmp: EOF on ");
            text(n<m?v[i]:v[i+1]);
            text("\n");
            status=1;
            break;
        }
        if(!n) {
            status=0;
            break;
        }
        at+=n;
    }
    done:if(a>=0)gultall_handle_close(a);
    if(b>=0)gultall_handle_close(b);
    return flush()?status:2;
}
