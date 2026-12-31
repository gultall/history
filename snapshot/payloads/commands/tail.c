#include "lines.h"
int payload_main(const gultall_startup *s) {
    const char **v=(void*)s->argv;
    uint64_t c=s->argc,i,n;
    if(!line_options(c,v,&i,&n)||i>=c)return usage("tail [-n N] [--] <file>...");
    int status=0;
    uint64_t first=i;
    static unsigned char b[4096];
    for(;i<c;i++) {
        int64_t h=open_path(v[i],0,9);
        if(h<0) {
            status=error("tail",v[i],h);
            continue;
        }
        gultall_fs_metadata m;
        int64_t r=metadata(h,&m);
        if(r<0||m.kind!=1) {
            status=error("tail",v[i],r<0?r:-22);
            gultall_handle_close(h);
            continue;
        }
        if(c-first>1) {
            if(i>first)text("\n");
            text("==> ");
            text(v[i]);
            text(" <==\n");
        }
        uint64_t end=m.bytes,start=end,lines=0,scan=end;
        if(n) {
            start=0;
            while(scan) {
                uint64_t at=scan>sizeof b?scan-sizeof b:0,len=scan-at;
                r=io(29,h,b,len,at);
                if(r<0||(uint64_t)r!=len) {
                    status=error("tail",v[i],r<0?r:-5);
                    goto next;
                }
                for(uint64_t j=len;j>0;j--) {
                    uint64_t pos=at+j-1;
                    if(b[j-1]=='\n'&&pos!=end-1&&++lines==n) {
                        start=pos+1;
                        goto found;
                    }
                }
                scan=at;
            }
        }
        found:while(start<end) {
            uint64_t len=end-start;
            if(len>sizeof b)len=sizeof b;
            r=io(29,h,b,len,start);
            if(r<0||(uint64_t)r!=len) {
                status=error("tail",v[i],r<0?r:-5);
                break;
            }
            if(!put(b,r)) {
                status=1;
                break;
            }
            start+=r;
        }
        next:gultall_handle_close(h);
    }
    return finish(status);
}
