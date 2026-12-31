#include "common.h"
int payload_main(const gultall_startup *s) {
    const char **v=(void*)s->argv;
    uint64_t c=s->argc;
    int64_t i=operands(c,v);
    if(i<0||(uint64_t)i>=c)return usage("stat [--] <path>...");
    int status=0;
    for(; (uint64_t)i<c;i++) {
        int64_t h=open_path(v[i],0,8);
        if(h==-21)h=open_path(v[i],2,8);
        gultall_fs_metadata_v2 info;
        gultall_fs_metadata_desc request = {sizeof request, 2, 0, h, PTR(&info)};
        int64_t r=h<0?h:gultall_fs_stat(PTR(&request));
        if(r<0)status=error("stat",v[i],r);
        else {
            gultall_fs_metadata m = info.base;
            text(v[i]);
            text(": ");
            text(m.kind==1?"file":m.kind==2?"directory":"device");
            if (info.flags & GULTALL_FS_EXECUTABLE_HINT) text(" executable");
            text(" bytes=");
            number(m.bytes);
            text(" fs=");
            number(m.instance);
            text(" inode=");
            number(m.inode);
            text("\n");
        }
        if(h>=0)gultall_handle_close(h);
    }
    return finish(status);
}
