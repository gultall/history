/* Focused native command integration. Uses only production spawn/VFS/wait APIs. */
#include "commands/common.h"
static void require(bool yes) {
    if(!yes) {
        text("M13A COMMAND PROBE FAIL\n");
        flush();
        gultall_exit_status(99);
    }
}
static unsigned run(const char *name,const char **args,uint64_t count) {
    user_buffer descriptors= {
        0
    },path= {
        0
    };
    require(user_append(&path,"/bin/",5)&&user_append(&path,name,user_strlen(name)));
    gultall_arg a= {
        PTR(name),user_strlen(name)
    };
    require(user_append(&descriptors,&a,sizeof a));
    for(uint64_t i=0;i<count;i++) {
        a=(gultall_arg) {
            PTR(args[i]),user_strlen(args[i])
        };
        require(user_append(&descriptors,&a,sizeof a));
    }
    gultall_spawn_console_desc d={{128,3,0,PTR(path.data),path.length,PTR(descriptors.data),count+1,0,0,0,0},(uint64_t)gultall_console_default(),63,UINT64_MAX,0,0};
    int64_t h=gultall_process_spawn(PTR(&d));
    require(h>0);
    gultall_wait_result result= {
        0
    };
    gultall_wait_desc w= {
        64,1,0,PTR(&h),1,0,PTR(&result),0
    };
    require(gultall_process_wait(PTR(&w))==0);
    require(result.kind==1);
    gultall_handle_close(h);
    user_free(&path);
    user_free(&descriptors);
    return result.status;
}
#define RUN(name,status,...) do { const char *args[]={__VA_ARGS__};require(run(name,args,sizeof args/sizeof *args)==status); } while(0)
static void contents(const char *path,const char *expected) {
    int64_t h=open_path(path,0,9);
    require(h>0);
    gultall_fs_metadata m;
    require(metadata(h,&m)==0&&m.bytes==user_strlen(expected));
    char buf[128];
    require(m.bytes<sizeof buf);
    require(io(29,h,buf,sizeof buf,0)==(int64_t)m.bytes);
    for(uint64_t i=0;i<m.bytes;i++)require(buf[i]==expected[i]);
    gultall_handle_close(h);
}
int payload_main(const gultall_startup *s) {
    (void)s;
    RUN("mkdir",0,"/probe");
    RUN("write",0,"/probe/lines","one\ntwo\nthree");
    RUN("write",0,"/probe/empty","");
    RUN("write",0,"/probe/newline","one\ntwo\n");
    text("M13A HEAD BEGIN\n");
    flush();
    RUN("head",0,"-n","2","/probe/lines");
    text("\nM13A HEAD END\n");
    flush();
    text("M13A TAIL BEGIN\n");
    flush();
    RUN("tail",0,"-n","2","/probe/lines");
    text("\nM13A TAIL END\n");
    flush();
    RUN("head",0,"/probe/empty","/probe/lines");
    RUN("tail",0,"/probe/newline","/probe/empty");
    RUN("tail",0,"-n","1","/probe/newline");
    RUN("wc",0,"/probe/lines","/probe/newline","/probe/empty");
    RUN("wc",0,"-lw","/probe/lines");
    RUN("write",0,"/probe/spaces","a\tb\rc\vd\fe x\n");
    RUN("wc",0,"/probe/spaces");
    RUN("head",0,"-n","0","/probe/lines");
    RUN("tail",0,"-n","0","/probe/lines");
    RUN("head",2,"-n","18446744073709551616","/probe/lines");
    RUN("tail",2,"-f","/probe/lines");
    RUN("cp",0,"/probe/lines","/probe/copy");
    contents("/probe/copy","one\ntwo\nthree");
    RUN("write",0,"/probe/lines","x");
    RUN("cp",0,"/probe/lines","/probe/copy");
    contents("/probe/copy","x");
    RUN("cp",1,"/probe/copy","/probe/./copy");
    contents("/probe/copy","x");
    RUN("write",0,"/probe/long", "longer text");
    RUN("cp",0,"/probe/empty","/probe/long");
    contents("/probe/long","");
    RUN("cmp",0,"/probe/long","/probe/empty");
    RUN("cmp",1,"/probe/long","/probe/lines");
    RUN("cmp",2,"/missing","/probe/empty");
    RUN("cmp",2,"/probe","/probe/empty");
    RUN("write",1,"/dev/nope","x");
    RUN("write",1,"/probe","x");
    RUN("cp",1,"/probe/lines","/dev/nope");
    RUN("rm",1,"/probe");
    RUN("rmdir",1,"/probe");
    RUN("rm",2);
    RUN("mkdir",2);
    RUN("rmdir",2);
    RUN("stat",2);
    RUN("sleep",2,"18446744073709551615");
    RUN("mkdir",0,"/probe/a","/probe/b");
    RUN("rmdir",0,"/probe/a","/probe/b");
    RUN("write",0,"/probe/-x","dash");
    RUN("rm",0,"--","/probe/-x");
    // Transfer/line scanning across multiple buffers and a late first difference.
    int64_t h=destination("/probe/large");
    require(h>0);
    static char block[4096];
    for(unsigned i=0;i<sizeof block;i++)block[i]=(i%80==79)?'\n':'a';
    for(unsigned i=0;i<5;i++)require(io(30,h,block,sizeof block,i*sizeof block)==sizeof block);
    gultall_handle_close(h);
    RUN("cp",0,"/probe/large","/probe/large-copy");
    RUN("cmp",0,"/probe/large","/probe/large-copy");
    h=open_path("/probe/large-copy",0,2);
    require(h>0);
    char z='z';
    require(io(30,h,&z,1,18000)==1);
    gultall_handle_close(h);
    RUN("cmp",1,"/probe/large","/probe/large-copy");
    RUN("wc",0,"/probe/large");
    RUN("tail",0,"-n","1","/probe/large");
    RUN("head",0,"-n","1","/probe/large");
    text("M13A COMMAND PROBE PASS\n");
    return finish(0);
}
