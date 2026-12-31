#include "lines.h"
#include "stdin.h"
int payload_main(const gultall_startup *s) {
    const char **v=(void*)s->argv;
    uint64_t c=s->argc,i,n;
    if(!line_options(c,v,&i,&n))return usage("head [-n N] [--] [FILE...]");
    int status=0;
    uint64_t first=i;
    static unsigned char b[4096];
    do {
        const char *name=i<c?v[i]:"-";
        bool stdin_input=user_equal(name,"-");
        int64_t h=stdin_input?0:open_path(name,0,GULTALL_FS_READ);
        if(h<0) {
            status=error("head",name,h);
            continue;
        }
        if(c-first>1) {
            if(i>first)text("\n");
            text("==> ");
            text(v[i]);
            text(" <==\n");
        }
        uint64_t at=0,lines=0;
        while(lines<n) {
            int64_t r=stdin_input?command_stdin(b,sizeof b):io(29,h,b,sizeof b,at);
            if(r<0) {
                status=error("head",name,r);
                break;
            }
            if(!r)break;
            uint64_t end=0;
            while(end<(uint64_t)r) {
                if(b[end++]=='\n'&&++lines==n)break;
            }
            if(!put(b,end)) {
                status=1;
                break;
            }
            at+=r;
        }
        if(!stdin_input)gultall_handle_close(h);
    } while(++i<c);
    command_stdin_close();
    return finish(status);
}
