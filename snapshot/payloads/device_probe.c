#include "fs_support.h"
#include <stdbool.h>
#define check(condition) do { if (!(condition)) { hook(0x1ff,__LINE__); __builtin_trap(); } } while (0)
static int64_t ctl(uint64_t cmd,uint64_t arg) { return gultall_raw(0x14d,cmd,arg,0); }
static int64_t rd(uint64_t h,void *out,uint64_t n,uint64_t off) { gultall_fs_io_desc d={56,1,0,h,PTR(out),n,off}; return gultall_fs_read(PTR(&d)); }
static bool named(const char *bytes, uint64_t n, const char *expected) {
    for(uint64_t i=0;i<n;i++) if(!expected[i] || bytes[i]!=expected[i]) return false;
    return !expected[n];
}
static void join(uint64_t t) { check(gultall_thread_join(t)==0 && gultall_handle_close(t)==0); }
static void post(uint64_t h,uint64_t value) { check(gultall_ioctl(h,GULTALL_MOCK_POST,value)==0); }
struct work { uint64_t h,stage; void *out; uint64_t bytes; int64_t result; uint64_t gate; };
static uint64_t gate(void) { gultall_semaphore_desc d={40,1,0,0,1}; int64_t h=gultall_semaphore_create(PTR(&d)); check(h>0); return h; }
THREAD_ENTRY(reader) {
    struct work *w=(void *)argument;
    if (w->gate) check(gultall_semaphore_acquire(w->gate)==0);
    if (w->stage) ctl(1,w->stage);
    w->result=rd(w->h,w->out,w->bytes,0);
    return 0;
}
static uint64_t start_reader(struct work *w) { if (w->stage) ctl(10,0); return spawn(reader_entry,PTR(w)); }
THREAD_ENTRY(unmapper) { struct work *w=(void *)argument; check(gultall_semaphore_acquire(w->gate)==0); check(gultall_release(PTR(w->out),4096)==0); return 0; }
THREAD_ENTRY(opener) { struct work *w=(void *)argument; ctl(1,6); w->result=OPEN("/dev/mock-events",0,43); return 0; }
THREAD_ENTRY(remover) { (void)argument; ctl(1,5); ctl(6,0); return 0; }
int payload_main(const gultall_startup *startup __attribute__((unused))) {
    uint64_t mode=gultall_argument(startup);
    if (mode==300) {
        gultall_mock_record record;
        post(gultall_grant(startup,0),7); post(gultall_grant(startup,0),8);
        check(rd(gultall_grant(startup,startup->grant_count-1),&record,16,0)==16 && record.value==7);
        check(gultall_ioctl(gultall_grant(startup,startup->grant_count-1),1,9)==-13);
        check(gultall_handle_close(gultall_grant(startup,0))==0);
        check(rd(gultall_grant(startup,startup->grant_count-1),&record,16,0)==16 && record.value==8);
        check(gultall_handle_close(gultall_grant(startup,startup->grant_count-1))==0); ctl(0,0); return 0;
    }
    if (mode>=100 && mode<200) {
        if (mode!=100) for (unsigned i=1;i<=20;++i) post(gultall_grant(startup,0),i);
        ctl(1,mode-100); gultall_mock_record records[10];
        rd(gultall_grant(startup,0),records,sizeof(records),0); fail();
    }
    if (mode==290) { gultall_mock_record record; check(rd(gultall_grant(startup,0),&record,16,0)==-19); ctl(0,0); return 0; }
    if (mode==202) { gultall_mock_record record; post(gultall_grant(startup,0),1); check(rd(gultall_grant(startup,0),&record,16,0)==16 && record.value==1); ctl(0,0); return 0; }
    if (mode>=200) {
        gultall_mock_record records[20];
        uint64_t first=1+mode-200;
        check(rd(gultall_grant(startup,0),records,(21-first)*16,0)==(int64_t)((21-first)*16));
        for (unsigned i=0;i<21-first;++i) check(records[i].sequence==first+i && records[i].value==first+i);
        ctl(0,0); return 0;
    }
    int64_t dir=OPEN("/dev",2,12); check(dir>0);
    char name[64]; gultall_fs_entry entry;
    gultall_fs_enumerate_desc list={64,1,0,dir,0,PTR(name),64,PTR(&entry)};
    unsigned mock_count=0, log_count=0, follow_count=0;
    int64_t listed;
    while ((listed=gultall_fs_enumerate(PTR(&list)))==1) {
        check(entry.next_cookie>list.cookie);
        list.cookie=entry.next_cookie;
        if(entry.kind==GULTALL_FS_DIRECTORY_KIND) {
            check(named(name,entry.name_bytes,".") || named(name,entry.name_bytes,".."));
            continue;
        }
        check(entry.kind==GULTALL_FS_DEVICE_KIND);
        if(named(name,entry.name_bytes,"mock-events")) ++mock_count;
        else if(named(name,entry.name_bytes,"klog")) ++log_count;
        else if(named(name,entry.name_bytes,"klog-follow")) ++follow_count;
        else check(0);
    }
    check(listed==0 && mock_count==1 && log_count==1 && follow_count==1 && gultall_handle_close(dir)==0);
    check(OPEN("/dev/fake",1,1)==-95 && PATH(28,"/dev/sub",0)==-95 && PATH(34,"/dev/mock-events",0)==-95);
    check(OPEN("/dev/mock-events",2,8)==-20 && OPEN("/dev/mock-events",0,16)==-22);
    check(OPEN("/bin/shell",0,32)==-22);
    int64_t h=OPEN("/dev/mock-events",0,43), other=OPEN("/dev/mock-events",0,43); check(h>0 && other>0);
    gultall_mock_record records[64];
    gultall_mock_info info={40,1,0,0,0};
    check(gultall_ioctl(h,2,PTR(&info))==0 && info.record_bytes==16 && info.capacity==64 && info.connected==1);
    info.size=39; check(gultall_ioctl(h,2,PTR(&info))==-22); info.size=40; info.version=2; check(gultall_ioctl(h,2,PTR(&info))==-95); info.version=1;
    static const gultall_mock_info readonly={40,1,0,0,0};
    check(gultall_ioctl(h,2,0)==-14 && gultall_ioctl(h,2,PTR(&readonly))==-14);
    check(gultall_ioctl(h,900,~0ull)==-25 && gultall_ioctl(~0ull,2,PTR(&info))==-9);
    int64_t regular=OPEN("/bin/shell",0,8); check(regular>0 && gultall_ioctl(regular,2,PTR(&info))==-25); check(gultall_handle_close(regular)==0);
    check(rd(h,0,0,0)==0 && rd(h,0,0,1)==-29 && rd(h,records,1,0)==-22 && rd(h,records,16,1)==-29);
    gultall_fs_io_desc io={56,1,0,h,PTR(records),16,0}; check(gultall_fs_write(PTR(&io))==-95); io.offset=1; check(gultall_fs_write(PTR(&io))==-29);
    int64_t read_only=OPEN("/dev/mock-events",0,1); check(read_only>0 && gultall_ioctl(read_only,1,1)==-13 && gultall_ioctl(read_only,2,PTR(&info))==-13); check(gultall_handle_close(read_only)==0);
    for (unsigned bit=2;bit<=32;bit*=16) {
        int64_t restricted=OPEN("/dev/mock-events",0,bit); check(restricted>0 && gultall_ioctl(restricted,1,9)==-13); check(gultall_handle_close(restricted)==0);
    }
    for (unsigned i=0;i<64;++i) post(h,i+10);
    check(gultall_ioctl(h,1,999)==-11);
    check(rd(h,0,16,0)==-14); check(rd(h,(void *)0x400000,16,0)==-14);
    check(rd(h,records,sizeof(records),0)==sizeof(records));
    for (unsigned i=0;i<64;++i) check(records[i].sequence==i+1 && records[i].value==i+10);
    post(other,777); check(rd(other,records,16,0)==16 && records[0].sequence==1 && records[0].value==777);
    /* Bounded-prefix failure: one complete record reaches a page-end before
     * the second destination record faults. Retrying must see that second one. */
    int64_t base=gultall_allocate(0,4096,3); check(base>0); post(h,90); post(h,91);
    check(rd(h,(void *)(base+4080),32,0)==16);
    check(rd(h,records,16,0)==16 && records[0].value==91);
    check(gultall_release(base,4096)==0);
    /* Existing resident-only output contract also rejects demand-only backing. */
    base=gultall_allocate_demand(0,4096,3); check(base>0); post(h,92);
    check(rd(h,(void *)base,16,0)==-14); BYTE(base)=0; check(rd(h,(void *)base,16,0)==16); check(gultall_release(base,4096)==0);
    uint64_t waits=ctl(4,0);
    struct work a={h,0,records,16,-999,0}; uint64_t thread=start_reader(&a);
    ctl(5,waits); post(h,1000); join(thread); check(a.result==16 && records[0].value==1000);
    /* Close keeps the pinned blocking read alive; posting uses an exact shared
     * open pin in the paused-close test below rather than a numeric stale handle. */
    for (unsigned stage=1;stage<=4;++stage) {
        gultall_mock_record one[2],two[2]; post(h,2000); post(h,2001); post(h,2002); post(h,2003);
        uint64_t g=gate(); struct work b={h,0,two,32,-999,g}; uint64_t tb=spawn(reader_entry,PTR(&b));
        a=(struct work){h,stage,one,32,-999,0}; uint64_t ta=start_reader(&a); ctl(2,0);
        waits=ctl(stage==2 || stage==3?8:4,0); check(gultall_semaphore_release(g)==0); ctl(stage==2 || stage==3?9:5,waits);
        /* Producer is independent of consumption ownership. */
        post(h,2004); ctl(3,0); join(ta); join(tb); check(gultall_handle_close(g)==0);
        check(a.result==32 && b.result==32 && one[0].value==2000 && one[1].value==2001 && two[0].value==2002 && two[1].value==2003);
        check(rd(h,records,16,0)==16 && records[0].value==2004);
    }
    /* EFAULT before VM acquisition rolls the reservation back. */
    base=gultall_allocate(0,4096,3); check(base>0); post(h,3000);
    a=(struct work){h,1,(void *)base,16,-999,0}; thread=start_reader(&a); ctl(2,0); check(gultall_release(base,4096)==0); ctl(3,0); join(thread);
    check(a.result==-14 && rd(h,records,16,0)==16 && records[0].value==3000);
    /* VM ownership excludes unmap through copy and commit. */
    base=gultall_allocate(0,4096,3); check(base>0); post(h,3001);
    uint64_t g=gate(); struct work u={0,0,(void *)base,0,0,g}; uint64_t unmap=spawn(unmapper_entry,PTR(&u));
    a=(struct work){h,2,(void *)base,16,-999,0}; thread=start_reader(&a); ctl(2,0);
    waits=ctl(8,0); check(gultall_semaphore_release(g)==0); ctl(9,waits); ctl(3,0); join(thread); join(unmap); check(a.result==16); check(gultall_handle_close(g)==0);
    /* Close after reservation must not free backing or make the pinned read fail. */
    int64_t closing=OPEN("/dev/mock-events",0,43); check(closing>0); post(closing,4000);
    a=(struct work){closing,1,records,16,-999,0}; thread=start_reader(&a); ctl(2,0); check(gultall_handle_close(closing)==0); ctl(3,0); join(thread); check(a.result==16 && records[0].value==4000);
    /* Fail every per-open preparation allocation. Existing frame/slab failure
     * controls measure exact recovery and do not emulate a successful open. */
    unsigned failures=0;
    for (unsigned budget=0;budget<60;++budget) {
        control(3,0); control(1,budget); int64_t probe=OPEN("/dev/mock-events",0,43); control(2,0);
        if (probe>0) { check(gultall_handle_close(probe)==0); break; }
        check(probe==-12); control(4,0); ++failures;
    }
    check(failures>3 && failures<60);
    check(gultall_handle_close(other)==0 && gultall_handle_close(h)==0);
    /* Removal at all transaction boundaries, including allocation-free commit
     * and cleanup with actual free frames exhausted. */
    static const unsigned remove_stages[]={1,2,3,4,7};
    for (unsigned si=0;si<sizeof(remove_stages)/sizeof(remove_stages[0]);++si) {
        unsigned stage=remove_stages[si];
        h=OPEN("/dev/mock-events",0,43); check(h>0); post(h,5000); post(h,5001);
        a=(struct work){h,stage,records,32,-999,0}; thread=start_reader(&a); ctl(2,0);
        control(5,0); ctl(6,0); ctl(3,0); join(thread); check(a.result==32 && records[0].value==5000 && records[1].value==5001);
        check(rd(h,records,16,0)==-19 && rd(h,0,0,0)==0 && gultall_ioctl(h,1,0)==-19);
        check(gultall_ioctl(h,2,PTR(&info))==0 && info.connected==0);
        check(gultall_handle_close(h)==0); control(6,0);
        check(OPEN("/dev/mock-events",0,43)==-2); ctl(7,0);
    }
    /* Copy failures after removal preserve the specified zero/positive prefix,
     * discard the reservation suffix, and finalize without free frames. */
    for (unsigned stage=1;stage<=4;stage+=3) {
        h=OPEN("/dev/mock-events",0,43); check(h>0); post(h,5100); post(h,5101);
        base=gultall_allocate(0,4096,3); check(base>0);
        a=(struct work){h,stage,(void *)(base+4080),32,-999,0}; thread=start_reader(&a); ctl(2,0);
        if (stage==1) check(gultall_release(base,4096)==0);
        control(5,0); ctl(6,0); ctl(3,0); join(thread); check(a.result==(stage==1?-14:16));
        check(rd(h,records,16,0)==-19 && gultall_handle_close(h)==0); control(6,0);
        if (stage==4) check(gultall_release(base,4096)==0);
        ctl(7,0);
    }
    /* A blocked call has no reservation; disconnect wakes it with ENODEV. */
    h=OPEN("/dev/mock-events",0,43); check(h>0); waits=ctl(4,0);
    a=(struct work){h,0,records,16,-999,0}; thread=start_reader(&a); ctl(5,waits); ctl(6,0); join(thread); check(a.result==-19);
    ctl(7,0); other=OPEN("/dev/mock-events",0,43); check(other>0); post(other,6000); check(rd(other,records,16,0)==16 && records[0].sequence==1); check(rd(h,records,16,0)==-19);
    check(gultall_handle_close(h)==0 && gultall_handle_close(other)==0);
    /* Delay removal wake publication after the lifecycle transition. New
     * readers must still reject queued data before any deferred wake runs. */
    h=OPEN("/dev/mock-events",0,43); check(h>0); waits=ctl(4,0);
    a=(struct work){h,0,records,16,-999,0}; thread=start_reader(&a); ctl(5,waits);
    other=OPEN("/dev/mock-events",0,43); check(other>0); post(other,7000);
    ctl(10,0); uint64_t removal=spawn(remover_entry,0); ctl(2,0);
    check(rd(h,records,16,0)==-19 && rd(other,records,16,0)==-19 && gultall_ioctl(h,1,7)==-19);
    ctl(3,0); join(removal); join(thread); check(a.result==-19); check(gultall_handle_close(h)==0 && gultall_handle_close(other)==0); ctl(7,0);
    /* Fully funded open racing removal must roll back without publishing a
     * handle once the lifecycle transition has made its exact device terminal. */
    ctl(10,0); a=(struct work){0,0,0,0,-999,0}; thread=spawn(opener_entry,PTR(&a)); ctl(2,0);
    control(5,0); ctl(6,0); ctl(3,0); join(thread); check(a.result==-19); control(6,0); ctl(7,0);
    REPORT("M11A_TEST races PASS reservation=1 removal=1 shared-order=1 close=1 vm-unmap=1 prefix=1 zero-free=1\n");
    ctl(0,0);

    return 0;
}
