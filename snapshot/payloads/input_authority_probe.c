/* Opt-in native authority races. QMP supplies real key reports. Hooks only
 * bootstrap fixture capabilities and stop continuations at production windows. */
#include "user_memory.h"
#define PTR(p) ((uint64_t)(uintptr_t)(p))
static void check_at(bool v,unsigned line){if(!v){char b[40]="INPUT FAIL ";unsigned n=11;char d[12];unsigned k=0;do{d[k++]='0'+line%10;line/=10;}while(line);while(k)b[n++]=d[--k];b[n++]='\n';gultall_console_write(PTR(b),n);gultall_exit_status(91);}}
#define check(v) check_at((v),__LINE__)
static uint64_t length(const char *s){return user_strlen(s);}
static void say(const char *s){check(gultall_console_write(PTR(s),length(s))==(int64_t)length(s));}
static void send(uint64_t h,uint64_t v){gultall_message_desc d={48,1,0,h,PTR(&v),8};check(gultall_message_send(PTR(&d))==8);}
static void receive(uint64_t h,uint64_t v){uint64_t got=0;gultall_message_desc d={48,1,0,h,PTR(&got),8};check(gultall_message_receive(PTR(&d))==8&&got==v);}
static int64_t open_input(const char *path,uint64_t manager){gultall_fs_open_authorized_desc d={{56,2,0,PTR(path),length(path),1|8|32},manager};return gultall_fs_open(PTR(&d));}
static int64_t open_name(const char *path,uint64_t flags,uint64_t manager) {
    gultall_fs_open_authorized_desc d={{56,2,flags,PTR(path),length(path),GULTALL_FS_METADATA},manager};
    return gultall_fs_open(PTR(&d));
}
static uint64_t create_flags(uint64_t which) {
    return which>=21 ? GULTALL_FS_DIRECTORY : 0;
}
static const char *create_path(uint64_t which) {
    return create_flags(which) ? "/auth-create-dir" : "/auth-create-file";
}
static gultall_fs_metadata stat_name(uint64_t handle) {
    gultall_fs_metadata metadata;
    gultall_fs_metadata_desc stat={40,1,0,handle,PTR(&metadata)};
    check(gultall_fs_stat(PTR(&stat))==0);
    return metadata;
}
static void check_create_visibility(uint64_t which,bool committed) {
    int64_t handle=open_name(create_path(which),create_flags(which),0);
    if(!committed&&handle>0)say("AUTH create leaked a name before returning\n");
    if(committed){
        check(handle>0);
        check(stat_name(handle).kind==(create_flags(which)?GULTALL_FS_DIRECTORY_KIND:GULTALL_FS_FILE_KIND));
        check(gultall_handle_close(handle)==0);
    }else check(handle==-2);
}
static void create_child(uint64_t which,uint64_t manager,uint64_t reply) {
    bool committed=which%2==0;
    uint64_t flags=create_flags(which);
    check(gultall_raw(0x15e,21,committed?31:30,0)==0);
    send(reply,1);
    int64_t result=open_name(create_path(which),flags|GULTALL_FS_CREATE,manager);
    // Disarm the create checkpoint before the successful branch reopens the name.
    check(gultall_raw(0x15e,21,0,0)==0);
    if(committed){
        check(result>0);
        gultall_fs_metadata created=stat_name(result);
        int64_t reopened=open_name(create_path(which),flags,0);
        check(reopened>0&&stat_name(reopened).inode==created.inode);
        check(gultall_handle_close(reopened)==0&&gultall_handle_close(result)==0);
    }else check(result==-13);
    send(reply,2);
}
static void sync_seat(uint64_t h){gultall_seat_entry entries[8];gultall_seat_state s={.size=80,.version=1,.entries=PTR(entries),.entry_capacity=8};check(gultall_seat_sync(h,&s)==0&&s.entry_count>0);}
static void wait_child(uint64_t h){gultall_wait_result r; gultall_wait_desc d={64,1,0,PTR(&h),1,0,PTR(&r),0};check(gultall_process_wait(PTR(&d))==0&&r.kind==1&&r.status==0);check(gultall_handle_close(h)==0);}
static int64_t spawn_child(const char *mode,const char *path,uint64_t sub,uint64_t reply,uint64_t command,uint64_t manager){
    const char *binary="/tests/input_authority_probe";
    gultall_arg args[]={{PTR("input_authority_probe"),21},{PTR(mode),length(mode)},{PTR(path),length(path)}};
    bool delegate=user_equal(mode,"11")||user_equal(mode,"12")||user_equal(mode,"noop");
    gultall_attachment grants[]={{sub,delegate?28:20},{reply,1},{command,2}};
    gultall_spawn_console_desc d={{128,3,0,PTR(binary),length(binary),PTR(args),3,PTR(grants),3,0,0},0,0,0,manager,delegate?25:16};
    return gultall_process_spawn(PTR(&d));
}
struct revoke_work { uint64_t supervisor,done; int64_t result; };
static uint64_t revoke(struct revoke_work *w);
__attribute__((naked,used)) static void revoke_entry(void) {
    __asm__ volatile("call revoke\nmov %rax,%rdi\nmov $7,%eax\nsyscall\nud2");
}
__attribute__((used,noinline)) static uint64_t revoke(struct revoke_work *w) {
    w->result=gultall_console_session(16,w->supervisor,0,0);
    __atomic_store_n(&w->done,1,__ATOMIC_RELEASE);return 0;
}
int payload_main(const gultall_startup *s){
    const gultall_startup_grant *g=(void*)s->grants;uint64_t manager=0,subscription=0;
    for(uint64_t i=0;i<s->grant_count;i++){if(g[i].type==8)manager=g[i].handle;if(g[i].type==10)subscription=g[i].handle;}
    check(manager>0);
    bool pointer_run=s->argc>1&&user_equal(((const char**)s->argv)[1],"pointer");
    bool create_run=s->argc>1&&user_equal(((const char**)s->argv)[1],"create");
    if(s->argc>1&&!pointer_run&&!create_run){
        const char *mode=((const char**)s->argv)[1],*path=((const char**)s->argv)[2];
        if(user_equal(mode,"noop"))return 0;
        uint64_t which=0;for(const char *p=mode;*p;p++)which=which*10+*p-'0';
        if(which>=19){check(which<=22);create_child(which,manager,gultall_grant(s,1));return 0;}
        const uint64_t stages[]={1,2,3,13,12,4,5,6,7,30,31,32,33,40,41,40,41,0,0};
        uint64_t stage=stages[which],reply=gultall_grant(s,1),command=gultall_grant(s,2);
        int64_t raw=open_input(path,manager);check(raw>0);
        gultall_input_state raw_state={.size=144,.version=1};check(gultall_input_sync(raw,&raw_state)==0);
        sync_seat(subscription);
        if(which!=11&&which!=12){
            check(gultall_seat_create(manager,1)==-13);
            check(gultall_seat_subscribe(subscription,4)==-9);
            check(spawn_child("noop",path,subscription,reply,command,manager)==-13);
        }
        check(gultall_raw(0x15e,21,stage,0)==0);send(reply,1);
        int64_t result;
        if(which<=1){raw_state=(gultall_input_state){.size=144,.version=1};result=gultall_input_sync(raw,&raw_state);}
        else if(which<=4){gultall_seat_entry entries[8];gultall_seat_state snapshot={.size=80,.version=1,.entries=PTR(entries),.entry_capacity=8};result=gultall_seat_sync(subscription,&snapshot);}
        else if(which<=8){gultall_input_event events[2];gultall_fs_io_desc read={56,1,0,which<=6?subscription:(uint64_t)raw,PTR(events),80,0};result=gultall_fs_read(PTR(&read));}
        else if(which<=10)result=open_input(path,manager);
        else if(which<=12)result=spawn_child("noop",path,subscription,reply,command,manager);
        else if(which>=17){gultall_input_event event;gultall_fs_io_desc read={56,1,0,which==17?subscription:(uint64_t)raw,PTR(&event),40,0};result=gultall_fs_read(PTR(&read));}
        else result=gultall_input_set_leds(which<=14?(uint64_t)raw:subscription,3);
        bool after=stage==12||stage==5||stage==7||stage==31||stage==33||stage==41;
        if(stage==5||stage==7)check(result==40);
        else if(after)check(result>=0);
        else check(result==-13);
        // Tentatively copied bytes do not authorize a new operation.
        gultall_input_info info={.size=64,.version=1};check(gultall_input_get_info(raw,&info)==-13);
        check(open_input(path,manager)==-13&&gultall_input_set_leds(raw,0)==-13&&gultall_input_set_leds(subscription,0)==-13);
        if((which==10)&&result>0){check(gultall_input_get_info(result,&info)==-13);gultall_handle_close(result);}
        if(which==12&&result>0)wait_child(result);
        send(reply,2);return 0;
    }
    check(subscription>0);
    const char *path=pointer_run?"/dev/relmouse0":"/dev/keyboard0";
    int64_t raw=open_input(path,manager);
    if(raw==-2&&!pointer_run){path="/dev/keyboard-i8042";raw=open_input(path,manager);}check(raw>0);
    gultall_pointer_caps axes={.size=32,.version=1};
    if(pointer_run){
        gultall_input_caps caps={.size=144,.version=1};
        check(gultall_input_get_caps(raw,&caps)==0 && (caps.types&(1u<<GULTALL_EV_REL)));
        check(gultall_pointer_get_caps(raw,&axes)==0 && axes.source==caps.source && (axes.axes&3)==3);
        check(caps.keys[GULTALL_BTN_LEFT/8]&(1u<<(GULTALL_BTN_LEFT%8)));
        int64_t keyboard=open_input("/dev/keyboard0",manager);check(keyboard>0);
        gultall_pointer_caps absent={.size=32,.version=1};
        check(gultall_pointer_get_caps(keyboard,&absent)==-95);
        check(gultall_handle_close(keyboard)==0);
    }
    // Bootstrap a control for init's already populated seat, then use native
    // SUBSCRIBE and spawn to create every tested recipient domain/queue.
    int64_t seat=gultall_raw(0x15e,30,subscription,0);check(seat>0);
    int64_t sub=gultall_seat_subscribe(seat,28);check(sub>0);sync_seat(sub);
    gultall_endpoint_desc queue={40,1,0,8,8};int64_t reply=gultall_endpoint_create(PTR(&queue)),command=gultall_endpoint_create(PTR(&queue));check(reply>0&&command>0);
    int64_t led_supported=gultall_input_set_leds(raw,0);check(led_supported>=0);
    if(led_supported)check(gultall_raw(0x15e,26,0,0)==0);
    uint64_t observer_end=gultall_monotonic_time()+5000000000ULL;
    while(!gultall_raw(0x15e,12,0,0))check(gultall_monotonic_time()<observer_end);
    uint64_t frames=gultall_raw(0x15e,5,0,0),slots=gultall_raw(0x15e,6,0,0),live=gultall_raw(0x15e,8,0,0);
    for(unsigned i=0;i<(create_run?23:19);i++){
        char mode[3];if(i<10){mode[0]='0'+i;mode[1]=0;}else{mode[0]='0'+i/10;mode[1]='0'+i%10;mode[2]=0;}
        bool pending_led=led_supported&&(i==14||i==16);
        if(pending_led)check(gultall_raw(0x15e,27,0,0)==0);
        int64_t child=spawn_child(mode,path,sub,reply,command,manager);check(child>0);receive(reply,1);
        if(i>=5&&i<=8){say(pointer_run?"AUTH real pointer ready\n":"AUTH real key ready\n");}
        uint64_t end=gultall_monotonic_time()+5000000000ULL;
        int64_t supervisor=gultall_console_session(17,child,manager,0);check(supervisor>0);
        if(i==17||i==18){while(!gultall_raw(0x15e,25,supervisor,0))check(gultall_monotonic_time()<end);}
        else {while(!gultall_raw(0x15e,22,0,0))check(gultall_monotonic_time()<end);}
        if(pointer_run&&i<5){
            gultall_input_info before={.size=64,.version=1},after={.size=64,.version=1};
            check(gultall_input_get_info(raw,&before)==0);
            say("AUTH pointer snapshot held\n");
            do{check(gultall_monotonic_time()<end);check(gultall_input_get_info(raw,&after)==0);}
            while(after.sequence==before.sequence);
        }
        if(pending_led) {
            while(!gultall_raw(0x15e,28,0,0))check(gultall_monotonic_time()<end);
            struct revoke_work w={supervisor,0,0};gultall_thread_desc d={48,1,0,PTR(revoke_entry),PTR(&w),16384};
            int64_t thread=gultall_thread_create(PTR(&d));check(thread>0);
            while(gultall_raw(0x15e,34,supervisor,0)!=4)check(gultall_monotonic_time()<end);
            check(!__atomic_load_n(&w.done,__ATOMIC_ACQUIRE)); // revocation must drain accepted work
            check(gultall_raw(0x15e,29,0,0)==0&&gultall_thread_join(thread)==0&&w.result==0);
            check(gultall_handle_close(thread)==0);say("AUTH pending LED drain PASS\n");
        } else check(gultall_console_session(16,supervisor,0,0)==0);
        check(gultall_console_session(16,supervisor,0,0)==0);
        if(i>=19)check_create_visibility(i,i%2==0);
        int64_t led_count=0;
        if(i>=13&&i<=16){led_count=gultall_input_set_leds(raw,0);check(led_count>=0);if(led_count>0)check(gultall_raw(0x15e,26,0,0)==0);}
        check(gultall_raw(0x15e,23,0,0)==0);receive(reply,2);
        if(led_count>0)check(gultall_raw(0x15e,26,0,0)==0);wait_child(child);check(gultall_handle_close(supervisor)==0);
        gultall_input_info info={.size=64,.version=1};check(gultall_input_get_info(raw,&info)==0);
        if(i>=19){
            bool committed=i%2==0;
            uint64_t flags=create_flags(i);
            const char *name=create_path(i);
            check_create_visibility(i,committed);
            int64_t retry=open_name(name,flags|GULTALL_FS_CREATE,0);
            if(committed)check(retry==-17);
            else check(retry>0&&gultall_handle_close(retry)==0);
            gultall_fs_path_desc remove={40,1,flags?GULTALL_FS_REMOVE_DIRECTORY:0,PTR(name),length(name)};
            check(gultall_fs_remove(PTR(&remove))==0);
            check_create_visibility(i,false);
            say(flags?(committed?"AUTH directory create committed PASS\n":"AUTH directory create revoked PASS\n"):
                      (committed?"AUTH file create committed PASS\n":"AUTH file create revoked PASS\n"));
        }
        if(i==17||i==18)say("AUTH parked read PASS\n");
        say("AUTH window PASS\n");
    }
    uint64_t end=gultall_monotonic_time()+5000000000ULL;
    while((uint64_t)gultall_raw(0x15e,8,0,0)!=live||gultall_raw(0x15e,7,0,0))check(gultall_monotonic_time()<end);
    gultall_raw(0x15e,13,frames,slots);check((uint64_t)gultall_raw(0x15e,5,0,0)==frames&&(uint64_t)gultall_raw(0x15e,6,0,0)==slots);
    if(pointer_run){
        sync_seat(sub);
        gultall_input_info observed={.size=64,.version=1};
        check(gultall_input_get_info(raw,&observed)==0);
        uint64_t boundary=observed.sequence,deadline=gultall_monotonic_time()+5000000000ULL;
        say("POINTER overflow queue ready\n");
        do{check(gultall_monotonic_time()<deadline);check(gultall_input_get_info(raw,&observed)==0);}
        while(observed.sequence-boundary<40);
        gultall_input_event e[2];
        gultall_fs_io_desc d={56,1,0,sub,PTR(e),sizeof e,0};
        check(gultall_fs_read(PTR(&d))==-75);
        gultall_seat_state broken={.size=80,.version=1,.entries=1,.entry_capacity=8};
        check(gultall_seat_sync(sub,&broken)==-14);
        check(gultall_fs_read(PTR(&d))==-75);
        sync_seat(sub);
        say("POINTER overflow resynchronized\n");
        check(gultall_fs_read(PTR(&d))==sizeof e);
        check(e[0].source==axes.source && e[0].type==GULTALL_EV_REL && e[0].code==GULTALL_REL_X &&
              e[0].value==-57 && e[1].type==0 && e[1].sequence==e[0].sequence);
        say("POINTER caps, report overflow, SYNC fault and fresh motion PASS\n");
    }
    gultall_handle_close(command);gultall_handle_close(reply);gultall_handle_close(sub);gultall_handle_close(seat);gultall_handle_close(raw);
    say("INPUT authority PASS\n");return 0;
}
