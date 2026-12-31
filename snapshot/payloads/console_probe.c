/* Native M15e qualification: real independent processes coordinate through
 * ordinary byte IPC. No host-generated input records or kernel-only I/O path. */
#include "user_memory.h"
#define PTR(p) ((uint64_t)(uintptr_t)(p))
static void say(const char *s) { while(*s){uint64_t n=0;while(s[n]&&n<256)n++;int64_t r=gultall_console_write(PTR(s),n);if(r<=0)gultall_exit_status(90);s+=r;} }
static void verify(bool ok,unsigned line) { if(!ok){say("CONSOLE C FAIL line=");char digits[12];unsigned n=0;do{digits[n++]='0'+line%10;line/=10;}while(line);while(n){char c=digits[--n];gultall_console_write(PTR(&c),1);}say("\n");gultall_exit_status(91);} }
#define check(ok) verify((ok),__LINE__)
static uint64_t length(const char *s){uint64_t n=0;while(s[n])n++;return n;}
static bool equal(const char *a,const char *b){while(*a&&*a==*b){a++;b++;}return *a==*b;}
static void oom_progress(const char *phase,uint64_t bytes,uint64_t regions,uint64_t start) {
    char line[128];
    unsigned n=0;
    const char *labels[]={"VM pressure "," bytes="," regions="," elapsed_ns="};
    uint64_t values[]={bytes,regions,gultall_monotonic_time()-start};
    for(unsigned field=0;field<4;field++) {
        for(const char *p=labels[field];*p;p++)line[n++]=*p;
        if(field==0) {
            for(const char *p=phase;*p;p++)line[n++]=*p;
            continue;
        }
        char digits[20];
        unsigned count=0;
        uint64_t value=values[field-1];
        do { digits[count++]='0'+value%10;value/=10; } while(value);
        while(count)line[n++]=digits[--count];
    }
    line[n++]='\n';line[n]=0;
    say(line);
}
static int64_t message(uint64_t h,uint64_t *value,bool send){gultall_message_desc d={48,1,0,h,PTR(value),8};return send?gultall_message_send(PTR(&d)):gultall_message_receive(PTR(&d));}
static void send(uint64_t h,uint64_t v){check(message(h,&v,true)==8);}
static void receive(uint64_t h,uint64_t v){uint64_t got=0;check(message(h,&got,false)==8&&got==v);}
static int64_t launch(const char *role,uint64_t from,uint64_t to,bool foreground) {
    const char *path="/tests/console_probe";
    gultall_arg args[]={{PTR("console_probe"),13},{PTR(role),length(role)}};
    gultall_attachment grants[]={{from,2},{to,1}};
    if (!foreground) {
        gultall_spawn_environment_desc plain = {
            .size = sizeof plain, .version = 2, .path = PTR(path), .path_bytes = length(path),
            .arguments = PTR(args), .argument_count = 2, .grants = PTR(grants), .grant_count = 2,
        };
        return gultall_process_spawn(PTR(&plain));
    }
    int64_t source=gultall_console_default();check(source>0);
    gultall_spawn_console_desc d={{128,3,0,PTR(path),length(path),PTR(args),2,PTR(grants),2,0,0},source,63,UINT64_MAX,0,0};
    return gultall_process_spawn(PTR(&d));
}
static void wait_child(uint64_t handle){gultall_wait_result r={0};gultall_wait_desc d={64,1,0,PTR(&handle),1,0,PTR(&r),0};check(gultall_process_wait(PTR(&d))==0&&r.kind==1&&r.status==0);gultall_handle_close(handle);}
static int64_t input(uint64_t h){gultall_input_event e; gultall_fs_io_desc d={56,1,0,h,PTR(&e),sizeof e,0};return gultall_fs_read(PTR(&d));}
static void bypass(void){
    const char *paths[]={"/dev/keyboard0","/dev/keyboard-i8042"};bool denied=false;
    for(unsigned i=0;i<2;i++){gultall_fs_open_desc d={48,1,0,PTR(paths[i]),length(paths[i]),GULTALL_FS_READ};int64_t r=gultall_fs_open(PTR(&d));check(r==-13||r==-2);denied|=r==-13;}
    check(denied);
}
static void quiescent(uint64_t live) {
    uint64_t deadline=gultall_monotonic_time()+5000000000ULL;
    while((uint64_t)gultall_raw(0x15e,8,0,0)!=live||gultall_raw(0x15e,7,0,0))check(gultall_monotonic_time()<deadline);
}
static void offer_sweep(uint64_t controller,uint64_t endpoint) {
    uint64_t generation=gultall_raw(0x15e,15,endpoint,0);
    for(uint64_t budget=0;;budget++) {
        check(gultall_raw(0x15e,10,budget,0)==0);
        int64_t result=gultall_console_session(10,controller,endpoint,63);
        check(gultall_raw(0x15e,11,0,0)==0);
        if(result==0)break;
        check(result==-12&&gultall_console_session(5,endpoint,0,0)==1);
        check((uint64_t)gultall_raw(0x15e,15,endpoint,0)==generation&&gultall_raw(0x15e,14,controller,0)==0);
    }
    say("CONSOLE offer allocation sweep PASS\n");
}
/* Retire a sibling only after the leader holds its VM guard. The VM reaper
 * must then block on that shared guard; I/O recovery must use its own worker. */
__attribute__((naked)) static void retired_sibling(void) {
    __asm__ volatile("1: mov $0x15e,%eax\nmov $2,%edi\nsyscall\ntest %rax,%rax\njz 1b\nmov $7,%eax\nxor %edi,%edi\nsyscall\nud2");
}
/* Each executable member creates its successor before retiring. Main and
 * siblings exit concurrently while the unrelated VM reaper remains blocked. */
static uint64_t cascade_command,cascade_reply;
static uint64_t cascade(uint64_t remaining);
__attribute__((naked,used)) static void cascade_entry(void) {
    __asm__ volatile("call cascade\nmov %rax,%rdi\nmov $7,%eax\nsyscall\nud2");
}
__attribute__((used,noinline)) static uint64_t cascade(uint64_t remaining) {
    if(remaining) {
        gultall_thread_desc d={48,1,0,PTR(cascade_entry),remaining-1,4096};
        check(gultall_thread_create(PTR(&d))>0);
    } else {
        send(cascade_reply,77);receive(cascade_command,77);
    }
    return 0;
}
static void synchronize(uint64_t e) {
    gultall_seat_entry entries[8];gultall_seat_state s={.size=80,.version=1,.entries=PTR(entries),.entry_capacity=8};
    check(gultall_seat_sync(e,&s)==0&&s.entry_count>0);
}
static int64_t share(const char *role,uint64_t source,uint64_t from,uint64_t to) {
    const char *binary="/tests/console_probe";gultall_arg args[]={{PTR("console_probe"),13},{PTR(role),length(role)}};
    gultall_attachment grants[]={{from,2},{to,1},{source,7},{source,1}};
    gultall_spawn_console_desc d={{128,3,0,PTR(binary),length(binary),PTR(args),2,PTR(grants),4,0,0},0,0,4,0,0};
    return gultall_process_spawn(PTR(&d));
}
static void transitions(uint64_t e,uint64_t from,uint64_t to) {
    int64_t control=gultall_raw(0x15e,32,e,0);check(control>0);
    check(gultall_console_session(1,control,0,1)==-22); // extraneous ATTACH rights
    uint64_t identity=gultall_console_session(19,e,0,0);
    check(gultall_console_session(21,control,0,0)==0&&gultall_console_session(5,e,0,0)==2&&input(e)==-13);
    check(gultall_console_session(22,control,0,0)==0&&gultall_console_session(19,e,0,0)==(int64_t)identity&&input(e)==-75);
    check(gultall_raw(0x15e,24,1,0)==0);
    check(gultall_console_session(21,control,0,0)==-5&&gultall_console_session(18,e,0,0)==3&&gultall_console_session(5,e,0,0)==2);
    check(input(e)==-13&&gultall_input_set_leds(e,0)==-13);
    check(gultall_console_session(8,control,0,0)==-5); // retry cannot advertise readiness
    check(gultall_raw(0x15e,24,0,0)==0&&gultall_console_session(22,control,0,0)==0&&input(e)==-75);
    int64_t delegated=gultall_raw(0x15e,31,e,0);check(delegated>0);
    const char *roles[]={"stale4","stale5","stale3","stale13","stale12"};
    for(unsigned i=0;i<5;i++) {
        // Establish a fresh test stream before injecting the controlled key.
        check(gultall_console_session(8,control,0,0)==0);
        synchronize(e);
        // A separate process owns the tentative user copy's VM guard. This
        // keeps the controller free to execute an actual foreground spawn.
        int64_t reader=share(roles[i],delegated,from,to);check(reader>0);receive(to,91);
        uint64_t end=gultall_monotonic_time()+5000000000ULL;
        while(!gultall_raw(0x15e,22,0,0))check(gultall_monotonic_time()<end);
        int64_t child=launch("next-reader",from,to,true);check(child>0);receive(to,11);
        while(!gultall_raw(0x15e,19,0,0))check(gultall_monotonic_time()<end);
        int64_t c=gultall_console_session(6,child,0,0);check(c>0);
        check(gultall_raw(0x15e,23,0,0)==0);receive(to,92);wait_child(reader);
        // The stale commit has returned. Only the new owner may consume this
        // fresh real key report; the parent must still be suspended.
        check(input(e)==-13);say("CONSOLE next key ready\n");
        check(gultall_raw(0x15e,20,0,0)==0);receive(to,12);wait_child(child);gultall_handle_close(c);
        check(input(e)==-75); // even a stale successful SYNC cannot synchronize it
    }
    int64_t isolated=share("private-session",delegated,from,to);check(isolated>0);wait_child(isolated);
    gultall_handle_close(delegated);gultall_handle_close(control);
    say("CONSOLE transitions and stale commits PASS\n");
}
int payload_main(const gultall_startup *s){
    const char *role=s->argc>1?((const char**)s->argv)[1]:"parent";
    if(equal(role,"legacy")) {
        uint64_t reply=gultall_grant(s,1);
        uint64_t ok=gultall_console_write(PTR("forbidden"),9)==-13&&gultall_console_control(1)==-13&&gultall_console_default()==-13;
        gultall_message_desc d={48,1,0,reply,PTR(&ok),8};if(gultall_message_send(PTR(&d))!=8)return 92;return ok?0:93;
    }
    if(equal(role,"private-session")) {
        uint64_t e=gultall_grant(s,2);
        int64_t c=gultall_raw(0x15e,33,e,0);check(c>0);
        int64_t root=gultall_console_session(2,c,0,127);check(root>0);
        check(gultall_raw(0x15e,24,1,0)==0);
        check(gultall_console_session(4,root,0,0)==-5&&gultall_console_session(5,root,0,0)==3&&gultall_console_session(18,root,0,0)==3);
        uint64_t generation=gultall_raw(0x15e,15,root,0);
        check(gultall_console_session(4,root,0,0)==0&&(uint64_t)gultall_raw(0x15e,15,root,0)==generation&&gultall_console_session(18,root,0,0)==3);
        check(gultall_console_session(8,c,0,0)==-5&&input(root)==-13);
        check(gultall_raw(0x15e,24,0,0)==0&&gultall_console_session(8,c,0,0)==0&&gultall_console_session(5,root,0,0)==3);
        int64_t next=gultall_console_session(2,c,0,127);check(next>0);
        check(gultall_console_session(9,c,0,0)==0&&gultall_console_session(18,next,0,0)==4&&gultall_console_session(5,next,0,0)==4);
        char byte='x';gultall_fs_io_desc write={56,1,0,next,PTR(&byte),1,0};
        check(gultall_fs_write(PTR(&write))==-13&&input(next)==-13&&gultall_console_session(8,c,0,0)==-13);
        gultall_handle_close(next);gultall_handle_close(root);gultall_handle_close(c);return 0;
    }
    if(role[0]=='s'&&role[1]=='t'&&role[2]=='a'&&role[3]=='l'&&role[4]=='e') {
        uint64_t e=gultall_grant(s,2),stage=0;for(const char *p=role+5;*p;p++)stage=stage*10+*p-'0';
        check(gultall_raw(0x15e,21,stage,0)==0);send(gultall_grant(s,1),91);
        int64_t result;
        if(stage==4||stage==5){say("CONSOLE real key ready\n");gultall_input_event events[2];gultall_fs_io_desc d={56,1,0,e,PTR(events),80,0};result=gultall_fs_read(PTR(&d));}
        else {gultall_seat_entry entries[8];gultall_seat_state d={.size=80,.version=1,.entries=PTR(entries),.entry_capacity=8};result=gultall_seat_sync(e,&d);}
        check(result==(stage==5?40:stage==12?0:-13));
        check(input(e)==-13);send(gultall_grant(s,1),92);return 0;
    }
    if(equal(role,"shared")) {
        uint64_t e=gultall_grant(s,2);synchronize(e);send(gultall_grant(s,1),81);receive(gultall_grant(s,0),81);
        check(input(e)==-13);gultall_seat_state snap={.size=80,.version=1};check(gultall_seat_sync(e,&snap)==-13);
        char text[]="CONSOLE shared retained write\n";gultall_fs_io_desc d={56,1,0,e,PTR(text),sizeof(text)-1,0};check(gultall_fs_write(PTR(&d))==sizeof(text)-1);
        send(gultall_grant(s,1),82);return 0;
    }
    uint64_t e=gultall_console_input(s);check(e>0);bypass();
    if(equal(role,"sole-exit")){send(gultall_grant(s,1),77);gultall_raw(7,0,0,0);__builtin_unreachable();}
    if(equal(role,"thread-exit")){cascade_command=gultall_grant(s,0);cascade_reply=gultall_grant(s,1);cascade(16);gultall_raw(7,0,0,0);__builtin_unreachable();}
    if(equal(role,"empty"))return 0;
    if(equal(role,"next-reader")) {
        check(gultall_console_isolate_input(e)==0);
        synchronize(e);send(gultall_grant(s,1),11);check(gultall_raw(0x15e,18,0,0)==0);
        gultall_input_event events[2];gultall_fs_io_desc d={56,1,0,e,PTR(events),80,0};
        int64_t n=gultall_fs_read(PTR(&d));check(n>=40&&n%40==0&&events[0].code==30&&events[0].type==1);
        send(gultall_grant(s,1),12);return 0;
    }
    if(equal(role,"pressure")) {
        send(gultall_grant(s,1),11);check(gultall_raw(0x15e,18,0,0)==0);
        check(input(e)==-13);send(gultall_grant(s,1),12);return 0;
    }
    if(equal(role,"crash")){say("\x1b[31;1m\x1b[?25l\x1b[");__asm__ volatile("ud2");return 1;}
    if(equal(role,"offer-survivor")) {
        check(gultall_console_session(4,e,0,0)==0);send(gultall_grant(s,1),1);receive(gultall_grant(s,0),6);
        check(gultall_console_session(11,e,0,0)==-11&&input(e)==-13);send(gultall_grant(s,2),42);return 0;
    }
    if(equal(role,"vm-hold")){
        gultall_endpoint_desc private_queue={40,1,0,2,8};int64_t ready=gultall_endpoint_create(PTR(&private_queue));check(ready>0);
        const char *path="/tests/console_probe",*mode="offer-survivor";
        gultall_arg args[]={{PTR("console_probe"),13},{PTR(mode),length(mode)}};
        gultall_attachment grants[]={{gultall_grant(s,0),2},{ready,1},{gultall_grant(s,1),1}};
        gultall_spawn_console_desc launch={{128,3,0,PTR(path),length(path),PTR(args),2,PTR(grants),3,0,0},e,63,UINT64_MAX,0,0};
        int64_t child=gultall_process_spawn(PTR(&launch));check(child>0);receive(ready,1);
        int64_t controller=gultall_console_session(6,child,0,0);check(controller>0&&gultall_console_session(10,controller,e,63)==0);
        gultall_thread_desc sibling={48,1,0,PTR(retired_sibling),0,4096};check(gultall_thread_create(PTR(&sibling))>0);
        check(gultall_raw(0x15e,1,0,0)==0);return 94;
    }
    if(equal(role,"survivor")) {
        uint64_t command=gultall_grant(s,0),reply=gultall_grant(s,1);send(reply,6);receive(command,1);
        check(gultall_console_session(5,e,0,0)==4&&input(e)==-13);say("CONSOLE surviving descendant write\n");send(reply,8);return 0;
    }
    if(equal(role,"middle")||equal(role,"middle-release")) {
        uint64_t command=gultall_grant(s,0),reply=gultall_grant(s,1);
        int64_t child=launch("survivor",command,reply,true);check(child>0);
        if(equal(role,"middle-release"))check(gultall_console_session(4,e,0,0)==0);
        return 0;
    }
    if(equal(role,"blocking")) {
        uint64_t reply=gultall_grant(s,1);
        user_buffer inventory={0};gultall_seat_state snapshot={80,1,0,0,0,0,0,0,0,0};int64_t r;
        do {snapshot.entries=PTR(inventory.data);snapshot.entry_capacity=inventory.capacity/128;r=gultall_seat_sync(e,&snapshot);if(r==-34)check(user_grow(&inventory,snapshot.entry_count*128));}while(r==-34||r==-11);
        check(r==0);send(reply,9);check(input(e)==-13);say("CONSOLE reclaimed reader write\n");send(reply,10);user_free(&inventory);return 0;
    }
    if(equal(role,"regrant")) {
        uint64_t command=gultall_grant(s,0),reply=gultall_grant(s,1);
        check(gultall_console_session(5,e,0,0)==1);
        check(gultall_console_session(4,e,0,0)==0&&gultall_console_session(4,e,0,0)==0);
        check(input(e)==-13);say("CONSOLE background write\n");send(reply,1);
        receive(command,1);check(gultall_console_session(11,e,0,0)==-11);send(reply,2);
        receive(command,2);int64_t fresh=gultall_console_session(11,e,0,0);check(fresh>0&&(uint64_t)fresh!=e);
        check(gultall_console_session(5,e,0,0)==3&&input(e)==-13&&input(fresh)==-75);
        check(gultall_console_session(3,fresh,0,0)==0);send(reply,3);receive(command,3);
        check(gultall_console_session(4,fresh,0,0)==0);check(input(fresh)==-13);send(reply,4);receive(command,4);
        int64_t third=gultall_console_session(11,fresh,0,0);check(third>0&&third!=fresh);
        check(gultall_console_session(4,third,0,0)==0);send(reply,5);receive(command,5);return 0;
    }
    check(gultall_console_session(5,e,0,0)==1&&gultall_console_session(19,e,0,0)>0);
    gultall_endpoint_desc channel={40,1,0,8,8};int64_t from=gultall_endpoint_create(PTR(&channel)),to=gultall_endpoint_create(PTR(&channel));check(from>0&&to>0);
    uint64_t observer_deadline=gultall_monotonic_time()+5000000000ULL;
    while(!gultall_raw(0x15e,12,0,0))check(gultall_monotonic_time()<observer_deadline);
    uint64_t baseline_frames=gultall_raw(0x15e,5,0,0),baseline_slots=gultall_raw(0x15e,6,0,0),baseline_live=gultall_raw(0x15e,8,0,0);
    if(!equal(role,"oom")) {
        transitions(e,from,to);
        // Bootstrap DELEGATE for this opt-in fixture; successful sharing itself
        // is native spawn and does not duplicate or retarget its lease queue.
        int64_t shared_source=gultall_raw(0x15e,31,e,0);check(shared_source>0);synchronize(e);
        int64_t reader=share("shared",shared_source,from,to);check(reader>0);receive(to,81);
        int64_t borrower=launch("pressure",from,to,true);check(borrower>0);receive(to,11);
        uint64_t end=gultall_monotonic_time()+5000000000ULL;while(!gultall_raw(0x15e,19,0,0))check(gultall_monotonic_time()<end);
        send(from,81);receive(to,82);wait_child(reader);
        int64_t c=gultall_console_session(6,borrower,0,0);check(c>0&&gultall_console_session(7,c,e,0)==0);
        check(gultall_raw(0x15e,20,0,0)==0);receive(to,12);wait_child(borrower);gultall_handle_close(c);gultall_handle_close(shared_source);
        say("CONSOLE delegated READ withdrawal PASS\n");
        quiescent(baseline_live);
    }
    if(equal(role,"oom")) {
        uint64_t head=0,allocated=0,regions=0;
        uint64_t start=gultall_monotonic_time();
        const uint64_t report_interval=1024ULL*1024*1024;
        uint64_t reported=0;
        for(uint64_t bytes=1024*1024;bytes>=4096;bytes/=2) {
            for(;;) {
                int64_t p=gultall_allocate(0,bytes,3);
                if(p<0){check(p==-12);break;}
                uint64_t *node=(void*)(uintptr_t)p;
                node[0]=head;node[1]=bytes;head=p;
                allocated+=bytes;regions++;
                if(allocated-reported>=report_interval) {
                    oom_progress("allocate",allocated,regions,start);
                    reported=allocated;
                }
            }
        }
        oom_progress("allocated",allocated,regions,start);
        check(launch("legacy",from,to,false)==-12);check(gultall_console_session(5,e,0,0)==1);
        start=gultall_monotonic_time();
        uint64_t released=0,removed=0;
        reported=0;
        while(head) {
            uint64_t *node=(void*)(uintptr_t)head;
            uint64_t next=node[0],bytes=node[1];
            check(gultall_release(head,bytes)==0);
            head=next;released+=bytes;removed++;
            if(released-reported>=report_interval) {
                oom_progress("release",released,removed,start);
                reported=released;
            }
        }
        check(released==allocated&&removed==regions);
        oom_progress("released",released,removed,start);
        say("CONSOLE allocation rollback PASS\n");
    } else {
        uint64_t generation=gultall_raw(0x15e,15,e,0),sites=0;
        for(;;sites++) {
            check(gultall_raw(0x15e,10,sites,0)==0);
            int64_t child=launch("empty",from,to,true);
            check(gultall_raw(0x15e,11,0,0)==0);
            if(child>0){int64_t controller=gultall_console_session(6,child,0,0);check(controller>0);wait_child(child);gultall_handle_close(controller);break;}
            check(child==-12&&gultall_console_session(5,e,0,0)==1&&(uint64_t)gultall_raw(0x15e,15,e,0)==generation);
            quiescent(baseline_live);
            check((uint64_t)gultall_raw(0x15e,5,0,0)==baseline_frames&&(uint64_t)gultall_raw(0x15e,6,0,0)==baseline_slots);
        }
        check(sites>0);say("CONSOLE launch allocation sweep PASS\n");
        int64_t child=launch("regrant",from,to,true);check(child>0);receive(to,1);
        int64_t c=gultall_console_session(6,child,0,0);check(c>0&&gultall_console_session(5,e,0,0)==1);
        check(gultall_console_session(7,c,e,1)==-22);
        check(gultall_console_session(7,c,e,0)==0);
        offer_sweep(c,e);check(gultall_console_session(10,c,e,63)==-16);
        check(gultall_console_session(13,c,0,0)==0);send(from,1);receive(to,2);
        check(gultall_console_session(10,c,e,63)==0);send(from,2);receive(to,3);
        check(gultall_console_session(5,e,0,0)==2&&input(e)==-13);say("CONSOLE suspended write\n");
        check(gultall_console_session(7,c,e,0)==0&&gultall_console_session(5,e,0,0)==2);
        int64_t replacement=gultall_console_session(12,c,0,0);check(replacement>0&&replacement!=c);
        check(gultall_handle_close(c)==0);send(from,3);receive(to,4);
        check(gultall_console_session(10,replacement,e,63)==0);send(from,4);receive(to,5);
        int64_t third=gultall_console_session(12,replacement,0,0);check(third>0&&third!=replacement);
        check(gultall_console_session(10,replacement,e,63)==0&&gultall_raw(0x15e,14,replacement,0)==1);
        send(from,5);wait_child(child);check(gultall_raw(0x15e,14,replacement,0)==0);
        check(gultall_console_session(10,replacement,e,63)==-13);
        check(gultall_handle_close(replacement)==0&&gultall_handle_close(third)==0);
        check(gultall_console_session(5,e,0,0)==1&&input(e)==-75);
    }
    if(!equal(role,"oom")) {
        int64_t child=launch("pressure",from,to,true);check(child>0);receive(to,11);
        uint64_t deadline=gultall_monotonic_time()+5000000000ULL;
        while(!gultall_raw(0x15e,19,0,0))check(gultall_monotonic_time()<deadline);
        int64_t controller=gultall_console_session(6,child,0,0);check(controller>0);
        check(gultall_raw(0x15e,16,0,0)==0&&gultall_raw(0x15e,5,0,0)==0);
        check(gultall_console_session(7,controller,e,0)==0&&gultall_console_session(5,e,0,0)==1);
        check(gultall_raw(0x15e,5,0,0)==0&&gultall_raw(0x15e,17,0,0)==0);
        check(gultall_raw(0x15e,20,0,0)==0);receive(to,12);wait_child(child);gultall_handle_close(controller);
        say("CONSOLE zero-free-frame reclaim PASS\n");
    }
    if(!equal(role,"oom")) {
        const char *nested[]={"middle","middle-release"};
        for(unsigned i=0;i<2;i++){
            int64_t child=launch(nested[i],from,to,true);check(child>0);receive(to,6);int64_t controller=gultall_console_session(6,child,0,0);check(controller>0);wait_child(child);
            check(gultall_console_session(5,e,0,0)==1);send(from,1);receive(to,8);
            gultall_handle_close(controller);
        }
        int64_t child=launch("blocking",from,to,true);check(child>0);receive(to,9);
        int64_t controller=gultall_console_session(6,child,0,0);check(controller>0);
        check(gultall_console_session(7,controller,e,0)==0);receive(to,10);wait_child(child);gultall_handle_close(controller);
    }
    if(!equal(role,"oom")) {
        int64_t victim=launch("vm-hold",from,to,true);check(victim>0);
        uint64_t deadline=gultall_monotonic_time()+5000000000ULL;
        while(!gultall_raw(0x15e,2,0,0))check(gultall_monotonic_time()<deadline);
        while(gultall_raw(0x15e,9,0,0)<=0)check(gultall_monotonic_time()<deadline);
        int64_t controller=gultall_console_session(6,victim,0,0);check(controller>0);
        check(gultall_raw(0x15e,3,0,0)==0);
        while(gultall_console_session(5,e,0,0)!=1)check(gultall_monotonic_time()<deadline);
        gultall_wait_result result;uint64_t handle=victim;
        gultall_wait_desc waiting={64,1,1,PTR(&handle),1,0,PTR(&result),0};
        check(gultall_process_wait(PTR(&waiting))==-110);
        send(from,6);receive(to,42); // pending offer cancelled before lender VM can be reclaimed
        const char *exit_roles[]={"sole-exit","thread-exit"};uint64_t exited[2],exit_controllers[2];
        for(unsigned i=0;i<2;i++) {
            int64_t child=launch(exit_roles[i],from,to,true);check(child>0);exited[i]=child;receive(to,77);
            exit_controllers[i]=gultall_console_session(6,child,0,0);check(exit_controllers[i]>0);
            if(i==1){check(gultall_console_session(5,e,0,0)==2);send(from,77);} // last sibling still executable
            uint64_t exit_deadline=gultall_monotonic_time()+1000000000ULL;
            while(gultall_console_session(5,e,0,0)!=1&&gultall_monotonic_time()<exit_deadline){}
            check(gultall_console_session(5,e,0,0)==1);
            uint64_t h=child;gultall_wait_result r;gultall_wait_desc no_completion={64,1,1,PTR(&h),1,0,PTR(&r),0};
            check(gultall_process_wait(PTR(&no_completion))==-110);
        }
        say("CONSOLE sole and concurrent last-thread recovery before VM reaper PASS\n");
        check(gultall_raw(0x15e,4,0,0)==0);
        for(unsigned i=0;i<2;i++){wait_child(exited[i]);gultall_handle_close(exit_controllers[i]);}
        check(gultall_console_session(5,e,0,0)==1);
        waiting.flags=0;
        check(gultall_process_wait(PTR(&waiting))==0&&result.kind==4);
        gultall_handle_close(victim);gultall_handle_close(controller);
        say("CONSOLE recovery before VM quiescence PASS\n");
    }
    int64_t legacy=launch("legacy",from,to,false);check(legacy>0);receive(to,1);wait_child(legacy);
    // DELEGATE is required even for a grant with no rights.
    gultall_arg arg={PTR("true"),4};gultall_attachment forbidden={e,0};const char *path="/bin/true";
    gultall_spawn_console_desc d={{128,3,0,PTR(path),9,PTR(&arg),1,PTR(&forbidden),1,0,0},0,0,0,0,0};
    check(gultall_process_spawn(PTR(&d))==-13);
    uint64_t deadline=gultall_monotonic_time()+5000000000ULL;
    while((uint64_t)gultall_raw(0x15e,8,0,0)!=baseline_live||gultall_raw(0x15e,7,0,0))check(gultall_monotonic_time()<deadline);
    gultall_raw(0x15e,13,baseline_frames,baseline_slots);
    check((uint64_t)gultall_raw(0x15e,5,0,0)==baseline_frames&&(uint64_t)gultall_raw(0x15e,6,0,0)==baseline_slots);
    say("CONSOLE exact frame/slot recovery PASS\n");
    gultall_handle_close(from);gultall_handle_close(to);say("CONSOLE C PASS\n");return 0;
}
