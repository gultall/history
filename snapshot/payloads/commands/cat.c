#include "common.h"
#include "stdin.h"
int payload_main(const gultall_startup *s) {
    const char **v=(void*)s->argv;
    uint64_t c=s->argc;
    int64_t i=operands(c,v);
    if(i<0)return usage("cat [--] [FILE...]");
    int status=0;
    static unsigned char b[4096];
    do {
        const char *name=(uint64_t)i<c?v[i]:"-";
        bool stdin_input=user_equal(name,"-");
        int64_t h=stdin_input?0:open_path(name,0,GULTALL_FS_READ);
        if(h<0) {
            status=error("cat",name,h);
            continue;
        }
        uint64_t at=0;
        bool stream=false;
        for(;;) {
            int64_t n=stdin_input?command_stdin(b,sizeof b):io(29,h,b,sizeof b,at);
            // Device reads reject nonzero offsets before consuming bytes.
            if(!stdin_input&&n==-29&&at!=0) {
                stream=true;
                at=0;
                n=io(29,h,b,sizeof b,at);
            }
            if(n<0) {
                status=error("cat",name,n);
                break;
            }
            if(!n)break;
            if(!put(b,n) || (stdin_input && command_stdin_uses_console() && !flush())) {
                if(!stdin_input)gultall_handle_close(h);
                command_stdin_close();
                return 1;
            }
            if(!stream)at+=n;
        }
        if(!stdin_input)gultall_handle_close(h);
    } while((uint64_t)++i<c);
    command_stdin_close();
    return finish(status);
}
