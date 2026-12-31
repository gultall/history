#include "fs_support.h"
int payload_main(const gultall_startup *startup __attribute__((unused))) {
    uint64_t mode=gultall_argument(startup);
    if (mode<2) {
        control(9,mode==0?10:11);
        OPEN("/tmp/cancel",1,27);
        fail();
    } else if (mode<4) {
        int64_t h=OPEN("/tmp/cancel",1,27); check(h>0);
        int64_t base=gultall_allocate(0,4096,3); check(base>0);
        for (unsigned i=0;i<4096;++i) BYTE(base+i)=0x6b;
        gultall_fs_io_desc io={56,1,0,h,base,4096,0};
        if (mode==3) {
            io.bytes=512; check(gultall_fs_write(PTR(&io))==512);
            io.bytes=4096; control(5,0);
        }
        control(9,12); gultall_fs_write(PTR(&io)); fail();
    } else if (mode==4) {
        check(OPEN("/tmp/cancel",0,9)==-2);
    } else {
        int64_t h=OPEN("/tmp/cancel",0,9); check(h>0);
        gultall_fs_metadata m; gultall_fs_metadata_desc stat={40,1,0,h,PTR(&m)};
        check(gultall_fs_stat(PTR(&stat))==0 && m.bytes==(mode==5?0:512));
        if (mode>=6) {
            unsigned char out[512]; gultall_fs_io_desc io={56,1,0,h,PTR(out),512,0};
            check(gultall_fs_read(PTR(&io))==512);
            for (unsigned i=0;i<512;++i) check(out[i]==0x6b);
        }
        check(PATH(34,"/tmp/cancel",0)==0 && gultall_handle_close(h)==0);
    }
    control(0,0);

    return 0;
}
