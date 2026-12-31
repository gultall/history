#include "fs_support.h"
static void require(int condition, unsigned line) {
    if (condition) return;
    char message[] = "M9C race assertion failed at line 0000\n";
    for (unsigned i = sizeof(message) - 3; i > sizeof(message) - 7; --i) {
        message[i] = '0' + line % 10;
        line /= 10;
    }
    gultall_console_write(PTR(message), sizeof(message) - 1);
    fail();
}
#define CHECK(condition) require((condition), __LINE__)
THREAD_ENTRY(worker) {
    uint64_t *state=(void *)argument;
    if (state[0]==0) {
        control(9,13); char out[8];
        gultall_fs_io_desc io={56,1,0,state[1],PTR(out),8,0};
        CHECK(gultall_fs_read(PTR(&io))==8 && out[0]=='p');
    } else if (state[0]==1) {
        control(9,14);
        int64_t h=OPEN("data",0,9); CHECK(h>0);
        gultall_fs_metadata m;
        gultall_fs_metadata_desc stat={40,1,0,h,PTR(&m)};
        CHECK(gultall_fs_stat(PTR(&stat))==0 && m.inode==state[1]);
        CHECK(gultall_handle_close(h)==0);
    } else { CHECK(PATH(35,"/mount",0)==0); }
    return 0;
}
int payload_main(const gultall_startup *startup __attribute__((unused))) {
    CHECK(PATH(28,"/tmp/race",0)==0);
    int64_t h=OPEN("/tmp/race/data",1,27); CHECK(h>0);
    gultall_fs_io_desc io={56,1,0,h,PTR("progress"),8,0};
    CHECK(gultall_fs_write(PTR(&io))==8);
    gultall_fs_metadata m; gultall_fs_metadata_desc stat={40,1,0,h,PTR(&m)};
    CHECK(gultall_fs_stat(PTR(&stat))==0);
    uint64_t state[2]={0,h};
    uint64_t child=spawn(worker_entry,PTR(state));
    control(7,13);
    CHECK(gultall_handle_close(h)==0); control(8,0);
    CHECK(gultall_thread_join(child)==0 && gultall_handle_close(child)==0);
    CHECK(PATH(35,"/tmp/race",0)==0);
    state[0]=1; state[1]=m.inode;
    child=spawn(worker_entry,PTR(state)); control(7,14);
    CHECK(PATH(35,"/",0)==0); control(8,0);
    CHECK(gultall_thread_join(child)==0 && gultall_handle_close(child)==0);
    state[0]=2; child=spawn(worker_entry,PTR(state));
    CHECK(gultall_thread_join(child)==0 && gultall_handle_close(child)==0);
    char out[16]; gultall_fs_buffer_desc cwd={40,1,0,PTR(out),sizeof(out)};
    CHECK(gultall_fs_getcwd(PTR(&cwd))==6 && out[1]=='m');
    CHECK(PATH(35,"/",0)==0 && PATH(34,"/tmp/race/data",0)==0 && PATH(34,"/tmp/race",1)==0);
    REPORT("M9C_TEST races PASS pinned-close=1 cwd-snapshot=1 shared-cwd=1 cleanup=1\n");
    control(0,0);

    return 0;
}
