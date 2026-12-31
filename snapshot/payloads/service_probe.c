/* Opt-in normal-image supervision fixture. Timing, waits and exits happen in
 * the guest. The race and service-OOM modes use init-tests checkpoints, which
 * are absent from production images. */
#include "user_log.h"
#define PTR(p) ((uint64_t)(p))
static user_log diagnostic_log;
static void say(const char *s){if(!user_log_write(&diagnostic_log,s,user_strlen(s)))gultall_exit_status(127);}
__attribute__((unused)) static _Noreturn void demand_oom(void){
    int64_t page=gultall_allocate_demand(0,1ULL<<40,3);if(page<0)gultall_exit_status(127);
    for(uint64_t length=65536;length>=4096;length/=16){
        for(;;){int64_t memory=gultall_allocate(0,length,3);if(memory==-12)break;if(memory<0)gultall_exit_status(127);}
    }
    *(volatile uint64_t*)((uint64_t)page+(1ULL<<39))=1;gultall_exit_status(127);
}
#if !defined(INIT_PROBE_EXIT) && !defined(INIT_PROBE_CRASH) && !defined(INIT_PROBE_LAST_THREAD) && !defined(INIT_PROBE_OOM)
static void number(uint64_t n){char b[21];unsigned at=20;b[20]=0;do{b[--at]='0'+n%10;n/=10;}while(n);say(b+at);}
static uint64_t decimal(const char *p){uint64_t n=0;if(!*p)gultall_exit_status(127);while(*p){if(*p<'0'||*p>'9'||n>(UINT64_MAX-(*p-'0'))/10)gultall_exit_status(127);n=n*10+(*p++-'0');}return n;}
static void sleep_ns(uint64_t ns){gultall_wait_result r;uint64_t now=gultall_monotonic_time();if(ns>UINT64_MAX-now)gultall_exit_status(127);gultall_wait_desc d={64,1,1,0,0,now+ns,PTR(&r),0};if(gultall_process_wait(PTR(&d))!=-110)gultall_exit_status(127);}
#endif
int payload_main(const gultall_startup *s){
#ifdef INIT_PROBE_EXIT
    (void)s;say("SERVICE_TEST init exiting zero\n");return 0;
#elif defined(INIT_PROBE_CRASH)
    (void)s;say("SERVICE_TEST init crashing\n");*(volatile uint64_t*)0=1;__builtin_unreachable();
#elif defined(INIT_PROBE_LAST_THREAD)
    (void)s;say("SERVICE_TEST init last thread zero\n");gultall_thread_exit(0);
#elif defined(INIT_PROBE_OOM)
    (void)s;say("SERVICE_TEST init demand OOM\n");demand_oom();
#else
    if(s->argc<3)return 127;
    const char **argv=(void*)s->argv;
    if(user_equal(argv[2],"grant_exit")){
        if(!gultall_expect_grants(s,1,5,1))return 127;
        say("SERVICE_TEST retained grant validated\n");
    }else if(user_equal(argv[2],"publish_check")){
        if(s->argc!=4)return 127;
        uint64_t rights=decimal(argv[3]);
        if(!gultall_expect_grants(s,1,GULTALL_DIRECTORY,rights))return 127;
        const gultall_startup_grant *grant=(void*)s->grants;
        gultall_endpoint_desc desc={sizeof(desc),1,0,1,1};
        int64_t endpoint=gultall_endpoint_create(PTR(&desc));
        if(endpoint<0)return 127;
        const char *name=argv[1];
        gultall_publish_desc publication={sizeof(publication),1,0,grant->handle,
            PTR(name),user_strlen(name),endpoint,GULTALL_SEND};
        int64_t result=gultall_object_publish(PTR(&publication));
        if(rights&GULTALL_PUBLISH){
            if(result<0 || gultall_object_unlink(result)!=0)return 127;
            gultall_handle_close(result);
        }else if(result!=-13)return 127;
        gultall_handle_close(endpoint);
        if(gultall_service_terminate(1)!=-13)return 127;
        static const gultall_spawn_service_desc service={
            .base.base.base.base={
                .size=sizeof(gultall_spawn_service_desc),.version=6,
                .path=PTR("/tests/service_probe"),
                .path_bytes=sizeof("/tests/service_probe")-1,
            },
            .role=GULTALL_SERVICE_STORAGE_FIXTURE,
        };
        if(gultall_process_spawn(PTR(&service))!=-13)return 127;
        say("SERVICE_TEST production fixture provisioning denied\n");
        say("SERVICE_TEST native directory permissions validated ");
        say(name);say("\n");
        return 0;
    }else if(!gultall_expect_grants(s,0,0,0))return 127;
    say("SERVICE_TEST name=");say(argv[1]);say(" start_ns=");number(gultall_monotonic_time());say("\n");
#ifdef SERVICE_RACE_TEST
    if(user_equal(argv[2],"gate")){gultall_raw(0x151,0,0,0);return 9;}
#endif
    if(user_equal(argv[2],"arguments")){
        if(s->argc!=6 || !user_equal(argv[0],"service_probe") || !user_equal(argv[1],"unicode space") ||
           !user_equal(argv[3],"") || !user_equal(argv[4],"caf\xc3\xa9") || !user_equal(argv[5],"line with spaces"))return 127;
        say("SERVICE_TEST JSONC argument reader PASS\n");return 0;
    }
    if(user_equal(argv[2],"grant_exit"))return 0;
    if(user_equal(argv[2],"request_guard")){
        if(gultall_local_power_request(GULTALL_POWER_REBOOT)!=-13)return 127;
        say("SERVICE_TEST request auxiliary has no power authority\n");
        for(;;)sleep_ns(3600000000000ULL);
    }
    if(user_equal(argv[2],"oom")){
        // Exercise the child's OOM exit policy after init has funded a
        // completion wait. Exhausting its wait allocation tests a different
        // failure, which the supervisor treats as fatal.
        int64_t armed;
        do {
            armed=gultall_raw(0x151,9,0,0);
            if(!armed)sleep_ns(1000000);
        } while(!armed);
        if(armed!=1)gultall_exit_status(127);
        demand_oom();
    }
    if(user_equal(argv[2],"remove_self")){
        gultall_fs_path_desc d={40,1,0,PTR("/tests/service_probe"),20};if(gultall_fs_remove(PTR(&d))!=0)return 127;return 0;
    }
    if(user_equal(argv[2],"crash")){*(volatile uint64_t*)0=1;__builtin_unreachable();}
    if(user_equal(argv[2],"hold")){for(;;)sleep_ns(3600000000000ULL);}
    if(user_equal(argv[2],"delay")){if(s->argc!=5)return 127;uint64_t ms=decimal(argv[3]);if(ms>UINT64_MAX/1000000)return 127;sleep_ns(ms*1000000);return decimal(argv[4]);}
    if(user_equal(argv[2],"exit") && s->argc==4)return decimal(argv[3]);
    return 127;
#endif
}
