/* Production call-41 validation through native wrappers, including authority on
 * a grandchild. Sleeping deadlines perform real guest startup work. */
#include "user_log.h"
#define PTR(p) ((uint64_t)(p))
static user_log log_buffer;
static _Noreturn void failed(uint64_t line){
    char text[32]="M12C C FAIL line=";unsigned at=16;char digits[20];unsigned n=0;
    do{digits[n++]='0'+line%10;line/=10;}while(line);while(n)text[at++]=digits[--n];text[at++]='\n';
    gultall_console_write(PTR(text),at);gultall_exit_status(127);
}
#define check(yes) do{if(!(yes))failed(__LINE__);}while(0)
static void say(const char *s){check(user_log_write(&log_buffer,s,user_strlen(s)));}
static int64_t report(uint64_t op,const char *s){return gultall_startup_report(op,PTR(s),user_strlen(s));}
static void packaged_version(void){
    const char *path="/etc/version.jsonc";
    gultall_fs_open_desc open={48,1,0,PTR(path),sizeof("/etc/version.jsonc")-1,9};int64_t h=gultall_fs_open(PTR(&open));check(h>0);
    uint64_t hash=14695981039346656037ULL,offset=0;unsigned char bytes[128];
    for(;;){gultall_fs_io_desc io={56,1,0,h,PTR(bytes),sizeof bytes,offset};int64_t n=gultall_fs_read(PTR(&io));check(n>=0);if(!n)break;
        for(int64_t i=0;i<n;i++){hash^=bytes[i];hash*=1099511628211ULL;}offset+=n;}
    check(gultall_handle_close(h)==0);
    char text[17];static const char hex[]="0123456789abcdef";
    for(unsigned i=0;i<16;i++)text[i]=hex[(hash>>((15-i)*4))&15];text[16]=0;
    say("M12C packaged version fnv=");say(text);say("\n");
}

int payload_main(const gultall_startup *s){
    check(gultall_startup_valid(s) && s->argc==2);
    const char **argv=(void*)s->argv;
    if(user_equal(argv[1],"restricted")){
        check(gultall_startup_report(0,0,1)==-13);
        return 0;
    }
    if(user_equal(argv[1],"hold")){
        gultall_wait_result r;
        gultall_wait_desc initial={64,1,1,0,0,gultall_monotonic_time()+7000000000ULL,PTR(&r),0};
        check(gultall_process_wait(PTR(&initial))==-110);
        check(report(0,"Late service report")==-114);
        say("M12C terminal reports PASS\n");
        for(;;){gultall_wait_desc d={64,1,1,0,0,gultall_monotonic_time()+3600000000000ULL,PTR(&r),0};check(gultall_process_wait(PTR(&d))==-110);}
    }
    packaged_version();
    check(gultall_startup_report(1,0,1)==-13);
    check(gultall_startup_report(GULTALL_STARTUP_SERVICES_READY,0,1)==-13);
    check(gultall_startup_report(GULTALL_STARTUP_STOP,0,1)==-13);
    check(gultall_startup_report(5,0,1)==-22);
    check(gultall_startup_report(0,0,0)==-22);
    check(gultall_startup_report(0,0,41)==-22);
    check(gultall_startup_report(0,0,1)==-14);
    check(report(0,"bad\ntext")==-22);
    gultall_arg args[]={{PTR("startup_probe"),13},{PTR("restricted"),10}};
    gultall_spawn_environment_desc spawn={88,2,0,PTR("/tests/startup_probe"),sizeof("/tests/startup_probe")-1,PTR(args),2,0,0,0,0};
    int64_t h=gultall_process_spawn(PTR(&spawn));check(h>0);
    uint64_t handle=h;gultall_wait_result result;
    gultall_wait_desc wait={64,1,0,PTR(&handle),1,0,PTR(&result),0};
    check(gultall_process_wait(PTR(&wait))==0 && result.kind==1 && result.status==0);
    check(gultall_handle_close(handle)==0);
    // The restricted descendant has no console binding. Publish its PASS
    // marker here after the completion confirms its authority check passed.
    say("M12C descendant authority PASS\n");
    check(report(0,"Service performing startup work")==0);
    say("M12C C startup ABI PASS\n");
    gultall_wait_desc delay={64,1,1,0,0,gultall_monotonic_time()+5000000000ULL,PTR(&result),0};
    check(gultall_process_wait(PTR(&delay))==-110);
    if(user_equal(argv[1],"fail")){
        check(report(2,"Service startup failed")==0);say("M12C service failure reported\n");return 9;
    }
    check(report(0,"Service startup work complete")==0);
    say("M12C delayed work completed\n");return 0;
}
