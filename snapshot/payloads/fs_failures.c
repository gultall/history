#include "fs_support.h"
int payload_main(const gultall_startup *startup __attribute__((unused))) {
    /* Exercise every backing/preparation site, including slab refill and all
     * private radix growth. Failed creates must not leave a published name. */
    unsigned failures=0;
    for (unsigned budget=0;budget<80;++budget) {
        control(3,0); control(1,budget);
        int64_t h=OPEN("/tmp/rollback",1,27);
        control(2,0);
        if (h>0) { check(PATH(34,"/tmp/rollback",0)==0 && gultall_handle_close(h)==0); break; }
        check(h==-12); check(OPEN("/tmp/rollback",0,8)==-2); control(4,0); ++failures;
    }
    check(failures>5 && failures<80);
    int64_t h=OPEN("/tmp/failure-data",1,27); check(h>0);
    int64_t base=gultall_allocate(0,8192,3); check(base>0);
    for (unsigned i=0;i<8192;++i) BYTE(base+i)=0x6b;
    gultall_fs_io_desc io={56,1,0,h,base,8192,0};
    gultall_fs_truncate_desc trunc={40,1,0,h,0};
    gultall_fs_metadata m; gultall_fs_metadata_desc stat={40,1,0,h,PTR(&m)};
    unsigned short_writes=0, completed=0;
    for (unsigned budget=0;budget<40;++budget) {
        check(gultall_fs_truncate(PTR(&trunc))==0);
        control(1,budget); int64_t n=gultall_fs_write(PTR(&io)); control(2,0);
        check(n==-12 || (n>0 && n<=8192));
        check(gultall_fs_stat(PTR(&stat))==0 && m.bytes==(n>0?(uint64_t)n:0));
        if (n==8192) { completed=1; break; }
        if (n>0) {
            ++short_writes; io.offset=n; io.buffer=base+n; io.bytes=8192-n;
            check(gultall_fs_write(PTR(&io))==(int64_t)io.bytes);
            io.offset=0; io.buffer=base; io.bytes=8192;
        }
    }
    check(short_writes>0 && completed);
    control(5,0); /* All actual free frames held; descriptor is already resident. */
    check(gultall_fs_truncate(PTR(&trunc))==0);
    check(gultall_handle_close(h)==0);
    control(6,0);
    check(PATH(34,"/tmp/failure-data",0)==0 && gultall_release(base,8192)==0);
    REPORT("M9C_TEST failures PASS create-rollback=1 radix=1 short-write=1 retry=1 zero-free=1 exact=1\n");
    control(0,0);

    return 0;
}
