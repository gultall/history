#include "manual_output.h"
static bool write_bytes(const unsigned char *p,uint64_t length,bool diagnostic) {
    while(length) {
        uint64_t n=length>256?256:length;
        int64_t sent=diagnostic?gultall_stderr_write(p,n):gultall_console_write((uint64_t)p,n);
        if(sent<=0||(uint64_t)sent>n)return false;
        p+=sent;length-=sent;
    }return true;
}
bool manual_bytes(const unsigned char *p,uint64_t length) {return write_bytes(p,length,false);}
bool manual_direct(const char *s) {return manual_bytes((const unsigned char*)s,user_strlen(s));}
void manual_diagnostic(const char *s) {write_bytes((const unsigned char*)s,user_strlen(s),true);}
manual_output_result manual_output(const user_buffer *rendered,bool rich) {
    manual_output_result r={true,MAN_UNCHANGED};
    if(rich) {
        // The first attempted recovery control already makes presentation dirty.
        r.restoration=MAN_RESTORE_FAILED;
        r.operation_ok=manual_direct("\x18\x1b[0m\x1b[?25h\x1b[?25l");
    }
    if(r.operation_ok)r.operation_ok=manual_bytes(rendered->data,rendered->length);
    if(rich&&manual_direct("\x18\x1b[0m\x1b[?25h\n"))r.restoration=MAN_RESTORED;
    if(!r.operation_ok)manual_diagnostic("man: output failed\n");
    if(r.restoration==MAN_RESTORE_FAILED)manual_diagnostic("man: terminal restoration failed\n");
    return r;
}
int manual_output_status(manual_output_result r) {
    return r.restoration==MAN_RESTORE_FAILED?3:r.operation_ok?0:1;
}
