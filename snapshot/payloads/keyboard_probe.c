#include "support.h"
#define check(v) do { if(!(v)) { gultall_raw(0x1ff,__LINE__,0,0); __builtin_trap(); } } while(0)
void *memcpy(void *d,const void *s,__SIZE_TYPE__ n){unsigned char *a=d;const unsigned char *b=s;while(n--)*a++=*b++;return d;}
void *memset(void *d,int v,__SIZE_TYPE__ n){unsigned char *a=d;while(n--)*a++=(unsigned char)v;return d;}
static void say(const char *s,uint64_t n){check(gultall_console_write((uint64_t)s,n)==(int64_t)n);}
#define SAY(s) say(s,sizeof(s)-1)
static uint64_t khook(uint64_t op){return gultall_raw(0x14e,op,0,0);}
static uint64_t input_authority;
static uint64_t open_key(const char *path,uint64_t rights){
    uint64_t n=0;while(path[n])n++;
    gultall_fs_open_authorized_desc d={{56,2,(rights&GULTALL_FS_ENUMERATE)?2:0,(uint64_t)path,n,rights},input_authority};
    int64_t h=gultall_fs_open((uint64_t)&d);check(h>0);return (uint64_t)h;
}
static gultall_input_info info(uint64_t h){gultall_input_info d={64,1,0,0,0,0,0,0};check(gultall_input_get_info(h,&d)==0);return d;}
static gultall_input_state sync_key(uint64_t h){gultall_input_state d={.size=144,.version=1};check(gultall_input_sync(h,&d)==0);return d;}
static int64_t read_bytes(uint64_t h,void*b,uint64_t n,uint64_t offset){gultall_fs_io_desc d={56,1,0,h,(uint64_t)b,n,offset};return gultall_fs_read((uint64_t)&d);}
static void events(uint64_t h,uint64_t source,const uint16_t *codes,const int32_t *values,unsigned n){
    uint64_t time=0,seq=0;unsigned keys=0;int in_report=0;
    while(keys<n||in_report){gultall_input_event e;check(read_bytes(h,&e,40,0)==40);
        check(e.source==source&&e.time_ns>=time&&e.flags==0);time=e.time_ns;
        if(e.type==1){check(!in_report&&keys<n&&e.code==codes[keys]&&e.value==values[keys]);
            check(e.sequence>seq);seq=e.sequence;in_report=1;keys++;}
        else{check(e.type==0&&e.code==0&&e.sequence==seq&&in_report);in_report=0;}
    }
}
struct shared_work { uint64_t h,source,sequence; };
THREAD_ENTRY(shared_reader) {
    struct shared_work *w=(void*)argument;gultall_input_event e[2];
    check(read_bytes(w->h,e,sizeof(e),0)==sizeof(e));
    check(e[0].source==w->source&&e[1].source==w->source&&e[0].type==1&&e[0].code==30);
    check(e[1].type==0&&e[1].code==0&&e[0].sequence==e[1].sequence);
    w->sequence=e[0].sequence;return 0;
}
struct sync_work {uint64_t h,stage;int64_t result;gultall_input_state state;};
THREAD_ENTRY(sync_reader) {
    struct sync_work *w=(void*)argument;w->state.size=144;w->state.version=1;
    gultall_raw(0x14e,8,w->stage,0);w->result=gultall_input_sync(w->h,&w->state);return 0;
}
THREAD_ENTRY(blocked_reader) { gultall_input_event e; read_bytes(argument,&e,40,0); fail(); }
int payload_main(const gultall_startup *startup __attribute__((unused))){
    if(gultall_argument(startup)>=100 && gultall_argument(startup)<200){
        uint64_t h=gultall_grant(startup,0);sync_key(h);
        for(uint64_t i=0;i<gultall_argument(startup)-100;i++)spawn(blocked_reader_entry,h);
        gultall_input_event e;read_bytes(h,&e,40,0);fail();
    }
    if(gultall_argument(startup)==200){sync_key(gultall_grant(startup,0));check(gultall_handle_close(gultall_grant(startup,0))==0);khook(0);return 0;}
    check(gultall_expect_grants(startup,1,8,25));input_authority=gultall_grant(startup,0);

    /* Actual namespace enumeration, independent of knowing device names. */
    uint64_t dir=open_key("/dev",GULTALL_FS_ENUMERATE|GULTALL_FS_METADATA);unsigned found=0;uint64_t cookie=0;
    for(;;){unsigned char b[128];gultall_fs_entry entry={0};
        gultall_fs_enumerate_desc d={64,1,0,dir,cookie,(uint64_t)b,sizeof(b),(uint64_t)&entry};
        int64_t r=gultall_fs_enumerate((uint64_t)&d);check(r>=0);if(!r)break;
        check(entry.next_cookie>cookie);cookie=entry.next_cookie;
        if(entry.kind==GULTALL_FS_DEVICE_KIND){
            char path[sizeof b + sizeof "/dev/"]="/dev/";
            check(entry.name_bytes<=sizeof b);
            memcpy(path+9,b,entry.name_bytes);
            path[9+entry.name_bytes]=0;
            uint64_t h=open_key(path,GULTALL_FS_METADATA);
            gultall_input_info device={.size=sizeof device,.version=1};
            int64_t rc=gultall_input_get_info(h,&device);
            if(rc==0)found++;
            else check(rc==-25);
            check(gultall_handle_close(h)==0);
        }
    }check(found==2);check(gultall_handle_close(dir)==0);
    uint64_t rights=GULTALL_FS_READ|GULTALL_FS_METADATA;
    uint64_t a=open_key("/dev/keyboard0",rights),b=open_key("/dev/keyboard0",rights),c=open_key("/dev/keyboard1",rights);
    gultall_input_info ai=info(a),bi=info(b),ci=info(c);
    check(ai.source==bi.source&&ai.source!=ci.source&&ai.record_bytes==40&&ai.capacity==64&&ai.flags==3);
    gultall_input_event record;
    check(read_bytes(a,&record,40,0)==-75); // Explicit initial synchronization required.
    check(read_bytes(a,&record,39,0)==-22);check(read_bytes(a,&record,40,1)==-29);
    check(gultall_ioctl(a,GULTALL_MOCK_POST,0)==-13); // operation rights before dispatch
    check(gultall_ioctl(a,0xffff,~0ull)==-25);check(gultall_ioctl(a,GULTALL_INPUT_INFO,~0ull)==-14);
    gultall_input_info bad={63,1,0,0,0,0,0,0};check(gultall_input_get_info(a,&bad)==-22);bad.size=64;bad.version=2;check(gultall_input_get_info(a,&bad)==-95);
    uint64_t metadata=open_key("/dev/keyboard0",GULTALL_FS_METADATA);
    gultall_input_state state={.size=144,.version=1};check(gultall_input_sync(metadata,&state)==-13);check(gultall_handle_close(metadata)==0);
    gultall_input_caps caps={.size=144,.version=1};check(gultall_input_get_caps(a,&caps)==0&&caps.source==ai.source&&caps.types==3&&(caps.keys[30/8]&(1<<(30%8))));
    sync_key(a);sync_key(b);sync_key(c);
    SAY("M11B READY input\n");
    const uint16_t ac[]={42,30,30};const int32_t av[]={1,1,0};
    /* Block first. Host routing sends these to distinct real PCI keyboards. */
    events(a,ai.source,ac,av,3);
    check(read_bytes(b,(void*)~0ull,40,0)==-14); // EFAULT preserves queued record.
    events(b,ai.source,ac,av,3);
    const uint16_t bc[]={48,48};const int32_t bv[]={1,0};events(c,ci.source,bc,bv,2);
    uint64_t held=open_key("/dev/keyboard0",rights);state=sync_key(held);
    check((state.keys[42/8]&(1<<(42%8)))&&state.modifiers==1&&state.flags==2);check(gultall_handle_close(held)==0);
    SAY("M11B_TEST input PASS attribution=1 releases=1 framing=1 timestamps=1 independent=1 held-at-open=1 pointers=1 rights=1\n");
    sync_key(a);sync_key(b);
    struct shared_work work[32];uint64_t threads[32];
    uint64_t waits=khook(6);
    for(unsigned i=0;i<32;i++){work[i]=(struct shared_work){a,ai.source,0};threads[i]=spawn(shared_reader_entry,(uint64_t)&work[i]);}
    gultall_raw(0x14e,7,waits+32,0);
    SAY("M11B READY shared\n");
    for(unsigned i=0;i<32;i++){check(gultall_thread_join(threads[i])==0);check(gultall_handle_close(threads[i])==0);}
    for(unsigned i=0;i<32;i++)for(unsigned j=0;j<i;j++)check(work[i].sequence!=work[j].sequence);
    sync_key(a);sync_key(b);
    SAY("M11B_TEST shared PASS waiters=32 unique=1 framing=1\n");
    uint64_t start=info(a).sequence;
    struct sync_work sw={.h=a,.stage=1};uint64_t snapshot_thread=spawn(sync_reader_entry,(uint64_t)&sw);khook(9);
    SAY("M11B READY overflow\n");
    while(info(a).sequence<start+80)pause_cpu();
    khook(10);check(gultall_thread_join(snapshot_thread)==0);check(gultall_handle_close(snapshot_thread)==0);check(sw.result==-11);
    check(read_bytes(a,&record,40,0)==-75);check(read_bytes(b,&record,40,0)==-75);
    /* Bad snapshot output must preserve loss; successful sync resets one open. */
    check(gultall_ioctl(a,GULTALL_INPUT_SYNC,~0ull)==-14);check(read_bytes(a,&record,40,0)==-75);
    state=sync_key(a);check(state.modifiers==1&&!(state.keys[30/8]&(1<<(30%8))));
    check(read_bytes(b,&record,40,0)==-75);sync_key(b);
    SAY("M11B_TEST overflow PASS latched=1 isolated=1 snapshot=1\n");
    start=info(a).sequence;khook(1);SAY("M11B READY transport\n");khook(2);
    /* Host fills eventq while its real worker is paused. Drain/replenish then
       synchronize observed state; missing transport events are not fabricated. */
    while(info(a).sequence<start+32)pause_cpu();
    sync_key(a);sync_key(b);
    SAY("M11B READY recovery\n");
    const uint16_t recovery[]={46,46};events(a,ai.source,recovery,bv,2);
    SAY("M11B_TEST transport PASS exhausted=1 delivery-resumed=1 physical-state-unverified=1\n");
    /* Input-open preparation failures preserve an already live subscription. */
    for(uint64_t i=0;i<5;i++){
        gultall_raw(0x14e,4,i,0);
        gultall_fs_open_authorized_desc d={{56,2,0,(uint64_t)"/dev/keyboard1",sizeof("/dev/keyboard1")-1,rights},input_authority};
        int64_t h=gultall_fs_open((uint64_t)&d);khook(5);if(h>0)check(gultall_handle_close((uint64_t)h)==0);else check(h==-12);
    }
    sw=(struct sync_work){.h=a,.stage=2};snapshot_thread=spawn(sync_reader_entry,(uint64_t)&sw);khook(9);
    gultall_raw(0x14e,11,ai.source,0);khook(10);check(gultall_thread_join(snapshot_thread)==0);check(gultall_handle_close(snapshot_thread)==0);check(sw.result==-19);
    check(read_bytes(a,&record,40,0)==-19);check(gultall_input_sync(a,&state)==-19);
    check(gultall_handle_close(a)==0&&gultall_handle_close(b)==0);
    sync_key(c);SAY("M11B READY survivor\n");const uint16_t survivor[]={32,32};events(c,ci.source,survivor,bv,2);
    check(gultall_handle_close(c)==0);
    SAY("M11B_TEST lifetime PASS removal=1 survivor=1 allocation-failure=1\n");
    khook(0);

    return 0;
}
