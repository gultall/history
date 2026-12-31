#define PAYLOAD_NORMAL
#include "support.h"
#define PTR(x) ((uint64_t)(x))
static int64_t path_call(uint64_t call, const char *path, uint64_t len, uint64_t flags) {
    gultall_fs_path_desc d = {40,1,flags,PTR(path),len};
    if (call==28) return gultall_fs_mkdir(PTR(&d));
    if (call==34) return gultall_fs_remove(PTR(&d));
    return gultall_fs_chdir(PTR(&d));
}
#define PATH(n,s,f) path_call(n,s,sizeof(s)-1,f)
static int64_t open_file(const char *path, uint64_t len, uint64_t flags, uint64_t rights) {
    gultall_fs_open_desc d = {48,1,flags,PTR(path),len,rights};
    return gultall_fs_open(PTR(&d));
}
#define OPEN(s,f,r) open_file(s,sizeof(s)-1,f,r)
int payload_main(const gultall_startup *startup __attribute__((unused))) {
    check(gultall_expect_grants(startup,0,0,0) || gultall_expect_grants(startup,1,10,4));
    /* Executables are inspectable through the same ordinary filesystem ABI. */
    int64_t binary=OPEN("/bin/shell",0,9); check(binary>0);
    unsigned char magic[4];
    gultall_fs_io_desc executable={56,1,0,binary,PTR(magic),4,0};
    check(gultall_fs_read(PTR(&executable))==4);
    check(magic[0]==127 && magic[1]=='E' && magic[2]=='L' && magic[3]=='F');
    check(gultall_handle_close(binary)==0);
    int64_t binaries=OPEN("/bin",2,12); check(binaries>0);
    gultall_fs_entry binary_entry; char binary_name[32];
    gultall_fs_enumerate_desc binaries_list={64,1,0,binaries,0,PTR(binary_name),sizeof(binary_name),PTR(&binary_entry)};
    unsigned found=0;
    while (gultall_fs_enumerate(PTR(&binaries_list))==1) {
        static const char *const names[] = {"shell", "init", "ls"};
        for (unsigned i = 0; i < sizeof(names) / sizeof(names[0]); ++i) {
            uint64_t n = 0;
            while (n < binary_entry.name_bytes && names[i][n] && names[i][n] == binary_name[n])
                ++n;
            if (n == binary_entry.name_bytes && !names[i][n])
                found |= 1u << i;
        }
        binaries_list.cookie=binary_entry.next_cookie;
    }
    check(found==7 && gultall_handle_close(binaries)==0);

    check(PATH(28,"/tmp/c-fs",0)==0);
    check(PATH(35,"/tmp/c-fs",0)==0);
    char out[32];
    gultall_fs_buffer_desc cwd = {40,1,0,PTR(out),sizeof(out)};
    check(gultall_fs_getcwd(PTR(&cwd))==9 && out[0]=='/' && out[8]=='s');
    int64_t h = OPEN("data",1,27); check(h>0);
    int64_t peer = OPEN("/tmp/c-fs/data",0,9); check(peer>h);
    static const char text[] = "gultall";
    const int64_t length = sizeof(text)-1;
    gultall_fs_io_desc io = {56,1,0,h,PTR(text),length,8190};
    check(gultall_fs_write(PTR(&io))==length);
    io.handle=peer; io.buffer=PTR(out); io.bytes=3+length; io.offset=8187;
    check(gultall_fs_read(PTR(&io))==3+length);
    check(out[0]==0 && out[2]==0 && out[3]==text[0] && out[2+length]==text[length-1]);
    gultall_fs_metadata m;
    gultall_fs_metadata_desc stat = {40,1,0,h,PTR(&m)};
    check(gultall_fs_stat(PTR(&stat))==0 && m.bytes==8190+length && m.kind==1);
    uint64_t first_instance=m.instance;
    int64_t dir = OPEN(".",2,12); check(dir>0);
    gultall_fs_entry e;
    gultall_fs_enumerate_desc list = {64,1,0,dir,0,PTR(out),sizeof(out),PTR(&e)};
    unsigned entries=0;
    while (gultall_fs_enumerate(PTR(&list))==1) { list.cookie=e.next_cookie; ++entries; }
    check(entries==3);
    check(PATH(34,"data",0)==0);
    check(OPEN("data",0,1)==-2);
    io.offset=8190; io.bytes=length;
    check(gultall_fs_read(PTR(&io))==length && out[0]==text[0] && out[length-1]==text[length-1]);
    gultall_fs_truncate_desc trunc = {40,1,0,h,2};
    check(gultall_fs_truncate(PTR(&trunc))==0);
    trunc.bytes=8190+length; check(gultall_fs_truncate(PTR(&trunc))==0);
    check(gultall_fs_read(PTR(&io))==length && out[0]==0 && out[length-1]==0);
    check(gultall_handle_close(h)==0 && gultall_handle_close(peer)==0);
    check(gultall_handle_close(dir)==0);
    check(PATH(28,"child",0)==0 && PATH(35,"child",0)==0);
    check(PATH(34,"/tmp/c-fs/child",1)==0);
    check(PATH(34,"/tmp/c-fs",1)==0);
    check(gultall_fs_getcwd(PTR(&cwd))==-2);
    check(PATH(35,"..",0)==0 && gultall_fs_getcwd(PTR(&cwd))==-2);
    check(PATH(28,"/tmp/c-fs",0)==0);
    check(gultall_fs_getcwd(PTR(&cwd))==-2); /* recreation cannot redirect cwd */
    check(PATH(35,"..",0)==0 && gultall_fs_getcwd(PTR(&cwd))==4);
    check(PATH(34,"/tmp/c-fs",1)==0);
    check(PATH(35,"/mount",0)==0);
    h=OPEN("second",1,27); check(h>0); stat.handle=h;
    check(gultall_fs_stat(PTR(&stat))==0 && m.instance!=first_instance);
    check(PATH(35,"..",0)==0 && gultall_fs_getcwd(PTR(&cwd))==1);
    check(PATH(34,"/mount/second",0)==0 && gultall_handle_close(h)==0);
    check(gultall_console_write(PTR("M9C C filesystem PASS\n"),22)==22);

    return 0;
}
