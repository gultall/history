#include "support.h"
#define PTR(p) ((uint64_t)(p))
#undef check
#define check(v) do{if(!(v)){gultall_raw(0x1ff,__LINE__,0,0);__builtin_trap();}}while(0)
void *memcpy(void*d,const void*s,__SIZE_TYPE__ n){unsigned char*a=d;const unsigned char*b=s;while(n--)*a++=*b++;return d;}
void *memset(void*d,int v,__SIZE_TYPE__ n){unsigned char*a=d;while(n--)*a++=v;return d;}
#define SAY(s) check(gultall_console_write(PTR(s),sizeof(s)-1)==sizeof(s)-1)
static uint64_t raw_manager;

static uint64_t open_key(const char *path, uint64_t rights) {
    uint64_t length = 0;
    while (path[length]) length++;
    gultall_fs_open_authorized_desc open = {{56, 2, 0, PTR(path), length, rights}, raw_manager};
    int64_t handle = gultall_fs_open(PTR(&open));
    check(handle > 0);
    return handle;
}
static void post(uint64_t h,uint64_t count,uint16_t code,uint16_t value){gultall_raw(0x152,1,h,(count<<32)|((uint64_t)value<<16)|code);}
static int64_t read_one(uint64_t h,gultall_input_event *e){gultall_fs_io_desc d={56,1,0,h,PTR(e),40,0};return gultall_fs_read(PTR(&d));}
static gultall_seat_state sync_seat(uint64_t h,gultall_seat_entry *e,uint64_t n){gultall_seat_state s={.size=80,.version=1,.entries=PTR(e),.entry_capacity=n};int64_t r;do{r=gultall_seat_sync(h,&s);}while(r==-11);check(r==0);return s;}
static void report(uint64_t h,uint64_t source,uint32_t mods){gultall_input_event e;check(read_one(h,&e)==40 && e.type==1 && e.source==source && e.modifiers==mods);uint64_t seq=e.sequence;check(read_one(h,&e)==40 && !e.type && e.sequence==seq && e.modifiers==mods);}
THREAD_ENTRY(blocking_reader){gultall_input_event e;check(read_one(argument,&e)==40);return e.source;}
struct sync_work{uint64_t armed,h,stage;int64_t result;gultall_seat_entry entries[2];gultall_seat_state state;};
THREAD_ENTRY(sync_thread){struct sync_work*w=(void*)argument;w->state=(gultall_seat_state){.size=80,.version=1,.entries=PTR(w->entries),.entry_capacity=2};gultall_raw(0x14e,8,w->stage?w->stage:3,0);__atomic_store_n(&w->armed,1,__ATOMIC_RELEASE);w->result=gultall_seat_sync(w->h,&w->state);return 0;}
struct read_work{uint64_t armed,h,stage;int64_t result;gultall_input_event events[2];};
THREAD_ENTRY(read_thread){struct read_work*w=(void*)argument;gultall_raw(0x14e,8,w->stage,0);__atomic_store_n(&w->armed,1,__ATOMIC_RELEASE);gultall_fs_io_desc d={56,1,0,w->h,PTR(w->events),80,0};w->result=gultall_fs_read(PTR(&d));return 0;}
static int64_t spawn_child(uint64_t h,uint64_t rights){gultall_attachment g={h,rights};gultall_arg a[]={{PTR("seat_probe"),10},{PTR("1"),1}};gultall_spawn_environment_desc d={88,2,0,PTR("/tests/seat_probe"),17,PTR(a),2,PTR(&g),1,0,0};return gultall_process_spawn(PTR(&d));}
static void physical_input_recovery(uint64_t manager) {
    static const char path[] = "/dev/relmouse-recovery-test";
    static const char peer_path[] = "/dev/keyboard0";
    const unsigned slot = GULTALL_BTN_LEFT / 8, mask = 1 << (GULTALL_BTN_LEFT % 8);
    check(gultall_raw(0x152,29,0,0)==0);
    gultall_fs_open_authorized_desc open = {{56,2,0,PTR(path),sizeof(path)-1,41},manager};
    gultall_fs_open_authorized_desc open_peer =
        {{56,2,0,PTR(peer_path),sizeof(peer_path)-1,41},manager};
    int64_t raw = gultall_fs_open(PTR(&open)), peer = gultall_fs_open(PTR(&open_peer));
    check(raw>0 && peer>0);
    int64_t owner = gultall_seat_create(manager,11);
    check(owner>0 && gultall_seat_bind(owner,raw)==0 && gultall_seat_bind(owner,peer)==0);
    int64_t reader = gultall_seat_subscribe(owner,4);
    check(reader>0);
    gultall_seat_entry entries[2];
    gultall_input_state state = {.size=144,.version=1};
    post(raw,2,GULTALL_BTN_LEFT,1);
    check(gultall_input_sync(raw,&state)==0 && (state.keys[slot]&mask));
    uint64_t source = state.source;
    check(sync_seat(reader,entries,2).entry_count==2);
    unsigned pointer = entries[0].source==source ? 0 : 1;
    check(entries[pointer].source==source && (entries[pointer].keys[slot]&mask));
    check(entries[pointer].flags==(GULTALL_SEAT_SOURCE_OBSERVED|GULTALL_SEAT_SOURCE_POINTER|
                                   GULTALL_SEAT_SOURCE_TOUCHPAD));
    check(!(entries[1-pointer].flags&GULTALL_SEAT_SOURCE_TOUCHPAD));

    check(gultall_raw(0x152,30,0,0)==0);
    gultall_input_event event;
    check(read_one(raw,&event)==-75 && read_one(reader,&event)==-75);
    check(gultall_input_sync(raw,&state)==0 && !(state.keys[slot]&mask));
    check(sync_seat(reader,entries,2).entry_count==2);
    check(entries[pointer].source==source && !(entries[pointer].keys[slot]&mask));
    post(raw,2,GULTALL_BTN_LEFT,1);
    report(raw,source,0);
    report(reader,source,0);

    check(gultall_raw(0x152,31,0,0)==0);
    check(read_one(raw,&event)==-19);
    check(gultall_fs_open(PTR(&open))==-2);
    check(sync_seat(reader,entries,2).entry_count==1 && entries[0].source!=source);
    post(peer,2,30,1);
    report(reader,entries[0].source,0);
    post(peer,2,30,0);
    check(gultall_handle_close(reader)==0 && gultall_handle_close(owner)==0);
    check(gultall_handle_close(raw)==0 && gultall_handle_close(peer)==0);
    SAY("M20 pointer loss, raw and seat sync, and allocation-denied unregister PASS\n");
}
#include "seat_races.h"
int payload_main(const gultall_startup *startup){
    uint64_t manager=gultall_grant(startup,0);
    if (gultall_argument(startup)==7) {
        check(gultall_expect_grants(startup,1,8,25));
        physical_input_recovery(manager);
        gultall_raw(0x152,0,0,0);
        return 0;
    }
    if(gultall_argument(startup)==6){
        check(gultall_expect_grants(startup,1,10,20));
        check(gultall_input_set_leds(manager,3)==0); // empty seat, valid explicit grant
        check(gultall_input_set_leds(manager,4)==-22);
        check(spawn_variant(manager,16,"6")==-13); // no DELEGATE on child
        return 0;
    }
    if(gultall_argument(startup)>=100){
        gultall_seat_entry entries[2];sync_seat(manager,entries,2);
        for(uint64_t i=1;i<gultall_argument(startup)-100;i++)spawn(blocking_reader_entry,manager);
        gultall_input_event e;read_one(manager,&e);check(0);return 1;
    }
    if (gultall_argument(startup) == 4) {
        check(gultall_expect_grants(startup, 1, GULTALL_INPUT_MANAGER, 1));
        check(gultall_seat_create(manager, 11) == -13);
        int64_t control = gultall_seat_create(manager, 3);
        check(control > 0);
        check(spawn_variant(manager, 0, "4") == -13);
        check(spawn_variant(manager, 1, "4") == -13);
        check(gultall_handle_close(control) == 0);
        return 0;
    }
    if (gultall_argument(startup) == 5) {
        check(gultall_expect_grants(startup, 1, 9, 2));
        check(gultall_seat_bind(manager, 0) == -13);
        check(gultall_seat_subscribe(manager, 12) == -13);
        int64_t subscription = gultall_seat_subscribe(manager, 4);
        check(subscription > 0);
        check(spawn_variant(manager, 0, "5") == -13);
        check(spawn_variant(manager, 2, "5") == -13);
        gultall_handle_close(subscription);
        return 0;
    }
    if (gultall_argument(startup) == 2 || gultall_argument(startup) == 3) {
        check(gultall_expect_grants(startup, 1, 10, 4));
        if (gultall_argument(startup) == 2) {
            gultall_raw(0x152, 18, 0, 0);
            gultall_input_event e;
            check(read_one(manager, &e) == -75);
            gultall_seat_entry entries[2];
            check(sync_seat(manager, entries, 2).entry_count == 1);
            check(gultall_raw(0x152, 2, manager, 0) == 0);
        }
        return 0;
    }
    if(gultall_argument(startup)==1){
        check(gultall_expect_grants(startup,1,10,4));
        check(gultall_seat_subscribe(manager,4)==-9);check(gultall_seat_bind(manager,manager)==-9);
        check(spawn_child(manager,0)==-13);check(spawn_child(manager,4)==-13);
        gultall_input_event e;check(read_one(manager,&e)==40 && e.type==1);check(read_one(manager,&e)==40 && !e.type);
        return 0;
    }
    check(gultall_startup_valid(startup) && startup->grant_count == 2);
    const gultall_startup_grant *grants = (const void *)startup->grants;
    check(manager > 0 && grants[0].type == GULTALL_INPUT_MANAGER && grants[0].rights == 9);
    check(grants[1].handle > 0 && grants[1].type == GULTALL_INPUT_MANAGER &&
          grants[1].rights == (9 | GULTALL_INPUT_RAW));
    raw_manager = grants[1].handle;
    uint64_t race_thread = spawn(run_seat_races_entry, manager);
    check(gultall_thread_join(race_thread) == 0);
    check(gultall_handle_close(race_thread) == 0);
    check(gultall_seat_create(manager,32)==-22);
    gultall_seat_desc bad={64,1,2,manager,0,0,0,0};check(gultall_seat_control(&bad)==-22);
    bad.operation=1;bad.version=2;check(gultall_seat_control(&bad)==-95);
    int64_t powerless=gultall_seat_create(manager,0);check(powerless>0);check(gultall_seat_subscribe(powerless,4)==-13);gultall_handle_close(powerless);
    // OUTPUT is independent of CONSUME, SUBSCRIBE and DELEGATE.
    int64_t led_seat=gultall_seat_create(manager,27);check(led_seat>0);
    int64_t led_sub=gultall_seat_subscribe(led_seat,28);check(led_sub>0);
    gultall_raw(0x150,3,0,0);gultall_raw(0x150,1,0,0);
    check(gultall_input_set_leds(led_sub,0)==0); // allocation disabled
    gultall_raw(0x150,2,0,0);gultall_raw(0x150,4,0,0);
    check(gultall_input_set_leds(led_sub,UINT64_MAX)==-22);
    uint64_t output_only=gultall_seat_subscribe(led_seat,16);check(output_only>0);
    gultall_seat_info denied={.size=64,.version=1};
    check(gultall_seat_get_info(output_only,&denied)==-13);
    check(gultall_input_set_leds(output_only,3)==0);
    check(gultall_seat_subscribe(output_only,20)==-9);
    check(spawn_variant(output_only,16,"6")==-13);
    check(gultall_handle_close(output_only)==0);
    wait_child(spawn_variant(led_sub,20,"6"));
    uint64_t consume_only=gultall_seat_subscribe(led_seat,12);check(consume_only>0);
    check(gultall_input_set_leds(consume_only,0)==-13);
    check(spawn_variant(consume_only,20,"6")==-13);
    check(gultall_handle_close(consume_only)==0);
    uint64_t no_output=gultall_seat_create(manager,11);check(no_output>0);
    check(gultall_seat_subscribe(no_output,20)==-13);
    check(gultall_handle_close(no_output)==0);
    check(gultall_handle_close(led_sub)==0);check(gultall_handle_close(led_seat)==0);
    SAY("M14 LED rights/grants/invalid masks PASS\n");
    uint64_t a=open_key("/dev/keyboard0",41),b=open_key("/dev/keyboard1",41);
    check(gultall_input_set_leds(a,3)==0); // virtio output unsupported, skipped
    check(gultall_input_set_leds(a,4)==-22);
    uint64_t read_only=open_key("/dev/keyboard0",9);
    check(gultall_input_set_leds(read_only,0)==-13);check(gultall_handle_close(read_only)==0);
    gultall_input_info ai={.size=64,.version=1},bi={.size=64,.version=1};check(gultall_input_get_info(a,&ai)==0);check(gultall_input_get_info(b,&bi)==0);
    // Hold before binding; source state, rather than the caller FIFO, is captured.
    post(a,2,42,1);
    int64_t seat=gultall_seat_create(manager,11);check(seat>0);
    uint64_t plain=open_key("/dev/keyboard0",9);check(gultall_seat_bind(seat,plain)==-13);check(gultall_handle_close(plain)==0);
    check(gultall_seat_bind(seat,a)==0);check(gultall_seat_bind(seat,b)==0);check(gultall_seat_bind(seat,a)==-16);
    uint64_t sub=gultall_seat_subscribe(seat,12),other=gultall_seat_subscribe(seat,4);check(sub>0 && other>0);
    gultall_input_event event;check(read_one(sub,&event)==-75);
    gultall_seat_state short_state={.size=80,.version=1};check(gultall_seat_sync(sub,&short_state)==-34 && short_state.entry_count==2);check(read_one(sub,&event)==-75);
    gultall_seat_entry entries[2];gultall_seat_state s=sync_seat(sub,entries,2);check(s.aggregate_modifiers==1 && entries[0].source==ai.source && entries[1].source==bi.source && entries[0].modifiers==1);
    sync_seat(other,entries,2);post(b,2,30,1);report(sub,bi.source,1);report(other,bi.source,1);
    // Direct source reads cannot consume either independent seat subscription.
    gultall_input_state raw={.size=144,.version=1};check(gultall_input_sync(b,&raw)==0);post(b,2,30,0);check(read_one(b,&event)==40);report(sub,bi.source,1);report(other,bi.source,1);
    post(b,2,54,1);report(sub,bi.source,3);post(a,2,42,0);report(sub,ai.source,2);
    check(gultall_seat_unbind(seat,bi.source)==0);check(read_one(sub,&event)==-75);s=sync_seat(sub,entries,2);check(s.entry_count==1 && !s.aggregate_modifiers);
    check(gultall_seat_bind(seat,b)==0);s=sync_seat(sub,entries,2);check(s.aggregate_modifiers==2);
    SAY("M12D native binding/state/attribution/independent/direct PASS\n");
    // Whole-report admission: 50 occupied + 20 incoming retains exactly 50.
    post(a,50,30,1);check(gultall_raw(0x152,2,sub,0)==50);post(a,20,30,0);check(gultall_raw(0x152,2,sub,0)==50);check(read_one(sub,&event)==-75);
    SAY("M12D overflow latched\n");s=sync_seat(sub,entries,2);SAY("M12D overflow recovered\n");post(a,2,30,1);report(sub,ai.source,2);
    // A report arriving after capture survives SYNC; new overflow invalidates it.
    SAY("M12D suffix starting\n");struct sync_work work={.h=sub};uint64_t th=spawn(sync_thread_entry,PTR(&work));while(!__atomic_load_n(&work.armed,__ATOMIC_ACQUIRE))pause_cpu();gultall_raw(0x14e,9,0,0);
    post(a,2,30,0);gultall_raw(0x14e,10,0,0);check(gultall_thread_join(th)==0 && work.result==0);gultall_handle_close(th);report(sub,ai.source,2);
    work.armed=0;th=spawn(sync_thread_entry,PTR(&work));while(!__atomic_load_n(&work.armed,__ATOMIC_ACQUIRE))pause_cpu();gultall_raw(0x14e,9,0,0);post(a,50,30,1);post(a,20,30,0);gultall_raw(0x14e,10,0,0);check(gultall_thread_join(th)==0 && work.result==-11);gultall_handle_close(th);check(read_one(sub,&event)==-75);sync_seat(sub,entries,2);
    SAY("M12D whole-report/loss/SYNC suffix/race PASS\n");
    for(unsigned stage=4;stage<=5;stage++){
        post(a,2,30,1);struct read_work rw={.h=sub,.stage=stage};
        th=spawn(read_thread_entry,PTR(&rw));while(!__atomic_load_n(&rw.armed,__ATOMIC_ACQUIRE))pause_cpu();gultall_raw(0x14e,9,0,0);
        gultall_raw(0x152,6,seat,bi.source);gultall_raw(0x14e,10,0,0);
        check(gultall_thread_join(th)==0 && rw.result==(stage==4?-75:40));gultall_handle_close(th);
        check(read_one(sub,&event)==-75);check(gultall_seat_bind(seat,b)==0);sync_seat(sub,entries,2);
    }
    gultall_seat_state fault={.size=80,.version=1,.entries=0xdead000,.entry_capacity=2};
    check(gultall_seat_sync(sub,&fault)==-14);
    fault.entries=PTR(&fault);check(gultall_seat_sync(sub,&fault)==-22);
    post(a,2,30,0);report(sub,ai.source,2);
    SAY("M12D read invalidation/prefix/SYNC output fault PASS\n");
    // Empty-check/park and bounded notification across growing shared readers.
    uint64_t waits=gultall_raw(0x152,4,0,0),readers[32];
    for(unsigned i=0;i<32;i++)readers[i]=spawn(blocking_reader_entry,sub);
    gultall_raw(0x152,5,waits+32,0);
    for(unsigned i=0;i<16;i++)post(a,2,30,1);
    for(unsigned i=0;i<32;i++){check(gultall_thread_join(readers[i])==(int64_t)ai.source);gultall_handle_close(readers[i]);}
    SAY("M12D shared reader registration/wakeup PASS readers=32\n");
    // Authorized grant shares current queue; child consumes exactly first report.
    post(a,2,30,1);post(a,2,30,0);int64_t child=spawn_child(sub,4);check(child>0);uint64_t ch=child;gultall_wait_result wr={0};gultall_wait_desc wd={64,1,0,PTR(&ch),1,0,PTR(&wr),0};check(gultall_process_wait(PTR(&wd))==0 && wr.kind==1 && wr.status==0);gultall_handle_close(ch);report(sub,ai.source,2);
    // Source close and last control close leave subscriber-owned binding live.
    check(gultall_handle_close(a)==0);uint64_t reopened=open_key("/dev/keyboard0",41);check(gultall_seat_bind(seat,reopened)==-16);
    check(gultall_handle_close(seat)==0);post(reopened,2,30,1);report(sub,ai.source,2);
    check(gultall_handle_close(other)==0);check(gultall_handle_close(sub)==0);
    seat=gultall_seat_create(manager,11);check(seat>0);check(gultall_seat_bind(seat,reopened)==0); // teardown released membership
    sub=gultall_seat_subscribe(seat,4);check(sub>0);sync_seat(sub,entries,2);gultall_raw(0x152,3,reopened,0);check(read_one(sub,&event)==-75);s=sync_seat(sub,entries,2);check(!s.entry_count && !s.aggregate_modifiers);
    check(gultall_handle_close(sub)==0);check(gultall_handle_close(seat)==0);check(gultall_handle_close(reopened)==0);/* b retained for binding rollback sweep below */
    SAY("M12D startup rights/shared identity/lifetime/disappearance PASS\n");
    // Funded-construction failure sweeps assert exact frame/slab rollback.
    for(unsigned operation=0;operation<3;operation++){
        seat=gultall_seat_create(manager,11);check(seat>0);
        for(uint64_t n=0;;n++){
            gultall_raw(0x150,3,0,0);gultall_raw(0x150,1,n,0);
            int64_t r=operation==2?gultall_seat_bind(seat,b):operation?gultall_seat_subscribe(seat,4):gultall_seat_create(manager,11);
            gultall_raw(0x150,2,0,0);if(r>0)gultall_handle_close(r);else if(r==0)check(gultall_seat_unbind(seat,bi.source)==0);else check(r==-12);gultall_raw(0x150,4,0,0);if(r>=0)break;
        }gultall_handle_close(seat);
    }
    seat=gultall_seat_create(manager,11);check(seat>0);check(gultall_seat_bind(seat,b)==0);sub=gultall_seat_subscribe(seat,4);check(sub>0);sync_seat(sub,entries,2);
    gultall_raw(0x152,7,sub,0);post(b,2,30,1);check(read_one(sub,&event)==-19);
    gultall_seat_state terminal={.size=80,.version=1,.entries=PTR(entries),.entry_capacity=2};check(gultall_seat_sync(sub,&terminal)==-19);
    gultall_handle_close(sub);gultall_handle_close(seat);SAY("M12D terminal counter exhaustion PASS\n");
    seat=gultall_seat_create(manager,11);check(seat>0);check(gultall_seat_bind(seat,b)==0);sub=gultall_seat_subscribe(seat,4);check(sub>0);sync_seat(sub,entries,2);
    gultall_raw(0x152,8,sub,0);post(b,64,30,1);post(b,2,30,0);check(read_one(sub,&event)==-19);gultall_handle_close(sub);gultall_handle_close(seat);
    seat=gultall_seat_create(manager,11);check(seat>0);sub=gultall_seat_subscribe(seat,4);check(sub>0);gultall_raw(0x152,9,sub,0);
    check(gultall_seat_bind(seat,b)==-75);check(read_one(sub,&event)==-19);gultall_handle_close(sub);gultall_handle_close(seat);
    SAY("M12D generation exhaustion PASS\n");
    check(gultall_handle_close(b)==0);
    SAY("M12D construction allocation rollback PASS\n");
    seat=gultall_seat_create(manager,11);check(seat>0);gultall_raw(0x152,10,seat,70);sub=gultall_seat_subscribe(seat,4);check(sub>0);
    int64_t buffer=gultall_allocate(0,16384,3);check(buffer>0);gultall_seat_entry *many=(void*)(uint64_t)buffer;
    gultall_seat_state large={.size=80,.version=1,.entries=buffer,.entry_capacity=70};
    for(uint64_t n=0;n<3;n++) {gultall_raw(0x150,3,0,0);gultall_raw(0x14e,4,n,0);int64_t r=gultall_seat_sync(sub,&large);gultall_raw(0x14e,5,0,0);check(r==-12);gultall_raw(0x150,4,0,0);}
    large=sync_seat(sub,many,70);check(large.entry_count==70);
    for(unsigned i=0;i<70;i++)check(many[i].source && many[i].flags==3 && !many[i].modifiers && (i==0 || many[i-1].source<many[i].source));
    gultall_release(buffer,16384);gultall_handle_close(sub);gultall_handle_close(seat);
    SAY("M12D multipage inventory/partial funding rollback PASS sources=70\n");
    removal_before_binding(manager);
    gultall_raw(0x152,0,0,0);return 0;
}
