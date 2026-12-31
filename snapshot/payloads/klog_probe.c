/* Kernel replay and follow through ordinary VFS opens and reads. The fixture
 * produces numbered records and observes or cancels a parked reader. */
#include "commands/common.h"

#define CHECK(x) do { if (!(x)) return error("klog probe","line",__LINE__); } while (0)
static int64_t stream;
static uint64_t slots;
static char expected[128];
static size_t expected_len;

static __attribute__((force_align_arg_pointer)) void writer(uint64_t lane) {
    for (uint64_t i=0; i<slots; ++i) gultall_raw(0x162,1,lane,i);
    gultall_thread_exit(0);
}
static int64_t spawn(void (*fn)(uint64_t), uint64_t arg) {
    gultall_thread_desc d={sizeof d,1,0,PTR(fn),arg,16384};
    return gultall_thread_create(PTR(&d));
}
static bool same(const char *a,const char *b,size_t n) {
    for(size_t i=0;i<n;i++) if(a[i]!=b[i])return false;
    return true;
}
static bool contains(const char *line,size_t n,const char *needle) {
    size_t len=0;
    while(needle[len]) ++len;
    for(size_t i=0;i+len<=n;i++) if(same(line+i,needle,len)) return true;
    return false;
}
static int boot_replay(void) {
    text("user-output-sentinel\n");
    int64_t h=open_path("/dev/klog",0,1);
    CHECK(h>0);
    char line[544];
    int64_t n;
    bool early=false,clock=false,disk=false;
    while((n=io(29,h,line,sizeof line,0))>0) {
        CHECK(!contains(line,n,"user-output-sentinel") && !contains(line,n,"physical=")
              && !contains(line,n,"virtual=") && !contains(line,n,"STARTUP init")
              && !contains(line,n,"BLOCK PCI"));
        early |= contains(line,n,"0.000000] BOOT 1:");
        clock |= contains(line,n,"Boot clock initialized");
        disk |= contains(line,n,"virtio-blk:");
    }
    CHECK(n==0 && early && clock && disk && gultall_handle_close(h)==0);
    return 0;
}
static bool consume(const char **p,const char *end,const char *s) {
    while(*s) { if(*p==end || **p!=*s++)return false; ++*p; }
    return true;
}
static bool digits(const char **p,const char *end,uint64_t *out) {
    uint64_t v=0;
    const char *first=*p;
    while(*p<end && **p>='0' && **p<='9') v=v*10+*(*p)++-'0';
    *out=v;
    return *p>first;
}
static bool parse(const char *p,size_t n,uint64_t *ts,uint64_t *lane,uint64_t *seq) {
    const char *end=p+n;
    if(!consume(&p,end,"["))return false;
    while(p<end && *p==' ')++p;
    uint64_t sec,usec;
    if(!digits(&p,end,&sec)||!consume(&p,end,"."))return false;
    const char *fraction=p;
    if(!digits(&p,end,&usec)||p-fraction!=6)return false;
    *ts=sec*1000000+usec;
    return consume(&p,end,"] writer ") && digits(&p,end,lane) &&
        consume(&p,end," record ") && digits(&p,end,seq) && consume(&p,end," end\n") && p==end;
}
static __attribute__((force_align_arg_pointer)) void peer(uint64_t cancel) {
    if(cancel) gultall_raw(0x162,2,0,0);
    char buf[128];
    int64_t bad=io(29,stream,cancel?(void*)buf:(void*)1,sizeof buf,0);
    gultall_thread_exit(bad==(cancel?-125:-14)?0:1);
}
static int exercise(bool cancel) {
    int64_t a=spawn(writer,0), b=spawn(writer,1);
    CHECK(a>0 && b>0 && gultall_thread_join(a)==0 && gultall_thread_join(b)==0);
    CHECK(gultall_handle_close(a)==0 && gultall_handle_close(b)==0);
    stream=open_path("/dev/klog",0,1);
    int64_t independent=open_path("/dev/klog",0,1);
    CHECK(stream>0 && independent>0);
    int64_t n=io(29,independent,expected,sizeof expected,0);
    CHECK(n>1); expected_len=n;
    char buf[128];
    CHECK(io(29,stream,buf,1,0)==1 && buf[0]==expected[0]);
    gultall_raw(0x162,1,2,0); gultall_raw(0x162,1,2,1);
    a=spawn(peer,cancel);
    CHECK(a>0 && gultall_thread_join(a)==0 && gultall_handle_close(a)==0);
    n=io(29,stream,buf,sizeof buf,0);
    CHECK(n==(int64_t)expected_len-1 && same(buf,expected+1,n));
    CHECK(io(29,stream,(void*)1,0,0)==0 && io(29,stream,buf,sizeof buf,0)==-75);
    CHECK(io(29,independent,buf,sizeof buf,0)==-75);
    uint64_t last[2]={0}, prev=0, count=0;
    bool seen[2]={false};
    while((n=io(29,stream,buf,sizeof buf,0))>0){
        char other[128]; uint64_t ts,lane,seq;
        CHECK(io(29,independent,other,sizeof other,0)==n && same(buf,other,n));
        CHECK(parse(buf,n,&ts,&lane,&seq) && lane<2 && ts>=prev && seq<slots);
        CHECK(!seen[lane] || last[lane]+1==seq);
        seen[lane]=true; last[lane]=seq; prev=ts; count++;
    }
    CHECK(n==0 && count==slots-2 && io(29,independent,buf,sizeof buf,0)==0);
    CHECK(gultall_handle_close(stream)==0 && gultall_handle_close(independent)==0);
    return 0;
}

static __attribute__((force_align_arg_pointer)) void follower(uint64_t cancel) {
    char line[544];
    int64_t n = io(29, stream, line, sizeof line, 0);
    uint64_t ts, lane, seq;
    bool ok = cancel ? n == -125 : n > 0 && parse(line, n, &ts, &lane, &seq) &&
                                             lane == 3 && seq == 0;
    gultall_thread_exit(ok ? 0 : 1);
}

static bool wait_for_follower(void) {
    uint64_t deadline = gultall_monotonic_time() + 5000000000;
    for (uint64_t now = gultall_monotonic_time(); now < deadline; now = gultall_monotonic_time()) {
        if (gultall_raw(0x162, 3, 0, 0) == 1) return true;
        gultall_wait_result result = {0};
        gultall_wait_desc wait = {64, 1, 1, 0, 0, now + 1000000, PTR(&result), 0};
        if (gultall_process_wait(PTR(&wait)) != -110) return false;
    }
    return false;
}

static int exercise_follow(void) {
    stream = open_path("/dev/klog-follow", 0, 1);
    int64_t snapshot = open_path("/dev/klog", 0, 1);
    CHECK(stream > 0 && snapshot > 0);
    char line[544], other[544];
    int64_t n;
    while ((n = io(29, snapshot, line, sizeof line, 0)) > 0) {
        CHECK(io(29, stream, other, sizeof other, 0) == n && same(line, other, n));
    }
    CHECK(n == 0 && gultall_handle_close(snapshot) == 0);

    int64_t reader = spawn(follower, 0);
    CHECK(reader > 0 && wait_for_follower());
    CHECK(gultall_raw(0x162, 1, 3, 0) == 0);
    CHECK(gultall_thread_join(reader) == 0 && gultall_handle_close(reader) == 0);

    for (uint64_t i = 0; i <= slots; ++i) gultall_raw(0x162, 1, 3, i);
    CHECK(io(29, stream, line, sizeof line, 0) == -75);
    for (uint64_t i = 1; i <= slots; ++i) {
        n = io(29, stream, line, sizeof line, 0);
        uint64_t ts, lane, seq;
        CHECK(n > 0 && parse(line, n, &ts, &lane, &seq) && lane == 3 && seq == i);
    }

    reader = spawn(follower, 1);
    CHECK(reader > 0 && wait_for_follower());
    CHECK(gultall_raw(0x162, 4, 0, 0) == 1);
    CHECK(gultall_thread_join(reader) == 0 && gultall_handle_close(reader) == 0);
    CHECK(gultall_handle_close(stream) == 0 && gultall_raw(0x162, 3, 0, 0) == 0);
    return 0;
}

int payload_main(const gultall_startup *s) {
    (void)s;
    slots=gultall_raw(0x162,0,0,0);
    CHECK(slots>2 && open_path("/dev/klog",0,2)==-13);
    CHECK(boot_replay()==0);
    CHECK(exercise(false)==0 && exercise(true)==0);
    CHECK(exercise_follow() == 0);
    text("KLOG REPLAY PASS\n");
    return finish(0);
}
