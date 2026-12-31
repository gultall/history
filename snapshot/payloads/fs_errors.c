#include "fs_support.h"

#define check(condition) do { if (!(condition)) { hook(0x1ff, __LINE__); __builtin_trap(); } } while (0)

int payload_main(const gultall_startup *startup __attribute__((unused))) {
    check(gultall_fs_open(0)==-14);
    gultall_fs_open_desc d={48,1,1,PTR("/tmp/errors"),11,27};
    d.size=40; check(gultall_fs_open(PTR(&d))==-22); d.size=48;
    d.version=2; check(gultall_fs_open(PTR(&d))==-22);
    d.version=3; check(gultall_fs_open(PTR(&d))==-22);
    d.version=4; check(gultall_fs_open(PTR(&d))==-22);
    d.version=5; check(gultall_fs_open(PTR(&d))==-22);
    d.version=6; check(gultall_fs_open(PTR(&d))==-22);
    d.version=7; check(gultall_fs_open(PTR(&d))==-95); d.version=1;
    d.flags=UINT64_C(1)<<63; check(gultall_fs_open(PTR(&d))==-95);
    d.flags=GULTALL_FS_NOFOLLOW; check(gultall_fs_open(PTR(&d))==-22); d.flags=1;
    d.rights=4; check(gultall_fs_open(PTR(&d))==-22); d.rights=27;
    int64_t h=gultall_fs_open(PTR(&d)); check(h>0);
    d.flags=0; d.rights=1;
    int64_t reader=gultall_fs_open(PTR(&d)); check(reader>h);
    char out[32]; gultall_fs_io_desc io={56,1,0,reader,PTR(out),8,0};
    check(gultall_fs_write(PTR(&io))==-13);
    io.handle=0; check(gultall_fs_read(PTR(&io))==-9);
    uint64_t mutex=new_mutex(); io.handle=mutex; check(gultall_fs_read(PTR(&io))==-9);
    check(gultall_handle_close(mutex)==0);
    io.handle=h; io.offset=UINT64_MAX; check(gultall_fs_write(PTR(&io))==-75);
    io.offset=0; io.buffer=UINT64_MAX; check(gultall_fs_write(PTR(&io))==-14);
    io.bytes=0; check(gultall_fs_write(PTR(&io))==0); io.bytes=8;
    int64_t base=gultall_allocate(0,4096,3); check(base>0);
    WORD(base)=0x1234;
    io.buffer=base+3584; io.bytes=1024;
    check(gultall_fs_write(PTR(&io))==512); /* second user chunk is unmapped */
    gultall_fs_metadata m={0};
    gultall_fs_metadata_desc stat={40,1,0,h,PTR(&m)};
    check(gultall_fs_stat(PTR(&stat))==0 && m.bytes==512);
    io.buffer=PTR("constant"); io.bytes=8; check(gultall_fs_read(PTR(&io))==-14);
    int64_t demand=gultall_allocate_demand(0,4096,3); check(demand>0);
    io.buffer=demand; check(gultall_fs_read(PTR(&io))==-14);
    BYTE(demand)=0; check(gultall_fs_read(PTR(&io))==8);
    check(gultall_release(demand,4096)==0);
    io.buffer=base+3584; io.bytes=1024;
    /* Grow to force the read's second output chunk, without extra data pages. */
    gultall_fs_truncate_desc trunc={40,1,0,h,1024}; check(gultall_fs_truncate(PTR(&trunc))==0);
    check(gultall_fs_read(PTR(&io))==512);
    /* Descriptor/output aliasing: all live inputs were copied already. */
    stat.output=PTR(&stat); check(gultall_fs_stat(PTR(&stat))==0);
    gultall_fs_buffer_desc cwd={40,1,0,PTR(out),0}; out[0]='X';
    check(gultall_fs_getcwd(PTR(&cwd))==-34 && out[0]=='X');
    cwd.capacity=32; check(gultall_fs_getcwd(PTR(&cwd))==1 && out[0]=='/');
    int64_t dir=OPEN("/",2,12); check(dir>0);
    gultall_fs_entry entry={0};
    gultall_fs_enumerate_desc list={64,1,0,dir,0,PTR(out),0,PTR(&entry)};
    out[0]='X'; check(gultall_fs_enumerate(PTR(&list))==-34 && out[0]=='X');
    list.capacity=32; list.result=PTR(out); check(gultall_fs_enumerate(PTR(&list))==-22);
    list.result=PTR(&list); check(gultall_fs_enumerate(PTR(&list))==1);
    check(OPEN("/",0,1)==-21 && OPEN("/tmp/errors",2,4)==-20);
    check(PATH(35,"/tmp/errors/..",0)==-20);
    check(PATH(34,"/mount",1)==-16);
    check(PATH(28,"/bad\0name",0)==-22);
    check(PATH(28,"/.",0)==-22);
    gultall_publish_desc publish={64,1,0,0,PTR("file"),4,h,0};
    /* No directory authority here, so supply a real boot directory for type rejection. */
    publish.directory=gultall_grant(startup,startup->grant_count-1); /* startup session provided by orchestration */
    check(gultall_object_publish(PTR(&publish))==-9);
    gultall_endpoint_ex_desc endpoint={48,1,0,1,1,1};
    int64_t ep=gultall_endpoint_create_ex(PTR(&endpoint)); check(ep>0);
    gultall_attachment attachment={h,1};
    gultall_send_ex_desc send={64,1,0,ep,0,0,PTR(&attachment),1};
    check(gultall_message_send_ex(PTR(&send))==-95);
    check(gultall_handle_close(ep)==0);
    check(PATH(34,"/tmp/errors",0)==0);
    check(gultall_handle_close(h)==0 && gultall_handle_close(reader)==0 && gultall_handle_close(dir)==0);
    io.handle=h; check(gultall_fs_read(PTR(&io))==-9);
    check(gultall_release(base,4096)==0);
    /* Cross-page descriptors and paths larger than an allocator page. */
    check(PATH(35,"/tmp",0)==0);
    base=gultall_allocate(0,16384,3); check(base>0);
    for (unsigned i=0;i<9000;++i) BYTE(base+i)='n';
    gultall_fs_open_desc *cross=(void *)(base+12280);
    *cross=(gultall_fs_open_desc){48,1,1,base,9000,8};
    h=gultall_fs_open(PTR(cross)); check(h>0);
    check(path_call(34,(void *)base,9000,0)==0 && gultall_handle_close(h)==0);
    check(gultall_release(base,16384)==0);
    check(PATH(35,"/",0)==0);
    control(10,0);
    check(OPEN("/tmp/no-identity",1,8)==-12);
    check(PATH(34,"/tmp/no-identity",0)==-2);
    REPORT("M9C_TEST errors PASS rights=1 handles=1 descriptors=1 pointers=1 alias=1 prefix=1 long-path=9000\n");
    control(0,0);

    return 0;
}
