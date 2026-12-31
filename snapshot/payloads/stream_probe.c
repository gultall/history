// Native C binding coverage. The child writes three independent streams.
#include "lib/gultall.h"
#include <stdbool.h>

#define PTR(value) ((uint64_t)(value))
#define check(condition) do { if(!(condition)) return __LINE__; } while(0)

static int64_t io(bool write, uint64_t handle, void *buffer, uint64_t bytes, uint64_t offset) {
    gultall_fs_io_desc call={56,1,0,handle,PTR(buffer),bytes,offset};
    return write?gultall_fs_write(PTR(&call)):gultall_fs_read(PTR(&call));
}

static bool equal(const char *left,const char *right) {
    while(*left&&*left==*right){left++;right++;}
    return *left==*right;
}

static const char self[]="/tests/stream_probe";

static int64_t spawn_mode(const char *mode,uint64_t mode_bytes,uint64_t input,
                          uint64_t output,uint64_t lender,uint64_t rights) {
    gultall_arg args[]={{PTR(self),sizeof self-1},{PTR(mode),mode_bytes}};
    gultall_spawn_streams_desc spawn={
        .base={.base={.size=sizeof spawn,.version=4,.path=PTR(self),.path_bytes=sizeof self-1,
          .arguments=PTR(args),.argument_count=2,
          .flags=lender?GULTALL_SPAWN_JOB|GULTALL_SPAWN_BACKGROUND:0},
          .foreground=lender,.console_rights=rights,.output_grant=lender?UINT64_MAX:0},
        .stdin_handle=input,.stdout_handle=output,
    };
    return gultall_process_spawn(PTR(&spawn));
}

static bool exited(int64_t child) {
    if(child<=0)return false;
    gultall_wait_result result;
    gultall_wait_desc wait={64,1,0,PTR(&child),1,0,PTR(&result),0};
    bool ok=gultall_process_wait(PTR(&wait))==0&&result.kind==GULTALL_PROCESS_EXITED&&result.status==0;
    return gultall_handle_close(child)==0&&ok;
}

static int64_t sync_stdin(void) {
    gultall_seat_entry entries[4];
    gultall_seat_state sync={.size=sizeof sync,.version=1,.entries=PTR(entries),.entry_capacity=4};
    return gultall_stdin_sync(&sync);
}

static int console_stdin(bool active) {
    unsigned char byte;
    check(gultall_stdin_is_console()==1);
    int64_t read=gultall_stdin_read(&byte,0),sync=sync_stdin();
    check(read==(active?0:-13));
    check(sync==(active?0:-13));
    return 0;
}

static int background_console(void) {
    int failure=console_stdin(false);
    if(failure)return failure;
    check(exited(spawn_mode("peer-bg",7,GULTALL_STREAM_INHERIT,0,0,0)));
    check(gultall_stdout_write("r",1)==1);
    uint64_t until=gultall_monotonic_time()+5000000000;
    int64_t synced;
    do {synced=sync_stdin();} while(synced==-13&&gultall_monotonic_time()<until);
    check(synced==0);
    failure=console_stdin(true);
    if(failure)return failure;
    check(exited(spawn_mode("peer-fg",7,GULTALL_STREAM_INHERIT,0,0,0)));
    return 0;
}

/* These three modes create a full first pipe and an empty second pipe.
 * The middle stage wakes on an ordinary guest file created while stopped. */
static int stop_source(void) {
    unsigned char bytes[256];
    for (unsigned i = 0; i < sizeof bytes; ++i) bytes[i] = (unsigned char)i;
    for (unsigned i = 0; i < 16; ++i)
        check(gultall_stdout_write(bytes, sizeof bytes) == sizeof bytes);
    check(gultall_stderr_write("writer ready\n", 13) == 13);
    check(gultall_stdout_write("!", 1) == 1);
    check(gultall_stderr_write("writer done\n", 12) == 12);
    return 11;
}

static int stop_relay(const char *path) {
    unsigned n = 0;
    while (path[n] != 0) ++n;
    gultall_fs_open_desc open = {48, 1, 0, PTR(path), n, GULTALL_FS_METADATA};
    check(gultall_stderr_write("relay ready\n", 12) == 12);
    for (;;) {
        int64_t handle = gultall_fs_open(PTR(&open));
        if (handle > 0) {
            check(gultall_handle_close(handle) == 0);
            break;
        }
        check(handle == -2);
        gultall_wait_result result;
        gultall_wait_desc wait = {64, 1, GULTALL_WAIT_FINITE_DEADLINE, 0, 0,
            gultall_monotonic_time() + 10000000, PTR(&result), 0};
        check(gultall_process_wait(PTR(&wait)) == -110);
    }
    unsigned char bytes[256];
    int64_t count;
    while ((count = gultall_stdin_read(bytes, sizeof bytes)) > 0)
        check(gultall_stdout_write(bytes, count) == count);
    check(count == 0);
    check(gultall_stderr_write("relay done\n", 11) == 11);
    return 12;
}

static int stop_sink(void) {
    unsigned char bytes[256];
    unsigned total = 0;
    int64_t count;
    check(gultall_stderr_write("reader ready\n", 13) == 13);
    while ((count = gultall_stdin_read(bytes, sizeof bytes)) > 0) {
        for (int64_t i = 0; i < count; ++i, ++total) {
            check(total <= 4096);
            check(bytes[i] == (total == 4096 ? '!' : (unsigned char)total));
        }
    }
    check(count == 0 && total == 4097);
    check(gultall_stdout_write("reader done\n", 12) == 12);
    return 37;
}

static int64_t open_at(const char *path, uint64_t flags, uint64_t rights) {
    uint64_t size = 0;
    while (path[size]) ++size;
    gultall_fs_open_desc desc = {48, 1, flags, PTR(path), size, rights};
    return gultall_fs_open(PTR(&desc));
}

static int append_probe(const char *scratch, const char *path) {
    const uint64_t rights = GULTALL_FS_READ | GULTALL_FS_WRITE;
    check(open_at(scratch, GULTALL_FS_TEMPORARY, GULTALL_FS_READ) == -22);
    check(open_at(scratch, GULTALL_FS_TEMPORARY, rights | GULTALL_FS_CONTROL) == -22);
    int64_t first = open_at(scratch, GULTALL_FS_TEMPORARY, rights);
    int64_t second = open_at(scratch, GULTALL_FS_TEMPORARY, rights);
    check(first > 0 && second > 0 && first != second);
    char bytes[4] = {0};
    check(io(true, first, "xy", 2, 0) == 2);
    check(io(false, second, bytes, sizeof bytes, 0) == 0);
    check(io(false, first, bytes, sizeof bytes, 0) == 2 && equal(bytes, "xy"));
    check(gultall_handle_close(first) == 0 && gultall_handle_close(second) == 0);

    check(open_at(path, GULTALL_FS_APPEND, GULTALL_FS_READ) == -22);
    first = open_at(path, GULTALL_FS_CREATE | GULTALL_FS_APPEND, rights);
    check(first > 0);
    second = open_at(path, GULTALL_FS_APPEND, rights);
    check(second > 0);
    check(open_at(path, GULTALL_FS_TEMPORARY, rights) == -20);
    check(io(true, first, "x", 1, 1) == -22);
    check(io(true, first, "ab", 2, 0) == 2);
    check(io(true, second, "c", 1, 0) == 1);
    check(io(false, first, bytes, sizeof bytes, 0) == 3 && equal(bytes, "abc"));
    check(gultall_handle_close(first) == 0 && gultall_handle_close(second) == 0);
    check(gultall_stdout_write("M31H native files PASS\n", 23) == 23);
    return 0;
}

int payload_main(const gultall_startup *startup) {
    const char *const *argv=(const void*)startup->argv;
    unsigned char bytes[256];
    if (startup->argc == 4 && equal(argv[1], "append-probe")) return append_probe(argv[2], argv[3]);
    if (startup->argc >= 2 && equal(argv[1], "args")) {
        for (uint64_t i = 2; i < startup->argc; ++i) {
            check(gultall_stdout_write("<", 1) == 1);
            for (const char *at = argv[i]; *at; ++at)
                check(gultall_stdout_write(at, 1) == 1);
            check(gultall_stdout_write(">\n", 2) == 2);
        }
        return 0;
    }
    if (startup->argc == 2 && equal(argv[1], "both")) {
        check(gultall_stdout_write("out\n", 4) == 4);
        check(gultall_stderr_write("err\n", 4) == 4);
        return 0;
    }
    if (startup->argc == 2 && equal(argv[1], "many")) {
        for (unsigned i = 0; i < sizeof bytes; ++i) bytes[i] = 'x';
        for (unsigned i = 0; i < 20; ++i)
            check(gultall_stdout_write(bytes, sizeof bytes) == sizeof bytes);
        check(gultall_stdout_write("\n\n", 2) == 2);
        return 0;
    }
    if (startup->argc == 2 && equal(argv[1], "nul")) {
        check(gultall_stdout_write("\0", 1) == 1);
        return 0;
    }
    if (startup->argc == 3 && equal(argv[1], "relay")) return stop_relay(argv[2]);
    if(startup->argc==2&&equal(argv[1],"child")) {
        check(gultall_stdin_read(bytes,sizeof bytes)==3);
        check(bytes[0]=='i'&&bytes[1]=='n'&&bytes[2]=='\n');
        check(gultall_stdin_read(bytes,sizeof bytes)==0);
        check(gultall_stdout_write("out",3)==3);
        check(gultall_stderr_write("err",3)==3);
        return 0;
    }
    if(startup->argc==2) {
        if (equal(argv[1], "source")) return stop_source();
        if (equal(argv[1], "sink")) return stop_sink();
        if(equal(argv[1],"console-bg"))return background_console();
        if(equal(argv[1],"peer-bg"))return console_stdin(false);
        if(equal(argv[1],"peer-fg"))return console_stdin(true);
        if(equal(argv[1],"pipe-bg")||equal(argv[1],"file-bg")) {
            check(gultall_stdin_is_console()==0);
            check(sync_stdin()==-25);
            check(gultall_stdin_read(bytes,1)==1);
            check(bytes[0]==(equal(argv[1],"pipe-bg")?'p':0x7f));
            return 0;
        }
        if(equal(argv[1],"no-read")) {
            check(gultall_stdin_is_console()==-13);
            check(gultall_stdin_read(bytes,0)==-13&&sync_stdin()==-13);
            return 0;
        }
        return 2;
    }

    gultall_pipe_ends ends;
    check(gultall_pipe_create((void*)1)==-14);
    check(gultall_pipe_create(&ends)==0);
    check(io(false,ends.write,bytes,1,0)==-9);
    check(io(true,ends.read,bytes,1,0)==-9);
    check(io(false,ends.read,bytes,1,1)==-29);
    check(io(false,ends.read,bytes,0,0)==0);
    for(unsigned i=0;i<sizeof bytes;i++)bytes[i]=(unsigned char)i;
    for(unsigned i=0;i<16;i++)check(io(true,ends.write,bytes,sizeof bytes,0)==sizeof bytes);
    check(io(false,ends.read,(void*)1,sizeof bytes,0)==-14);
    check(io(false,ends.read,bytes,17,0)==17);
    check(io(true,ends.write,bytes,17,0)==17);
    check(gultall_handle_close(ends.write)==0);
    for(unsigned i=0;i<16;i++) {
        check(io(false,ends.read,bytes,sizeof bytes,0)==sizeof bytes);
        for(unsigned j=0;j<sizeof bytes;j++)check(bytes[j]==(unsigned char)(j+17));
    }
    check(io(false,ends.read,bytes,1,0)==0);
    check(gultall_handle_close(ends.read)==0);
    check(gultall_pipe_create(&ends)==0);
    check(gultall_handle_close(ends.read)==0);
    check(io(true,ends.write,bytes,1,0)==-32);
    check(gultall_handle_close(ends.write)==0);

    gultall_pipe_ends in,out,err;
    check(gultall_pipe_create(&in)==0);
    check(gultall_pipe_create(&out)==0);
    check(gultall_pipe_create(&err)==0);
    gultall_arg args[]={{PTR(self),sizeof self-1},{PTR("child"),5}};
    gultall_spawn_streams_desc spawn={
        .base={.base={.size=sizeof spawn,.version=4,.path=PTR(self),.path_bytes=sizeof self-1,
          .arguments=PTR(args),.argument_count=2}},
        .stdin_handle=in.read,.stdout_handle=out.write,.stderr_handle=err.write,
    };
    spawn.stdin_handle=in.write;
    check(gultall_process_spawn(PTR(&spawn))==-9);
    spawn.stdin_handle=in.read;
    int64_t child=gultall_process_spawn(PTR(&spawn));
    check(child>0);
    check(gultall_handle_close(in.read)==0);
    check(gultall_handle_close(out.write)==0);
    check(gultall_handle_close(err.write)==0);
    bytes[0]='i';bytes[1]='n';bytes[2]='\n';
    check(io(true,in.write,bytes,3,0)==3);
    check(gultall_handle_close(in.write)==0);
    check(io(false,out.read,bytes,sizeof bytes,0)==3);
    check(bytes[0]=='o'&&bytes[1]=='u'&&bytes[2]=='t');
    check(io(false,err.read,bytes,sizeof bytes,0)==3);
    check(bytes[0]=='e'&&bytes[1]=='r'&&bytes[2]=='r');
    check(io(false,out.read,bytes,sizeof bytes,0)==0);
    check(io(false,err.read,bytes,sizeof bytes,0)==0);
    gultall_wait_result result;
    gultall_wait_desc wait={64,1,0,PTR(&child),1,0,PTR(&result),0};
    check(gultall_process_wait(PTR(&wait))==0);
    check(result.kind==GULTALL_PROCESS_EXITED&&result.status==0);
    check(gultall_handle_close(child)==0);
    check(gultall_handle_close(out.read)==0);
    check(gultall_handle_close(err.read)==0);

    uint64_t lender=gultall_console_input(startup);
    check(lender!=0);
    uint64_t rights=GULTALL_CONSOLE_READ|GULTALL_CONSOLE_WRITE;
    check(gultall_pipe_create(&out)==0);
    child=spawn_mode("console-bg",10,GULTALL_STREAM_INHERIT,out.write,lender,rights);
    check(child>0&&gultall_handle_close(out.write)==0);
    check(io(false,out.read,bytes,1,0)==1&&bytes[0]=='r');
    int64_t controller=gultall_console_session(6,child,0,0);
    check(controller>0&&gultall_console_session(32,controller,0,0)==0);
    check(exited(child));
    check(gultall_handle_close(controller)==0&&gultall_handle_close(out.read)==0);
    check(console_stdin(true)==0);

    check(gultall_pipe_create(&in)==0);
    child=spawn_mode("pipe-bg",7,in.read,0,lender,GULTALL_CONSOLE_WRITE);
    check(child>0&&gultall_handle_close(in.read)==0);
    check(io(true,in.write,"p",1,0)==1&&gultall_handle_close(in.write)==0);
    check(exited(child));
    gultall_fs_open_desc open={sizeof open,1,0,PTR(self),sizeof self-1,1};
    int64_t file=gultall_fs_open(PTR(&open));
    check(file>0);
    child=spawn_mode("file-bg",7,file,0,lender,GULTALL_CONSOLE_WRITE);
    check(gultall_handle_close(file)==0&&exited(child));
    check(exited(spawn_mode("no-read",7,GULTALL_STREAM_INHERIT,0,lender,GULTALL_CONSOLE_WRITE)));
    static const char passed[]="M31D native streams PASS\n";
    check(gultall_stdout_write(passed,sizeof passed-1)==sizeof passed-1);
    return 0;
}
