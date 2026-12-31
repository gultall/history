#include "fs_support.h"
#include "user_memory.h"
#undef check
#define check(c) do {if(!(c)){hook(0x1ff,__LINE__);__builtin_trap();}}while(0)
void *memset(void *dst,int value,__SIZE_TYPE__ n){unsigned char *p=dst;while(n--)*p++=(unsigned char)value;return dst;}
static uint64_t ctl(uint64_t cmd,uint64_t value){return gultall_raw(0x150,cmd,value,0);}
static int64_t launch(const char *mode,gultall_attachment *grants,uint64_t count){
    gultall_arg args[]={{PTR("process_probe"),13},{PTR("child"),5},{PTR(mode),user_strlen(mode)}};
    gultall_spawn_environment_desc d={88,2,0,PTR("/tests/process_probe"),20,PTR(args),3,PTR(grants),count,0,0};
    return gultall_process_spawn(PTR(&d));
}
static gultall_wait_result completed(uint64_t h){
    gultall_wait_result r={0};gultall_wait_desc d={64,1,0,PTR(&h),1,0,PTR(&r),0};
    check(gultall_process_wait(PTR(&d))==0 && r.size==64 && r.version==1 && r.kind==1 && r.status==17 && r.reserved==0);return r;
}
static void shebang_allocation_sweep(uint64_t mutex) {
    const char path[] = "/mount/shebang-probe";
    const char script[] = "#! /tests/process_probe one   option\r\n";
    int64_t file = OPEN(path, GULTALL_FS_CREATE, GULTALL_FS_WRITE);
    check(file > 0);
    gultall_fs_io_desc write = {56, 1, 0, file, PTR(script), sizeof script - 1, 0};
    check(gultall_fs_write(PTR(&write)) == sizeof script - 1 && gultall_handle_close(file) == 0);

    gultall_spawn_environment_desc spawn = {sizeof spawn, 2, 0, PTR(path), sizeof path - 1, 0, 0, 0, 0, 0, 0};
    int64_t handle = gultall_process_spawn(PTR(&spawn));
    check(handle > 0);
    completed(handle);
    check(gultall_handle_close(handle) == 0);

    gultall_arg args[] = {{PTR("discarded"), 9}, {0, 0}, {PTR("two words"), 9}};
    gultall_attachment grant = {mutex, 6};
    spawn.arguments = PTR(args);
    spawn.argument_count = sizeof args / sizeof args[0];
    spawn.grants = PTR(&grant);
    spawn.grant_count = 1;
    ctl(2, 0);
    ctl(3, 0);
    for (uint64_t site = 0;; ++site) {
        uint64_t entries = ctl(6, 0);
        ctl(1, site);
        handle = gultall_process_spawn(PTR(&spawn));
        ctl(2, 0);
        if (handle > 0) {
            completed(handle);
            check(gultall_handle_close(handle) == 0 && ctl(6, 0) == entries + 1);
            ctl(4, 0);
            break;
        }
        check(handle == -12 && ctl(6, 0) == entries);
        ctl(4, 0);
    }
    check(PATH(34, path, 0) == 0);
    REPORT("M31E shebang argv, grant and allocation rollback PASS exact=1\n");
}
/* Exercise an ordinary shell child and a pipeline stage with each combination
 * of standard capabilities. A single byte on each output also checks identity. */
static int script_stream_child(const char *mode, bool stage) {
    unsigned mask = *mode ? (unsigned)(*mode - '0') : 0;
    char byte;
    if (stage) {
        check(gultall_stdin_read(&byte, 1) == 0);
    } else if (mask & 1) {
        check(gultall_stdin_read(&byte, 1) == 1 && byte == 'i');
    } else {
        check(gultall_stdin_is_console() == -13);
    }
    check(gultall_stdout_write("o", 1) == ((mask & 2) ? 1 : -13));
    check(gultall_stderr_write("e", 1) == ((mask & 4) ? 1 : -13));

    /* The original required-inheritance selector still rejects missing authority. */
    if (mask == 0 && !stage) {
        static const char path[] = "/bin/true";
        gultall_spawn_streams_desc spawn = {
            .base.base = {.size=sizeof spawn, .version=4, .path=PTR(path), .path_bytes=sizeof path-1},
        };
        spawn.stderr_handle = GULTALL_STREAM_INHERIT;
        check(gultall_process_spawn(PTR(&spawn)) == -13);
    }
    return 0;
}

static void create_script(const char *path, const char *body) {
    int64_t file = open_file(path, user_strlen(path), GULTALL_FS_CREATE, GULTALL_FS_WRITE);
    check(file > 0);
    gultall_fs_io_desc write = {56, 1, 0, file, PTR(body), user_strlen(body), 0};
    check(gultall_fs_write(PTR(&write)) == (int64_t)write.bytes && gultall_handle_close(file) == 0);
}

static void script_status(int64_t child, unsigned expected) {
    check(child > 0);
    gultall_wait_result result;
    gultall_wait_desc wait = {64, 1, 0, PTR(&child), 1, 0, PTR(&result), 0};
    check(gultall_process_wait(PTR(&wait)) == 0 && result.kind == GULTALL_PROCESS_EXITED);
    check(result.status == expected && gultall_handle_close(child) == 0);
}

static void script_streams(void) {
    static const char path[] = "/mount/stream-script";
    create_script(path, "#!/bin/shell\n"
                        "/tests/process_probe streams \"$1\" direct || exit 41\n"
                        "/bin/true | /tests/process_probe streams \"$1\" stage\n");
    for (unsigned mask = 0; mask < 8; ++mask) {
        char mode = (char)('0' + mask);
        gultall_arg args[] = {{PTR(path), sizeof path-1}, {PTR(&mode), 1}};
        gultall_spawn_streams_desc spawn = {
            .base.base = {.size=sizeof spawn, .version=4, .path=PTR(path), .path_bytes=sizeof path-1,
                          .arguments=PTR(args), .argument_count=2},
        };
        gultall_pipe_ends pipes[3];
        for (unsigned i = 0; i < 3; ++i)
            if (mask & (1u << i)) check(gultall_pipe_create(&pipes[i]) == 0);
        if (mask & 1) {
            gultall_fs_io_desc write = {56, 1, 0, pipes[0].write, PTR("i"), 1, 0};
            check(gultall_fs_write(PTR(&write)) == 1 && gultall_handle_close(pipes[0].write) == 0);
            spawn.stdin_handle = pipes[0].read;
        }
        if (mask & 2) spawn.stdout_handle = pipes[1].write;
        if (mask & 4) spawn.stderr_handle = pipes[2].write;
        if (mask == 0) {
            /* The environment-only descriptor also permits zero original arguments. */
            gultall_spawn_environment_desc plain = {sizeof plain, 2, 0, PTR(path), sizeof path-1, 0, 0, 0, 0, 0, 0};
            script_status(gultall_process_spawn(PTR(&plain)), 0);
        } else {
            script_status(gultall_process_spawn(PTR(&spawn)), 0);
        }
        if (mask & 1) check(gultall_handle_close(pipes[0].read) == 0);
        for (unsigned i = 1; i < 3; ++i) {
            if (!(mask & (1u << i))) continue;
            check(gultall_handle_close(pipes[i].write) == 0);
            char bytes[2], expected = i == 1 ? 'o' : 'e';
            gultall_fs_io_desc read = {56, 1, 0, pipes[i].read, PTR(bytes), sizeof bytes, 0};
            check(gultall_fs_read(PTR(&read)) == 2 && bytes[0] == expected && bytes[1] == expected);
            check(gultall_fs_read(PTR(&read)) == 0 && gultall_handle_close(pipes[i].read) == 0);
        }
    }
    check(PATH(34, path, 0) == 0);
    REPORT("M31E shell peer and pipeline stream combinations PASS\n");
}
static void script_syntax_status(void) {
    static const char path[] = "/mount/syntax-script";
    create_script(path, "#!/bin/shell\necho \"unfinished\n");
    gultall_spawn_environment_desc plain = {sizeof plain, 2, 0, PTR(path), sizeof path-1, 0, 0, 0, 0, 0, 0};
    script_status(gultall_process_spawn(PTR(&plain)), 2);

    gultall_pipe_ends diagnostic;
    check(gultall_pipe_create(&diagnostic) == 0);
    gultall_spawn_streams_desc spawn = {
        .base.base = {.size=sizeof spawn, .version=4, .path=PTR(path), .path_bytes=sizeof path-1},
        .stderr_handle = diagnostic.write,
    };
    script_status(gultall_process_spawn(PTR(&spawn)), 2);
    static const char expected[] = "shell: /mount/syntax-script:2: unclosed quote at byte 5\n";
    char bytes[sizeof expected] = {0};
    gultall_fs_io_desc read = {56, 1, 0, diagnostic.read, PTR(bytes), sizeof bytes, 0};
    check(gultall_fs_read(PTR(&read)) == sizeof expected-1 && user_equal(bytes, expected));
    check(gultall_handle_close(diagnostic.read) == 0);
    /* A present stderr can fail mid-report as well. */
    script_status(gultall_process_spawn(PTR(&spawn)), 2);
    check(gultall_handle_close(diagnostic.write) == 0 && PATH(34, path, 0) == 0);
    REPORT("M31E script syntax status and diagnostic delivery PASS\n");
}
static void pipe_allocation_sweep(void) {
    ctl(2,0);
    ctl(3,0);
    for(uint64_t site=0;;site++) {
        gultall_pipe_ends ends={UINT64_MAX,UINT64_MAX};
        ctl(1,site);
        int64_t result=gultall_pipe_create(&ends);
        ctl(2,0);
        if(result==0) {
            check(ends.read!=ends.write);
            check(gultall_handle_close(ends.read)==0);
            check(gultall_handle_close(ends.write)==0);
            ctl(4,0);
            break;
        }
        check(result==-12&&ends.read==UINT64_MAX&&ends.write==UINT64_MAX);
        ctl(4,0);
    }
    check(gultall_pipe_create((void*)1)==-14);
    ctl(4,0);
    REPORT("M31D pipe creation allocation rollback PASS exact=1\n");
}
static void job_allocation_sweep(void) {
    const char path[]="/tests/process_probe";
    gultall_arg args[]={{PTR("process_probe"),13},{PTR("child"),5},{PTR("job"),3}};
    int64_t host=gultall_console_session(GULTALL_CONSOLE_HOST_CREATE,0,gultall_console_geometry(40,10),0);
    check(host>0);
    int64_t root=gultall_console_session(2,host,0,63);
    check(root>0);
    const uint64_t flags[]={GULTALL_SPAWN_JOB,GULTALL_SPAWN_JOB|GULTALL_SPAWN_BACKGROUND};
    ctl(3,0);
    for(unsigned mode=0;mode<sizeof flags/sizeof flags[0];++mode) {
        gultall_spawn_console_desc desc={
            {128,3,flags[mode],PTR(path),sizeof path-1,PTR(args),3,0,0,0,0},
            root,63,UINT64_MAX,0,0
        };
        for(uint64_t sites=0;;++sites) {
            uint64_t before=ctl(6,0);
            ctl(1,sites);
            int64_t h=gultall_process_spawn(PTR(&desc));
            if(h>0) {
                // The shell's indefinite wait and immediate poll must work
                // with no further allocation, even before the child exits.
                ctl(1,0);
                gultall_wait_result result;
                gultall_wait_desc poll={64,1,GULTALL_WAIT_FINITE_DEADLINE,PTR(&h),1,0,PTR(&result),0};
                int64_t observed=gultall_process_wait(PTR(&poll));
                check(observed==-110 || (observed==0 && result.status==17));
                completed(h);
                ctl(2,0);
                int64_t controller=gultall_console_session(6,h,0,0);
                check(controller>0 && gultall_handle_close(controller)==0 && gultall_handle_close(h)==0);
                ctl(4,0);
                check(sites>20 && gultall_console_session(5,root,0,0)==1);
                break;
            }
            ctl(2,0);
            ctl(4,0);
            check(h==-12 && ctl(6,0)==before && gultall_console_session(5,root,0,0)==1);
        }
    }
    check(gultall_handle_close(host)==0 && gultall_handle_close(root)==0);
    REPORT("M31C job launch allocation rollback and allocation-free wait PASS\n");
}
// Three independently observable live descendants and one interleaved normal
// exit exercise removal from the middle of an open job as well as the batch.
enum { FAMILY_MEMBERS = 3, READY_SEM = FAMILY_MEMBERS, CONTINUE_SEM, RETIRE_SEM, BLOCK_SEM, LEADER_MUTEX, FAMILY_GRANTS };

static int64_t launch_job(uint64_t root, const char *mode,
                          gultall_attachment *grants, uint64_t count) {
    const char path[] = "/tests/process_probe";
    gultall_arg args[] = {{PTR(path), sizeof path - 1}, {PTR("child"), 5},
                        {PTR(mode), user_strlen(mode)}};
    gultall_spawn_console_desc desc = {
        {128, 3, GULTALL_SPAWN_JOB, PTR(path), sizeof path - 1, PTR(args), 3,
         PTR(grants), count, 0, 0}, root, 63, UINT64_MAX, 0, 0
    };
    return gultall_process_spawn(PTR(&desc));
}

static int family_leader(const gultall_startup *s) {
    check(s->grant_count == FAMILY_GRANTS);
    check(gultall_mutex_lock(gultall_grant(s, LEADER_MUTEX)) == 0);
    const uint64_t ready = gultall_grant(s, READY_SEM);
    const uint64_t go = gultall_grant(s, CONTINUE_SEM);
    uint64_t retiring = 0;
    for (unsigned i = 0; i < FAMILY_MEMBERS; ++i) {
        gultall_attachment grants[] = {{gultall_grant(s, i), 6}, {ready, 4},
                                     {gultall_grant(s, BLOCK_SEM), 2}};
        check(launch("family-holder", grants, 3) > 0);
        if (i == 0) {
            gultall_attachment retire = {gultall_grant(s, RETIRE_SEM), 2};
            int64_t handle = launch("family-retire", &retire, 1);
            check(handle > 0);
            retiring = handle;
        }
    }
    check(gultall_semaphore_release(gultall_grant(s, RETIRE_SEM)) == 0);
    completed(retiring);
    check(gultall_semaphore_release(ready) == 0);
    check(gultall_semaphore_acquire(go) == 0);
    // The worker is paused after the keyboard selected and closed this job.
    check(launch("empty", 0, 0) == -125);
    check(launch_job(gultall_console_input(s), "job", 0, 0) == -125);
    check(gultall_semaphore_release(ready) == 0);
    return 77;
}

static uint64_t family_semaphore(void) {
    gultall_semaphore_desc desc = {40, 1, 0, 0, FAMILY_GRANTS + 1};
    int64_t handle = gultall_semaphore_create(PTR(&desc));
    check(handle > 0);
    return (uint64_t)handle;
}

static void job_delivery(void) {
    int64_t host = gultall_console_session(GULTALL_CONSOLE_HOST_CREATE, 0,
                                          gultall_console_geometry(40, 10), 0);
    check(host > 0);
    int64_t root = gultall_console_session(2, host, 0, 63);
    check(root > 0);
    gultall_attachment grants[FAMILY_GRANTS] = {0};
    for (unsigned i = 0; i < FAMILY_MEMBERS; ++i)
        grants[i] = (gultall_attachment){new_mutex(), 6};
    grants[READY_SEM] = (gultall_attachment){family_semaphore(), 4};
    grants[CONTINUE_SEM] = (gultall_attachment){family_semaphore(), 2};
    grants[RETIRE_SEM] = (gultall_attachment){family_semaphore(), 6};
    grants[BLOCK_SEM] = (gultall_attachment){family_semaphore(), 2};
    grants[LEADER_MUTEX] = (gultall_attachment){new_mutex(), 6};
    int64_t child = launch_job(root, "family-leader", grants, FAMILY_GRANTS);
    check(child > 0);
    const uint64_t ready = grants[READY_SEM].handle;
    for (unsigned i = 0; i < FAMILY_MEMBERS + 1; ++i)
        check(gultall_semaphore_acquire(ready) == 0);

    ctl(29, 0);
    check(gultall_console_session(GULTALL_CONSOLE_HOST_KEY, host, gultall_console_key(29, 1), 0) == 0);
    check(gultall_console_session(GULTALL_CONSOLE_HOST_KEY, host, gultall_console_key(46, 1), 0) == 0);
    ctl(30, 0);
    // Input publication and an unrelated process both progress before the
    // worker has cancelled the first member, even on the single-CPU guest.
    check(gultall_console_session(GULTALL_CONSOLE_HOST_KEY, host, gultall_console_key(46, 0), 0) == 0);
    check(gultall_console_session(GULTALL_CONSOLE_HOST_KEY, host, gultall_console_key(29, 0), 0) == 0);
    int64_t independent = launch("empty", 0, 0);
    check(independent > 0);
    completed(independent);
    check(gultall_handle_close(independent) == 0);
    check(gultall_semaphore_release(grants[CONTINUE_SEM].handle) == 0);
    check(gultall_semaphore_acquire(ready) == 0);
    // Abandonment proves the leader exited with 77 before wake delivery.
    check(gultall_mutex_lock(grants[LEADER_MUTEX].handle) == -130);
    ctl(31, 0);
    gultall_wait_result result;
    gultall_wait_desc wait = {64, 1, 0, PTR(&child), 1, 0, PTR(&result), 0};
    check(gultall_process_wait(PTR(&wait)) == 0 && result.kind == GULTALL_PROCESS_TERMINATED &&
          result.detail == GULTALL_PROCESS_JOB_INTERRUPT && result.status == 130);
    for (unsigned i = 0; i < FAMILY_MEMBERS; ++i)
        check(gultall_mutex_lock(grants[i].handle) == -130);
    for (unsigned i = 0; i < FAMILY_GRANTS; ++i)
        check(gultall_handle_close(grants[i].handle) == 0);
    int64_t controller = gultall_console_session(6, child, 0, 0);
    check(controller > 0 && gultall_handle_close(controller) == 0 && gultall_handle_close(child) == 0);
    check(gultall_console_session(5, root, 0, 0) == 1);
    check(gultall_handle_close(root) == 0 && gultall_handle_close(host) == 0);
    REPORT("M31C deferred job delivery, inherited membership and closed admission PASS\n");
}

enum {
    DELEGATION_TARGET, DELEGATION_INHERITED, DELEGATION_NESTED,
    DELEGATION_READY, DELEGATION_EXIT, DELEGATION_BLOCK, DELEGATION_GRANTS
};

static void delegation_grants(const gultall_startup *s, gultall_attachment *grants) {
    check(s->grant_count == DELEGATION_GRANTS);
    for (unsigned i = 0; i < DELEGATION_GRANTS; ++i)
        grants[i] = (gultall_attachment){gultall_grant(s, i), 6};
}

static int delegation_member(const gultall_startup *s, unsigned member, const char *next) {
    gultall_attachment grants[DELEGATION_GRANTS];
    delegation_grants(s, grants);
    check(gultall_mutex_lock(grants[member].handle) == 0);
    if (member == DELEGATION_TARGET) {
        int64_t finished = launch("empty", 0, 0);
        check(finished > 0);
        completed(finished);
        check(gultall_handle_close(finished) == 0);
    }
    if (next) {
        // This process owns the nested request while remaining an ordinary
        // member of the original request's domain.
        if (member == DELEGATION_INHERITED) ctl(32, 0);
        check(launch(next, grants, DELEGATION_GRANTS) > 0);
    }
    check(gultall_semaphore_release(grants[DELEGATION_READY].handle) == 0);
    check(gultall_semaphore_acquire(grants[DELEGATION_BLOCK].handle) == 0);
    fail();
}

static void delegation_wait(gultall_attachment *grants, bool with_job) {
    int64_t client = launch("delegation-client", grants, DELEGATION_GRANTS);
    check(client > 0);
    for (unsigned i = 0; i < DELEGATION_READY; ++i)
        check(gultall_semaphore_acquire(grants[DELEGATION_READY].handle) == 0);
    ctl(33, 0);
    check(gultall_semaphore_release(grants[DELEGATION_EXIT].handle) == 0);
    ctl(34, 0);

    gultall_wait_result result;
    gultall_wait_desc wait = {64, 1, 1, PTR(&client), 1, 0, PTR(&result), 0};
    check(gultall_process_wait(PTR(&wait)) == -110);
    // A sibling in this job needs the same worker for its normal retirement.
    if (with_job) ctl(35, 0);
    int64_t sibling = launch("empty", 0, 0);
    check(sibling > 0);
    completed(sibling);
    check(gultall_handle_close(sibling) == 0);

    if (!with_job) ctl(35, 0);
    wait.flags = 0;
    check(gultall_process_wait(PTR(&wait)) == 0 &&
          result.kind == GULTALL_PROCESS_EXITED && result.status == 37);
    for (unsigned i = 0; i < DELEGATION_READY; ++i)
        check(gultall_mutex_lock(grants[i].handle) == -130);
    check(gultall_handle_close(client) == 0);
}

static void delegation_delivery(void) {
    for (unsigned with_job = 0; with_job < 2; ++with_job) {
        gultall_attachment grants[DELEGATION_GRANTS];
        for (unsigned i = 0; i < DELEGATION_GRANTS; ++i)
            grants[i] = (gultall_attachment){i < DELEGATION_READY ? new_mutex() : family_semaphore(), 6};
        if (with_job) {
            int64_t host = gultall_console_session(GULTALL_CONSOLE_HOST_CREATE, 0,
                                                    gultall_console_geometry(40, 10), 0);
            check(host > 0);
            int64_t root = gultall_console_session(2, host, 0, 63);
            check(root > 0);
            int64_t lender = launch_job(root, "delegation-lender", grants, DELEGATION_GRANTS);
            check(lender > 0);
            completed(lender);
            int64_t controller = gultall_console_session(6, lender, 0, 0);
            check(controller > 0 && gultall_handle_close(controller) == 0);
            check(gultall_handle_close(lender) == 0 && gultall_handle_close(root) == 0 &&
                  gultall_handle_close(host) == 0);
        } else {
            delegation_wait(grants, false);
        }
        for (unsigned i = 0; i < DELEGATION_GRANTS; ++i)
            check(gultall_handle_close(grants[i].handle) == 0);
    }
    REPORT("M37A client-bound nested delegation cancellation and completion PASS\n");
}

static int64_t launch_io(const char *mode, uint64_t root, uint64_t flags,
                         uint64_t input, uint64_t output, uint64_t error) {
    const char path[] = "/tests/process_probe";
    gultall_arg args[] = {{PTR(path), sizeof path - 1}, {PTR("child"), 5},
                            {PTR(mode), user_strlen(mode)}};
    gultall_spawn_streams_desc desc = {
        .base = {
            .base = {sizeof desc, 4, flags, PTR(path), sizeof path - 1, PTR(args), 3, 0, 0, 0, 0},
            .foreground = root,
            .console_rights = root ? 63 : 0,
            .output_grant = root ? UINT64_MAX : 0,
        },
        .stdin_handle = input,
        .stdout_handle = output,
        .stderr_handle = error,
    };
    return gultall_process_spawn(PTR(&desc));
}

static void delegated_io(void) {
    static const char path[] = "/mount/delegated-output";
    int64_t output = OPEN(path, GULTALL_FS_CREATE, GULTALL_FS_READ | GULTALL_FS_WRITE);
    check(output > 0);
    gultall_pipe_ends input, error;
    check(gultall_pipe_create(&input) == 0 && gultall_pipe_create(&error) == 0);
    gultall_fs_io_desc write = {56, 1, 0, input.write, PTR("xy"), 2, 0};
    check(gultall_fs_write(PTR(&write)) == 2 && gultall_handle_close(input.write) == 0);
    int64_t client = launch_io("route-pipe-client", 0, 0, input.read, output, error.write);
    check(client > 0);
    check(gultall_handle_close(error.write) == 0 && gultall_handle_close(input.read) == 0);
    script_status(client, 37);

    char bytes[4] = {0};
    gultall_fs_io_desc read = {56, 1, 0, output, PTR(bytes), sizeof bytes, 0};
    check(gultall_fs_read(PTR(&read)) == 3 && user_equal(bytes, "abc"));
    check(gultall_handle_close(output) == 0 && PATH(34, path, 0) == 0);
    read.handle = error.read;
    check(gultall_fs_read(PTR(&read)) == 1 && bytes[0] == 'e');
    check(gultall_fs_read(PTR(&read)) == 0 && gultall_handle_close(error.read) == 0);

    for (unsigned background = 0; background < 2; ++background) {
        int64_t host = gultall_console_session(GULTALL_CONSOLE_HOST_CREATE, 0,
                                                gultall_console_geometry(40, 10), 0);
        check(host > 0);
        int64_t root = gultall_console_session(2, host, 0, 63);
        check(root > 0);
        int64_t leader = launch_io(background ? "route-job-back" : "route-job-front", root,
                                  GULTALL_SPAWN_JOB | (background ? GULTALL_SPAWN_BACKGROUND : 0),
                                  0, 0, 0);
        check(leader > 0);
        int64_t controller = gultall_console_session(6, leader, 0, 0);
        check(controller > 0);
        if (background) {
            check(gultall_console_session(GULTALL_CONSOLE_HOST_WAIT_OUTPUT, host, 0, 0) == 0);
            check(gultall_console_job_foreground(controller) == 0);
        }
        completed(leader);
        check(gultall_handle_close(controller) == 0);
        check(gultall_handle_close(leader) == 0 && gultall_handle_close(root) == 0 &&
              gultall_handle_close(host) == 0);
    }
    REPORT("M37A delegated stream offsets, pipe EOF and foreground/background route PASS\n");
}

static void message(uint64_t h,uint64_t *value,bool send){gultall_message_desc d={48,1,0,h,PTR(value),8};check((send?gultall_message_send(PTR(&d)):gultall_message_receive(PTR(&d)))==8);}
THREAD_ENTRY(final_worker){
    (void)argument;gultall_wait_result result;gultall_wait_desc d={64,1,1,0,0,gultall_monotonic_time()+200000000,PTR(&result),0};
    check(gultall_process_wait(PTR(&d))==-110);return 23;
}
static int child(const gultall_startup *s,const char *mode){
    ctl(5,0);
    if (user_equal(mode, "route-pipe-client")) {
        char byte;
        check(gultall_stdin_read(&byte, 1) == 1 && byte == 'x');
        check(gultall_stdout_write("a", 1) == 1);
        ctl(36, 0);
        int64_t target = launch_io("route-pipe-target", 0, 0, 0, 0, 0);
        check(target > 0 && gultall_console_session(6, target, 0, 0) == -2);
        script_status(target, 37);
        check(gultall_stdout_write("c", 1) == 1);
        return 37;
    }
    if (user_equal(mode, "route-pipe-target")) {
        char byte;
        check(s->version == 4);
        check(s->grant_count == 0 && gultall_console_input(s) == 0 &&
              ((const gultall_startup_console *)s)->console_output == 0);
        check(gultall_stdin_read(&byte, 1) == 1 && byte == 'y');
        check(gultall_stdin_read(&byte, 1) == 0);
        check(gultall_stdout_write("b", 1) == 1 && gultall_stderr_write("e", 1) == 1);
        return 37;
    }
    if (user_equal(mode, "route-job-front") || user_equal(mode, "route-job-back")) {
        int64_t client = launch_io(user_equal(mode, "route-job-back") ? "route-client-back" : "route-client-front",
                                  0, 0, GULTALL_STREAM_INHERIT, GULTALL_STREAM_INHERIT,
                                  GULTALL_STREAM_INHERIT);
        script_status(client, 37);
        return 17;
    }
    if (user_equal(mode, "route-client-front") || user_equal(mode, "route-client-back")) {
        check(gultall_console_input(s) == 0);
        ctl(36, 0);
        int64_t target = launch_io(user_equal(mode, "route-client-back") ? "route-target-back" : "route-target-front",
                                  0, 0, 0, 0, 0);
        check(target > 0 && gultall_console_session(6, target, 0, 0) == -2);
        script_status(target, 37);
        return 37;
    }
    if (user_equal(mode, "route-target-front") || user_equal(mode, "route-target-back")) {
        char byte;
        check(s->version == 4);
        check(s->grant_count == 0 && gultall_console_input(s) > 0 &&
              ((const gultall_startup_console *)s)->console_output > 0);
        int64_t expected = user_equal(mode, "route-target-back") ? -13 : 0;
        check(gultall_stdin_read(&byte, 0) == expected);
        check(gultall_stdout_write("o", 1) == 1 && gultall_stderr_write("e", 1) == 1);
        check(gultall_console_session(4, gultall_console_input(s), 0, 0) == -13);
        if (expected == -13) {
            uint64_t deadline = gultall_monotonic_time() + 2000000000ULL;
            for (;;) {
                int64_t read = gultall_stdin_read(&byte, 0);
                if (read == 0) break;
                check(read == -13 && gultall_monotonic_time() < deadline);
                gultall_wait_result result;
                gultall_wait_desc pause = {64, 1, 1, 0, 0, gultall_monotonic_time() + 1000000,
                                              PTR(&result), 0};
                check(gultall_process_wait(PTR(&pause)) == -110);
            }
        }
        return 37;
    }
    if (user_equal(mode, "delegation-client")) {
        gultall_attachment grants[DELEGATION_GRANTS];
        delegation_grants(s, grants);
        ctl(32, 0);
        check(launch("delegation-target", grants, DELEGATION_GRANTS) > 0);
        check(gultall_semaphore_acquire(grants[DELEGATION_EXIT].handle) == 0);
        return 37;
    }
    if (user_equal(mode, "delegation-target"))
        return delegation_member(s, DELEGATION_TARGET, "delegation-inherited");
    if (user_equal(mode, "delegation-inherited"))
        return delegation_member(s, DELEGATION_INHERITED, "delegation-nested");
    if (user_equal(mode, "delegation-nested"))
        return delegation_member(s, DELEGATION_NESTED, 0);
    if (user_equal(mode, "delegation-lender")) {
        gultall_attachment grants[DELEGATION_GRANTS];
        delegation_grants(s, grants);
        delegation_wait(grants, true);
        return 17;
    }
    if(user_equal(mode,"sweep")){
        check(s->grant_count==300 && s->argc==4);
        const gultall_startup_grant *g=(void*)s->grants;
        check(g[0].type==4 && g[0].rights==2);
        for(unsigned i=1;i<300;i++)check(g[i].type==1 && g[i].rights==6);
        check(user_strlen(((const char**)s->argv)[3])==8193);return 17;
    }
    if(user_equal(mode,"registration")){ctl(16,0);return 17;}
    if(user_equal(mode,"threads")){
        check(s->grant_count==0);spawn(final_worker_entry,0);gultall_thread_exit(17);
    }
    if(user_equal(mode,"strings")){
        check(s->argc==6);const unsigned char **v=(void*)s->argv;check(user_equal((const char*)v[0],"process_probe") && !v[3][0] && v[4][0]==255 && v[4][1]==' ' && v[4][2]=='x' && v[4][3]==0 && v[5][0]==195 && v[5][1]==169 && v[5][2]==0);return 17;
    }
    if(user_equal(mode,"fault")){*(volatile uint64_t*)0=1;__builtin_unreachable();}
    if(user_equal(mode,"delay")){gultall_wait_result r;uint64_t end=gultall_monotonic_time()+200000000;gultall_wait_desc d={64,1,1,0,0,end,PTR(&r),0};check(gultall_process_wait(PTR(&d))==-110);return 17;}
    if (user_equal(mode, "family-leader")) return family_leader(s);
    if (user_equal(mode, "family-retire")) {
        check(gultall_semaphore_acquire(gultall_grant(s, 0)) == 0);
        return 17;
    }
    if (user_equal(mode, "family-holder")) {
        check(gultall_mutex_lock(gultall_grant(s, 0)) == 0);
        check(gultall_semaphore_release(gultall_grant(s, 1)) == 0);
        // The supervisor never releases this semaphore. A parked descendant
        // retains its mutex until the ordinary termination path abandons it.
        check(gultall_semaphore_acquire(gultall_grant(s, 2)) == -125);
        return 1;
    }
    if(user_equal(mode,"job")){check(s->grant_count==0 && gultall_console_input(s)>0);return 17;}
    if(user_equal(mode,"empty")){check(gultall_expect_grants(s,0,0,0));check(gultall_handle_close(1)==-9);return 17;}
    if(user_equal(mode,"many")){
        check(s->grant_count==300 && s->argc==520);
        const gultall_startup_grant *g=(void*)s->grants;
        for(unsigned i=0;i<300;i++){check(g[i].type==1 && g[i].rights==6);check(gultall_mutex_lock(g[i].handle)==0);check(gultall_mutex_unlock(g[i].handle)==0);}
        const char **argv=(void*)s->argv;
        for(unsigned i=3;i<520;i++){check(user_strlen(argv[i])==8193 && argv[i][0]=='z' && argv[i][8192]=='z');}
        return 17;
    }
    if(user_equal(mode,"cwd")){
        check(s->grant_count==0);char path[16]={0};gultall_fs_buffer_desc d={40,1,0,PTR(path),sizeof path};
        check(gultall_fs_getcwd(PTR(&d))==6 && path[0]=='/' && path[1]=='t' && path[2]=='e' && path[3]=='s' && path[4]=='t' && path[5]=='s');return 17;
    }
    if(user_equal(mode,"device_control")){
        check(gultall_expect_grants(s,1,6,34));check(gultall_ioctl(gultall_grant(s,0),1,444)==0);return 17;
    }
    if(user_equal(mode,"closed_mutex")){
        if(!gultall_expect_grants(s,1,1,6))return 127;uint64_t h=gultall_grant(s,0);
        check(gultall_mutex_lock(h)==0 && gultall_mutex_unlock(h)==0);return 17;
    }
    if(user_equal(mode,"closed_endpoint")){
        check(gultall_expect_grants(s,1,4,2));uint64_t value=0;message(gultall_grant(s,0),&value,false);check(value==987);return 17;
    }
    check(user_equal(mode,"objects") && s->grant_count==5);
    const gultall_startup_grant *g=(void*)s->grants;
    check(g[0].type==1 && g[0].rights==6 && g[1].type==3 && g[1].rights==2 && g[2].type==4 && g[2].rights==1 && g[3].type==5 && g[3].rights==1 && g[4].type==6 && g[4].rights==1);
    check(gultall_mutex_lock(g[0].handle)==0 && gultall_mutex_unlock(g[0].handle)==0);
    check(gultall_semaphore_acquire(g[1].handle)==0 && gultall_semaphore_release(g[1].handle)==-13);
    uint64_t value=123456;message(g[2].handle,&value,true);
    gultall_publish_desc pub={64,1,0,g[3].handle,PTR("denied"),6,g[0].handle,6};check(gultall_object_publish(PTR(&pub))==-13);
    gultall_mock_record record={0};gultall_fs_io_desc io={56,1,0,g[4].handle,PTR(&record),16,0};
    check(gultall_fs_read(PTR(&io))==16 && record.value==111);
    check(gultall_ioctl(g[4].handle,1,9)==-13);
    return 17;
}
struct observer {uint64_t h;int64_t result;gultall_wait_result terminal;};
THREAD_ENTRY(observe){struct observer *w=(void*)argument;gultall_wait_desc d={64,1,0,PTR(&w->h),1,0,PTR(&w->terminal),0};w->result=gultall_process_wait(PTR(&d));return 0;}
struct race {uint64_t handle,address;unsigned action;};
THREAD_ENTRY(racer){
    struct race *r=(void*)argument;ctl(11,0);
    if(r->action==3)gultall_exit_status(74);
    if(r->action==5){uint64_t h=ctl(20,0);ctl(21,h);check(gultall_handle_close(h)==0);ctl(12,0);return 0;}
    if(r->action==0)check(gultall_handle_close(r->handle)==0);
    else {check(gultall_release(r->address,4096)==0);if(r->action==2)check(gultall_allocate(0,4096,3)==(int64_t)r->address);}
    ctl(12,0);return 0;
}
static void join_racer(uint64_t h){check(gultall_thread_join(h)==0);check(gultall_handle_close(h)==0);ctl(13,0);}
static void cancellation_parent(uint64_t mode){
    struct race race={.action=3};
    if(mode==3 || mode==5 || mode==7 || mode==8){
        int64_t h=mode==8?0:launch("delay",0,0);check(mode==8 || h>0);if(mode==5)ctl(22,h);
        ctl(10,mode==5?6:5);spawn(racer_entry,PTR(&race));
        if(mode>=7){gultall_wait_result r;gultall_wait_desc d={64,1,1,PTR(&h),mode==8?0:1,gultall_monotonic_time()+10000000000ULL,PTR(&r),0};gultall_process_wait(PTR(&d));}
        else completed(h);fail();
    }
    ctl(10,mode==1?3:4);spawn(racer_entry,PTR(&race));
    if(mode==1)ctl(32,0);
    if(mode==6){
        unsigned char raw[]={255,' ','x'};
        gultall_arg args[]={{PTR("process_probe"),13},{PTR("child"),5},{PTR("strings"),7},{0,0},{PTR(raw),3},{PTR("\xc3\xa9"),2}};
        gultall_spawn_environment_desc d={88,2,0,PTR("/tests/process_probe"),20,PTR(args),6,0,0,0,0};gultall_process_spawn(PTR(&d));
    }else launch("empty",0,0);fail();
}
int payload_main(const gultall_startup *s){
    const char **argv=(void*)s->argv;
    if(s->argc==0){check(s->grant_count==0 && argv[0]==0);return 17;}
    if(s->argc>=3 && user_equal(argv[0],"/tests/process_probe") &&
       user_equal(argv[1],"one   option")) {
        check(s->version==3 && user_equal(argv[2],"/mount/shebang-probe"));
        if(s->argc==5) {
            check(!argv[3][0] && user_equal(argv[4],"two words"));
            check(gultall_expect_grants(s,1,1,6));
        } else {
            check(s->argc==3 && s->grant_count==0);
        }
        check(argv[s->argc]==0);
        ctl(5,0);
        return 17;
    }
    if(s->argc==4 && user_equal(argv[1],"streams"))
        return script_stream_child(argv[2], user_equal(argv[3],"stage"));
    if(s->argc>=3 && user_equal(argv[1],"child"))return child(s,argv[2]);
    if(gultall_argument(s)==4){
        for(unsigned boundary=7;boundary<=11;boundary++){
            ctl(15,boundary);int64_t h=launch("registration",0,0);check(h>0);
            while(ctl(17,h)==ctl(18,0)){
                ctl(15,0);ctl(19,0);completed(h);check(gultall_handle_close(h)==0);
                ctl(15,boundary);h=launch("registration",0,0);check(h>0);
            }
            if(boundary==11){
                gultall_wait_result r; gultall_wait_desc d={64,1,1,PTR(&h),1,0,PTR(&r),0};
                check(gultall_process_wait(PTR(&d))==-110);
            }
            completed(h);completed(h);check(gultall_handle_close(h)==0);
        }
        ctl(15,0);uint64_t pair[2];pair[1]=launch("registration",0,0);pair[0]=launch("registration",0,0);
        check((int64_t)pair[0]>0 && (int64_t)pair[1]>0);
        // Both publications must happen outside condition locks: the reaper
        // cannot publish the second while draining the first one's locked list.
        ctl(22,pair[1]);ctl(15,12);gultall_wait_result r;
        gultall_wait_desc d={64,1,0,PTR(pair),2,0,PTR(&r),0};check(gultall_process_wait(PTR(&d))==0 && r.index==0);ctl(23,0);
        REPORT("M12A controlled simultaneous completions input order PASS\n");
        completed(pair[0]);completed(pair[1]);check(gultall_handle_close(pair[0])==0 && gultall_handle_close(pair[1])==0);
        REPORT("M12A controlled registration before/during/after flag load PASS indefinite=1\n");ctl(0,0);return 0;
    }
    if(gultall_argument(s)>=1 && gultall_argument(s)<=8){cancellation_parent(gultall_argument(s));fail();}
    check(gultall_expect_grants(s,2,5,3));
    check(gultall_process_spawn(0)==-14 && gultall_process_wait(0)==-14);
    check(gultall_power_transition(GULTALL_POWER_SHUTDOWN)==-13);
    check(gultall_power_transition(GULTALL_POWER_REMOUNT_ROOT)==-13);
    gultall_arg args[]={{PTR("process_probe"),13},{PTR("child"),5},{PTR("empty"),5}};
    gultall_spawn_environment_desc d={88,2,0,PTR("/tests/process_probe"),20,PTR(args),3,0,0,0,0};
    d.size=87;check(gultall_process_spawn(PTR(&d))==-22);d.size=88;
    d.argument_count=UINT64_MAX;check(gultall_process_spawn(PTR(&d))==-22);d.argument_count=3;
    char nul[]={'a',0,'b'};args[2]=(gultall_arg){PTR(nul),3};check(gultall_process_spawn(PTR(&d))==-22);args[2]=(gultall_arg){PTR("empty"),5};
    d.path=PTR("/tests/missing");d.path_bytes=14;check(gultall_process_spawn(PTR(&d))==-2);d.path=PTR("/tests/process_probe");d.path_bytes=20;
    int64_t malformed=OPEN("/mount/not-elf",GULTALL_FS_CREATE,11);check(malformed>0);
    gultall_fs_io_desc bad_write={56,1,0,malformed,PTR("bad!"),4,0};check(gultall_fs_write(PTR(&bad_write))==4);
    d.path=PTR("/mount/not-elf");d.path_bytes=sizeof("/mount/not-elf")-1;check(gultall_process_spawn(PTR(&d))==-8);
    check(gultall_handle_close(malformed)==0 && PATH(34,"/mount/not-elf",0)==0);d.path=PTR("/tests/process_probe");d.path_bytes=20;
    uint64_t mutex=new_mutex();gultall_attachment invalid={UINT64_MAX,1};
    check(launch("empty",&invalid,1)==-9);invalid=(gultall_attachment){mutex,8};check(launch("empty",&invalid,1)==-13);
    int64_t h=launch("empty",0,0);check(h>0);gultall_wait_result r=completed(h);check(r.process_id>0);completed(h);check(gultall_handle_close(h)==0);
    d.argument_count=0;d.arguments=0;h=gultall_process_spawn(PTR(&d));check(h>0);completed(h);check(gultall_handle_close(h)==0);
    unsigned char raw[]={255,' ','x'};gultall_arg strings[]={args[0],args[1],{PTR("strings"),7},{0,0},{PTR(raw),3},{PTR("\xc3\xa9"),2}};
    d.arguments=PTR(strings);d.argument_count=6;h=gultall_process_spawn(PTR(&d));check(h>0);completed(h);check(gultall_handle_close(h)==0);d.path=PTR("/tests/process_rust");d.path_bytes=19;
    h=gultall_process_spawn(PTR(&d));check(h>0);completed(h);check(gultall_handle_close(h)==0);
    d.arguments=0;d.argument_count=0;h=gultall_process_spawn(PTR(&d));check(h>0);completed(h);check(gultall_handle_close(h)==0);
    d.path=PTR("/tests/process_probe");d.path_bytes=20;
    int64_t copied=gultall_allocate(0,4096,3);check(copied>0);unsigned char *copy=(void*)(uint64_t)copied;copy[0]=255;copy[1]=' ';copy[2]='x';
    strings[4].address=copied;d.arguments=PTR(strings);d.argument_count=6;
    struct race copied_race={.address=copied,.action=1};ctl(10,3);uint64_t copied_thread=spawn(racer_entry,PTR(&copied_race));
    h=gultall_process_spawn(PTR(&d));join_racer(copied_thread);check(h>0);completed(h);check(gultall_handle_close(h)==0);
    d.arguments=PTR(args);d.argument_count=3;
    check(PATH(35,"/tests",0)==0);args[2]=(gultall_arg){PTR("cwd"),3};d.path=PTR("process_probe");d.path_bytes=13;
    h=gultall_process_spawn(PTR(&d));check(h>0 && PATH(35,"/",0)==0);completed(h);check(gultall_handle_close(h)==0);
    args[2]=(gultall_arg){PTR("empty"),5};d.path=PTR("/tests/process_probe");d.path_bytes=20;
    gultall_wait_desc invalid_wait={64,1,0,PTR(&mutex),1,0,PTR(&r),0};
    check(gultall_process_wait(PTR(&invalid_wait))==-9);
    invalid_wait.flags=2;check(gultall_process_wait(PTR(&invalid_wait))==-22);invalid_wait.flags=0;
    invalid_wait.size=63;check(gultall_process_wait(PTR(&invalid_wait))==-22);invalid_wait.size=64;
    invalid_wait.version=2;check(gultall_process_wait(PTR(&invalid_wait))==-22);invalid_wait.version=1;
    invalid_wait.count=UINT64_MAX;check(gultall_process_wait(PTR(&invalid_wait))==-22);
    invalid_wait.count=0;check(gultall_process_wait(PTR(&invalid_wait))==-22);
    invalid_wait.count=1;invalid_wait.handles=0;check(gultall_process_wait(PTR(&invalid_wait))==-14);
    uint64_t now=gultall_monotonic_time();gultall_wait_desc wd={64,1,1,0,0,now+10000000,PTR(&r),0};check(gultall_process_wait(PTR(&wd))==-110 && gultall_monotonic_time()>=wd.deadline_ns);
    h=launch("delay",0,0);check(h>0);wd=(gultall_wait_desc){64,1,1,PTR(&h),1,0,PTR(&r),0};check(gultall_process_wait(PTR(&wd))==-110);
    struct observer observers[2]={{.h=h},{.h=h}};uint64_t threads[2];for(unsigned i=0;i<2;i++)threads[i]=spawn(observe_entry,PTR(&observers[i]));
    r=completed(h);for(unsigned i=0;i<2;i++){check(gultall_thread_join(threads[i])==0);check(observers[i].result==0 && observers[i].terminal.process_id==r.process_id);gultall_handle_close(threads[i]);}
    user_buffer duplicates={0};for(unsigned i=0;i<600;i++)check(user_append(&duplicates,&h,8));
    gultall_wait_desc duplicate_wait={64,1,1,PTR(duplicates.data),600,0,PTR(&r),0};check(gultall_process_wait(PTR(&duplicate_wait))==0 && r.index==0);user_free(&duplicates);
    wd.deadline_ns=0;check(gultall_process_wait(PTR(&wd))==0);wd.result=0;check(gultall_process_wait(PTR(&wd))==-14);completed(h);
    invalid=(gultall_attachment){h,1};check(launch("empty",&invalid,1)==-95);check(gultall_handle_close(h)==0);
    now=gultall_monotonic_time();h=launch("threads",0,0);check(h>0);
    wd=(gultall_wait_desc){64,1,0,PTR(&h),1,0,PTR(&r),0};check(gultall_process_wait(PTR(&wd))==0 && r.kind==1 && r.status==23 && gultall_monotonic_time()-now>=200000000);check(gultall_handle_close(h)==0);
    gultall_semaphore_desc sd={40,1,0,1,1};int64_t sem=gultall_semaphore_create(PTR(&sd));check(sem>0);
    gultall_endpoint_desc ep={40,1,0,2,8};int64_t endpoint=gultall_endpoint_create(PTR(&ep));check(endpoint>0);
    int64_t closed_endpoint=gultall_endpoint_create(PTR(&ep));check(closed_endpoint>0 && gultall_endpoint_shutdown(closed_endpoint)==0);
    gultall_attachment closed_receive={closed_endpoint,2};check(launch("closed_endpoint",&closed_receive,1)==-32);check(gultall_handle_close(closed_endpoint)==0);
    int64_t device=OPEN("/dev/process-events",0,43),other=OPEN("/dev/process-events",0,43);check(device>0 && other>0);
    check(gultall_ioctl(device,1,111)==0 && gultall_ioctl(device,1,222)==0 && gultall_ioctl(other,1,333)==0);
    gultall_attachment grants[]={{mutex,6},{sem,2},{endpoint,1},{gultall_grant(s,0),1},{device,1}};
    h=launch("objects",grants,5);check(h>0);uint64_t value=0;message(endpoint,&value,false);check(value==123456);completed(h);check(gultall_handle_close(h)==0);
    check(gultall_semaphore_release(sem)==0 && gultall_semaphore_release(sem)==-75);
    gultall_mock_record record;gultall_fs_io_desc io={56,1,0,device,PTR(&record),16,0};check(gultall_fs_read(PTR(&io))==16 && record.value==222);
    io.handle=other;check(gultall_fs_read(PTR(&io))==16 && record.value==333);
    gultall_attachment control_grant={device,34};h=launch("device_control",&control_grant,1);check(h>0);completed(h);check(gultall_handle_close(h)==0);
    gultall_attachment rejected[][2]={{{mutex,6},{mutex,6}},{{sem,2},{0,0}},{{mutex,7},{0,0}}};
    for(unsigned variant=0;variant<4;variant++){
        h=launch("closed_mutex",variant?rejected[variant-1]:0,variant==0?0:variant==1?2:1);check(h>0);
        wd=(gultall_wait_desc){64,1,0,PTR(&h),1,0,PTR(&r),0};check(gultall_process_wait(PTR(&wd))==0 && r.kind==1 && r.status==127);check(gultall_handle_close(h)==0);
    }
    REPORT("M12A receiving program missing/extra/type/overprivileged rejection PASS\n");
    check(gultall_handle_close(device)==0 && gultall_handle_close(other)==0 && gultall_handle_close(endpoint)==0 && gultall_handle_close(sem)==0);
    for(unsigned stage=1;stage<=2;stage++){
        uint64_t source=new_mutex();struct race race={.handle=source};ctl(10,stage);uint64_t thread=spawn(racer_entry,PTR(&race));
        gultall_attachment grant={source,6};h=launch("closed_mutex",&grant,1);join_racer(thread);
        if(stage==1)check(h==-9);else{check(h>0);completed(h);check(gultall_handle_close(h)==0);}
    }
    ep=(gultall_endpoint_desc){40,1,0,1,8};uint64_t source=gultall_endpoint_create(PTR(&ep));check((int64_t)source>0);
    uint64_t queued=987;message(source,&queued,true);
    struct race close={.handle=source};ctl(10,2);uint64_t closer=spawn(racer_entry,PTR(&close));gultall_attachment receive={source,2};
    h=launch("closed_endpoint",&receive,1);join_racer(closer);check(h>0);completed(h);check(gultall_handle_close(h)==0);
    for(unsigned attempt=0;attempt<4;attempt++){
        unsigned action=attempt==3?6:attempt==2?1:attempt+1;
        int64_t out=gultall_allocate(0,4096,3);check(out>0);h=launch("delay",0,0);check(h>0);
        struct race mutation={.address=out,.action=action};ctl(10,attempt==3?12:attempt==0?5:6);uint64_t thread=spawn(racer_entry,PTR(&mutation));
        wd=(gultall_wait_desc){64,1,0,PTR(&h),1,0,(uint64_t)out,0};int64_t result=gultall_process_wait(PTR(&wd));join_racer(thread);
        check(result==(action==1?-14:0));if(action==2){check(((gultall_wait_result*)(uint64_t)out)->status==17);check(gultall_release(out,4096)==0);}
        completed(h);check(gultall_handle_close(h)==0);
    }
    h=launch("delay",0,0);check(h>0);close=(struct race){.handle=h};ctl(10,5);closer=spawn(racer_entry,PTR(&close));
    completed(h);join_racer(closer);check(gultall_handle_close(h)==-9);
    struct race publication={.action=5};ctl(10,4);uint64_t sibling=spawn(racer_entry,PTR(&publication));
    h=launch("empty",0,0);join_racer(sibling);check(h>0 && gultall_handle_close(h)==-9);
    wd=(gultall_wait_desc){64,1,0,PTR(&h),1,0,PTR(&r),0};check(gultall_process_wait(PTR(&wd))==-9);
    REPORT("M12A child terminal and sibling close before spawn return PASS\n");
    // Both are immutable and ready before this decision; input order wins.
    uint64_t ordered[2];ordered[1]=launch("empty",0,0);ordered[0]=launch("empty",0,0);
    check((int64_t)ordered[0]>0 && (int64_t)ordered[1]>0);completed(ordered[1]);completed(ordered[0]);
    wd=(gultall_wait_desc){64,1,1,PTR(ordered),2,0,PTR(&r),0};check(gultall_process_wait(PTR(&wd))==0 && r.index==0);
    check(gultall_handle_close(ordered[0])==0 && gultall_handle_close(ordered[1])==0);
    ctl(2,0);ctl(3,0);
    uint64_t sites=0;
    for(;;){uint64_t before=ctl(6,0);ctl(1,sites);h=launch("empty",0,0);ctl(2,0);
        if(h>0){completed(h);check(gultall_handle_close(h)==0);ctl(2,0);ctl(4,0);break;}
        check(h==-12);ctl(4,0);check(ctl(6,0)==before);sites++;
    }
    check(sites>20);REPORT("M12A allocation sites exhausted and rollback exact\n");
    shebang_allocation_sweep(mutex);
    script_streams();
    script_syntax_status();
    pipe_allocation_sweep();
    job_allocation_sweep();
    job_delivery();
    delegation_delivery();
    delegated_io();
    user_buffer sweep_grants={0},sweep_text={0};
    check(user_grow(&sweep_text,12288));sweep_text.length=8193;
    for(unsigned i=0;i<8193;i++)sweep_text.data[i]='q';
    ep=(gultall_endpoint_desc){40,1,0,1,8};uint64_t sweep_endpoint=gultall_endpoint_create(PTR(&ep));check((int64_t)sweep_endpoint>0);
    for(unsigned i=0;i<300;i++){gultall_attachment g={i?mutex:sweep_endpoint,i?6:2};check(user_append(&sweep_grants,&g,16));}
    gultall_arg sweep_args[]={args[0],args[1],{PTR("sweep"),5},{PTR(sweep_text.data),8193}};
    gultall_spawn_environment_desc sweep={88,2,0,PTR("/tests/process_probe"),20,PTR(sweep_args),4,PTR(sweep_grants.data),300,0,0};
    ctl(2,0);ctl(3,0);sites=0;
    for(;;){uint64_t before=ctl(6,0);ctl(1,sites);h=gultall_process_spawn(PTR(&sweep));ctl(2,0);
        if(h>0){completed(h);check(gultall_handle_close(h)==0);ctl(2,0);ctl(4,0);break;}
        check(h==-12);ctl(4,0);check(ctl(6,0)==before && ctl(24,sweep_endpoint)==1);sites++;
    }
    check(sites>300 && ctl(24,sweep_endpoint)==1);
    // Failed children must not leave RECEIVE authority that keeps this endpoint alive.
    check(gultall_endpoint_shutdown(sweep_endpoint)==0 && gultall_handle_close(sweep_endpoint)==0);
    user_free(&sweep_grants);user_free(&sweep_text);
    REPORT("M12A partial RECEIVE/multipage grant/startup allocation sweep PASS exact=1\n");
    h=launch("empty",0,0);check(h>0);completed(h);ctl(2,0);
    user_buffer wait_handles={0};for(unsigned i=0;i<520;i++)check(user_append(&wait_handles,&h,8));
    wd=(gultall_wait_desc){64,1,1,PTR(wait_handles.data),520,0,PTR(&r),0};
    ctl(3,0);sites=0;
    for(;;){ctl(1,sites);int64_t status=gultall_process_wait(PTR(&wd));ctl(2,0);
        ctl(4,0);if(status==0){check(r.index==0 && r.status==17);break;}check(status==-12);sites++;
    }
    check(sites>520);completed(h);check(gultall_handle_close(h)==0);user_free(&wait_handles);
    REPORT("M12A multipage wait watcher/signal/timer allocation sweep PASS exact=1\n");
    ctl(3,0);
    const uint64_t sentinel=0xfeed;
    for(uint64_t budget=0;budget<2;budget++){
        for(unsigned pass=0;pass<3;pass++){
            r=(gultall_wait_result){.reserved=sentinel};
            uint64_t deadline=pass?gultall_monotonic_time()+20000000:0;
            wd=(gultall_wait_desc){64,1,1,0,0,deadline,PTR(&r),0};
            ctl(1,budget);
            int64_t status=gultall_process_wait(PTR(&wd));
            ctl(2,0);
            if(status!=-110)REPORT("M36I empty wait failed under injected allocation pressure\n");
            check(status==-110 && gultall_monotonic_time()>=deadline && r.reserved==sentinel);
            ctl(4,0);
        }
    }
    REPORT("M36I empty timed wait under allocation pressure PASS exact=1\n");
    uint64_t pages=0;
    for(uint64_t length=65536;length>=4096;length/=16){
        for(;;){int64_t allocation=gultall_allocate(0,length,3);if(allocation==-12)break;check(allocation>0);
            uint64_t *node=(void*)(uint64_t)allocation;node[0]=pages;node[1]=length;pages=allocation;}
    }
    check(launch("empty",0,0)==-12);
    while(pages){uint64_t *node=(void*)pages;uint64_t next=node[0],length=node[1];check(gultall_release(pages,length)==0);pages=next;}
    ctl(2,0);ctl(4,0);REPORT("M12A real exhaustion spawn rejection and recovery PASS\n");
    user_buffer argbuf={0},grantbuf={0},text={0};check(user_grow(&text,12288));text.length=8193;for(unsigned i=0;i<8193;i++)text.data[i]='z';
    for(unsigned i=0;i<520;i++){gultall_arg a=i<3?args[i]:(gultall_arg){PTR(text.data),8193};if(i==2)a=(gultall_arg){PTR("many"),4};check(user_append(&argbuf,&a,16));}
    for(unsigned i=0;i<300;i++){gultall_attachment g={mutex,6};check(user_append(&grantbuf,&g,16));}
    d.arguments=PTR(argbuf.data);d.argument_count=520;d.grants=PTR(grantbuf.data);d.grant_count=300;
    h=gultall_process_spawn(PTR(&d));check(h>0);
    d.path=PTR("/tests/process_rust");d.path_bytes=19;int64_t rust_child=gultall_process_spawn(PTR(&d));check(rust_child>0);
    user_free(&argbuf);user_free(&grantbuf);user_free(&text);completed(h);completed(rust_child);check(gultall_handle_close(h)==0 && gultall_handle_close(rust_child)==0);
    h=launch("fault",0,0);check(h>0);wd=(gultall_wait_desc){64,1,0,PTR(&h),1,0,PTR(&r),0};check(gultall_process_wait(PTR(&wd))==0 && r.kind==2 && r.status==0);gultall_handle_close(h);
    check(gultall_handle_close(mutex)==0);REPORT("M12A userspace process/grant/wait/rollback PASS\n");ctl(0,0);return 0;
}
