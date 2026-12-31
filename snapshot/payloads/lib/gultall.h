/* Native x86-64 Gultall ABI. See docs/SYSCALLS.md. */
#ifndef GULTALL_SYSCALL_H
#define GULTALL_SYSCALL_H
#include <stdint.h>
#include <stddef.h>
typedef struct { uint64_t size, version, flags, entry, argument, stack_bytes; } gultall_thread_desc;
typedef struct { uint64_t size, version, flags, reserved; } gultall_mutex_desc;
typedef struct { uint64_t size, version, flags, initial, maximum; } gultall_semaphore_desc;
_Static_assert(sizeof(gultall_semaphore_desc) == 40, "semaphore ABI");
_Static_assert(sizeof(gultall_thread_desc) == 48, "thread ABI");
_Static_assert(sizeof(gultall_mutex_desc) == 32, "mutex ABI");
static inline int64_t gultall_raw(uint64_t n, uint64_t a, uint64_t b, uint64_t c) {
#ifdef GULTALL_SYSCALL_TEST
    extern int64_t gultall_test_raw(uint64_t,uint64_t,uint64_t,uint64_t);
    return gultall_test_raw(n,a,b,c);
#else
    __asm__ volatile ("syscall" : "+a"(n) : "D"(a), "S"(b), "d"(c) : "rcx", "r11", "memory", "cc");
    return (int64_t)n;
#endif
}
/* M42b qualification only. Reads at most 128 live diagnostic bytes.
 * See docs/SYSCALLS.md for the format, admission and return codes. */
static inline int64_t gultall_performance_trace(const void *bytes, uint64_t length) {
    return gultall_raw(0x16c, (uintptr_t)bytes, length, 0);
}

/* Call 63. Sets this thread's FS base. Zero clears it. Nonzero bases must be
 * user addresses. Returns zero or -EINVAL. The caller owns the TLS storage
 * and must keep it valid for all subsequent FS-relative accesses. */
static inline int64_t gultall_tcb_set(uintptr_t base) {
    return gultall_raw(63, base, 0, 0);
}
/* Call 64. Park for a relative monotonic duration in nanoseconds.
 * Returns zero or -EOVERFLOW or -ECANCELED. */
static inline int64_t gultall_nanosleep(uint64_t duration_ns) {
    return gultall_raw(64, duration_ns, 0, 0);
}
typedef struct { uint64_t size, version, operation, address, value, deadline; } gultall_futex_desc;
_Static_assert(sizeof(gultall_futex_desc) == 48, "futex ABI");
/* Call 65. The word is process-local, aligned, atomically accessed, and must
 * stay mapped until waiters return. A deadline of UINT64_MAX waits indefinitely. */
static inline int64_t gultall_futex_wait(const uint32_t *word, uint32_t expected, uint64_t deadline) {
    gultall_futex_desc desc = {sizeof(desc), 1, 0, (uintptr_t)word, expected, deadline};
    return gultall_raw(65, (uintptr_t)&desc, 0, 0);
}
/* Publish the new word value before waking. Returns the number selected. */
static inline int64_t gultall_futex_wake(const uint32_t *word, uint32_t limit) {
    gultall_futex_desc desc = {sizeof(desc), 1, 1, (uintptr_t)word, limit, 0};
    return gultall_raw(65, (uintptr_t)&desc, 0, 0);
}
enum {
    GULTALL_PROT_NONE = 0, GULTALL_PROT_READ = 1, GULTALL_PROT_WRITE = 2,
    GULTALL_PROT_EXEC = 4, GULTALL_MAP_SHARED = 1, GULTALL_MAP_PRIVATE = 2, GULTALL_MAP_ANONYMOUS = 0x20,
    GULTALL_MAP_FIXED_NOREPLACE = 0x100000, GULTALL_SEAL_RELRO = 1, GULTALL_MS_SYNC = 4
};
#define AT_GULTALL_STARTUP 0x504f0001
#define AT_GULTALL_EXEC_BIAS 0x504f0002
typedef struct {
    uint64_t size, version, flags, native_startup;
    uint64_t main_fs, main_inode, interpreter_fs, interpreter_inode;
    uint64_t stack_base, stack_bytes;
} gultall_dynamic_startup;
typedef struct {
    uint64_t size, version, base, span_bytes, load_bias, phdr, phnum, phent;
    uint64_t fs_instance, inode, path, path_capacity, path_bytes;
} gultall_image_map_result;
/* Returns the base or negative errno. Private file mappings accept READ or NONE.
 * Writable MAP_SHARED takes READ|WRITE and a read/write native ext4 file handle.
 * The file can resize. Mapping past EOF does not grow it. Access to whole pages
 * past current EOF faults even after a successful access before shrink.
 * Backends without coherent shared pages return EOPNOTSUPP (-95).
 * Use UINT64_MAX as the handle and zero offset for anonymous mappings. Offset is a page-aligned byte count. No cursor is changed.
 * The mapping survives handle close. Check the result before pointer conversion.
 * Accesses can fault on EOF, I/O or exhaustion. See docs/SYSCALLS.md. */
static inline int64_t gultall_mmap(uint64_t addr, uint64_t length, uint64_t prot,
                                    uint64_t mode, uint64_t handle, uint64_t offset) {
#ifdef GULTALL_SYSCALL_TEST
    extern int64_t gultall_test_raw6(uint64_t, uint64_t, uint64_t, uint64_t,
                                       uint64_t, uint64_t, uint64_t);
    return gultall_test_raw6(60, addr, length, prot, mode, handle, offset);
#else
    uint64_t number = 60;
    register uint64_t r10 __asm__("r10") = mode;
    register uint64_t r8 __asm__("r8") = handle;
    register uint64_t r9 __asm__("r9") = offset;
    __asm__ volatile ("syscall" : "+a"(number) : "D"(addr), "S"(length), "d"(prot),
                      "r"(r10), "r"(r8), "r"(r9) : "rcx", "r11", "memory", "cc");
    return (int64_t)number;
#endif
}
/* Change permissions. SEAL_RELRO lowers the ceiling on one image's full
 * RELRO interval. Length rounding overflow returns -75 (EOVERFLOW).
 * Coordinate live users across revocation. */
static inline int64_t gultall_mprotect(uint64_t base, uint64_t length,
                                        uint64_t prot, uint64_t flags) {
#ifdef GULTALL_SYSCALL_TEST
    extern int64_t gultall_test_raw6(uint64_t, uint64_t, uint64_t, uint64_t,
                                       uint64_t, uint64_t, uint64_t);
    return gultall_test_raw6(69, base, length, prot, flags, 0, 0);
#else
    uint64_t result = 69;
    register uint64_t r10 __asm__("r10") = flags;
    __asm__ volatile ("syscall" : "+a"(result) : "D"(base), "S"(length),
                      "d"(prot), "r"(r10) : "rcx", "r11", "memory", "cc");
    return (int64_t)result;
#endif
}
/* Admit a DSO. Both output buffers must be exclusively writable across
 * the call. Initialize size, version, path, path_capacity and path_bytes=0.
 * The result must be 8-byte aligned. Overlap is invalid. Both outputs retain
 * their bytes on error. See the Call 70 error table in docs/SYSCALLS.md. */
static inline int64_t gultall_image_map(uintptr_t path, uint64_t path_bytes,
                                          uint64_t hint, uint64_t placement, uintptr_t output) {
#ifdef GULTALL_SYSCALL_TEST
    extern int64_t gultall_test_raw6(uint64_t, uint64_t, uint64_t, uint64_t,
                                       uint64_t, uint64_t, uint64_t);
    return gultall_test_raw6(70, path, path_bytes, hint, placement, output, 0);
#else
    uint64_t result = 70;
    register uint64_t r10 __asm__("r10") = placement;
    register uint64_t r8 __asm__("r8") = output;
    register uint64_t r9 __asm__("r9") = 0;
    __asm__ volatile ("syscall" : "+a"(result) : "D"(path), "S"(path_bytes),
                      "d"(hint), "r"(r10), "r"(r8), "r"(r9) : "rcx", "r11", "memory", "cc");
    return (int64_t)result;
#endif
}
/* Removes file and anonymous mappings or a complete runtime image reservation. Coordinate with all users
 * before invalidating their addresses. Returns zero or negative errno. */
static inline int64_t gultall_munmap(uint64_t addr, uint64_t length) {
    return gultall_raw(61, addr, length, 0);
}
/* Synchronize a range in one writable shared file mapping. Use MS_SYNC and a
 * page-aligned address. Returns zero after journal durability or negative errno.
 * Only bytes below EOF persist. Sync again after racing stores. */
static inline int64_t gultall_msync(uint64_t addr, uint64_t length, uint64_t flags) {
    return gultall_raw(74, addr, length, flags);
}
/* UTC seconds since Unix epoch; ENODATA if RTC source invalid/unavailable. */
static inline int64_t gultall_wall_time(void) { return gultall_raw(43,0,0,0); }
/* Pointer-free native control: op 0 clears/homes (returns 0), preserving parser,
 * style and cursor visibility on ANSI consoles. Op 1 returns columns,
 * op 2 usable rows (excluding splash); positive cell counts or -95 unsupported.
 * Op 3 returns feature bits (bit 0: ANSI on the framebuffer or an ANSI host).
 * RSI/RDX ignored. Explicit default endpoint rights are required (M15e).
 * Coordinate writers; queries do not mutate presentation. */
static inline int64_t gultall_console_control(uint64_t op) { return gultall_raw(44,op,0,0); }
enum {
    GULTALL_STARTUP_STAGE = 0,
    GULTALL_STARTUP_COMPLETE = 1,
    GULTALL_STARTUP_FAILURE = 2,
    GULTALL_STARTUP_SERVICES_READY = 3,
    GULTALL_STARTUP_STOP = 4
};
/* Call 41 copies 1..40 printable ASCII bytes from readable, stable memory.
 * Bootstrap init alone may enter the session phase or complete startup.
 * Closed phases return -114; see docs/SYSCALLS.md for authority and errors. */
static inline int64_t gultall_startup_report(uint64_t op, uint64_t address, uint64_t length) { return gultall_raw(41, op, address, length); }
/* Call 0 writes to the explicit default console. The framebuffer and graphical
 * Terminal interpret the ANSI subset; hosted writes may block on pressure.
 * Coordinate writers; CAN cancels an incomplete sequence. Byte 8 destructively
 * erases the predecessor. See docs/SYSCALLS.md for the ABI and safety. */
/* Compatibility stdout entry point, clamped to 256 bytes per call. */
static inline int64_t gultall_console_write(uint64_t address, uint64_t length) { return gultall_raw(0, address, length, 0); }
static inline _Noreturn void gultall_exit(void) { gultall_raw(1, 0, 0, 0); __builtin_unreachable(); }
static inline int64_t gultall_reserve(uint64_t length) { return gultall_raw(2, length, 0, 0); }
static inline int64_t gultall_allocate(uint64_t base, uint64_t length, uint64_t permissions) { return gultall_raw(3, base, length, permissions); }
/* Exact dynamic interval. Shared surface release retires the mapping pin. */
static inline int64_t gultall_release(uint64_t base, uint64_t length) { return gultall_raw(4, base, length, 0); }
static inline int64_t gultall_allocate_demand(uint64_t base, uint64_t length, uint64_t permissions) { return gultall_raw(5, base, length, permissions); }
static inline int64_t gultall_thread_create(uint64_t descriptor) { return gultall_raw(6, descriptor, 0, 0); }
static inline _Noreturn void gultall_thread_exit(uint64_t status) { gultall_raw(7, status, 0, 0); __builtin_unreachable(); }
static inline int64_t gultall_thread_join(uint64_t handle) { return gultall_raw(8, handle, 0, 0); }
/* Named opens use the same mutex/semaphore calls. Closing/unlinking does not
 * revoke ownership or pinned waits. Owner death terminally abandons a mutex;
 * semaphore permits are not restored on death. See docs/SYSCALLS.md. */
static inline int64_t gultall_mutex_create(uint64_t descriptor) { return gultall_raw(9, descriptor, 0, 0); }
static inline int64_t gultall_mutex_lock(uint64_t handle) { return gultall_raw(10, handle, 0, 0); }
static inline int64_t gultall_mutex_try_lock(uint64_t handle) { return gultall_raw(11, handle, 0, 0); }
static inline int64_t gultall_mutex_unlock(uint64_t handle) { return gultall_raw(12, handle, 0, 0); }
static inline int64_t gultall_handle_close(uint64_t handle) { return gultall_raw(13, handle, 0, 0); }
static inline int64_t gultall_semaphore_create(uint64_t descriptor) { return gultall_raw(14, descriptor, 0, 0); }
static inline int64_t gultall_semaphore_acquire(uint64_t handle) { return gultall_raw(15, handle, 0, 0); }
static inline int64_t gultall_semaphore_release(uint64_t handle) { return gultall_raw(16, handle, 0, 0); }
typedef struct { uint64_t handle, type, rights; } gultall_startup_grant;
typedef struct { uint64_t size, version, flags, argc, argv, grant_count, grants, reserved; } gultall_startup;
typedef struct { gultall_startup base; uint64_t environment_count, envp; } gultall_startup_environment;
typedef struct { gultall_startup_environment base; uint64_t console_output, console_input; } gultall_startup_console;
typedef struct { uint64_t size,version,operation,handle,argument,rights,reserved[2]; } gultall_console_desc;
#define GULTALL_CONSOLE_CONTROL 11
#define GULTALL_CONSOLE_ENDPOINT 12
#define GULTALL_CONSOLE_CONTROLLER 13
#define GULTALL_INPUT_SUPERVISOR 14
#define GULTALL_CONSOLE_WRITE 1
#define GULTALL_CONSOLE_READ 2
#define GULTALL_CONSOLE_QUERY 4
#define GULTALL_CONSOLE_PRESENT 8
#define GULTALL_CONSOLE_INDICATORS 16
#define GULTALL_CONSOLE_TRANSFER 32
#define GULTALL_CONSOLE_DELEGATE 64
#define GULTALL_CONSOLE_FEATURE_ANSI 1
/* HOST_CREATE takes a zero handle and a feature mask in rights: 0 or ANSI.
 * Any other feature bit returns -22. */
#define GULTALL_CONSOLE_HOST_CREATE 24
#define GULTALL_CONSOLE_HOST_RESIZE 25
#define GULTALL_CONSOLE_HOST_KEY 26
#define GULTALL_CONSOLE_HOST_RESET_KEYS 27
#define GULTALL_CONSOLE_HOST_DRAIN 28
/* Wait for a queued record. Returns 0 without consuming it. */
#define GULTALL_CONSOLE_HOST_WAIT_OUTPUT 29
#define GULTALL_CONSOLE_HOST_SET_LOCKS 35
#define GULTALL_CONSOLE_CAN_LEND 37
#define GULTALL_CONSOLE_OPEN_JOB_TERMINAL 38
#define GULTALL_CONSOLE_HOST_PASTE_ROUTE 39
#define GULTALL_CONSOLE_HOST_PASTE_BEGIN 40
#define GULTALL_CONSOLE_HOST_PASTE_APPEND 41
#define GULTALL_CONSOLE_HOST_PASTE_FINISH 42
#define GULTALL_CONSOLE_HOST_PASTE_ABORT 43
#define GULTALL_CONSOLE_HOST_PASTE_CHUNK_BYTES 64
#define GULTALL_CONSOLE_HOST_OUTPUT_BYTES 256
/* DRAIN result: flush pending UTF-8, reset ANSI parser and style, show cursor. */
#define GULTALL_CONSOLE_HOST_DRAIN_RESET 257
#define GULTALL_INPUT_MANAGE 1
#define GULTALL_INPUT_DELEGATE 8
#define GULTALL_INPUT_RAW 16

static inline int64_t gultall_console_session(uint64_t op,uint64_t handle,uint64_t argument,uint64_t rights) {
    gultall_console_desc d={64,1,op,handle,argument,rights,{0,0}};
    return gultall_raw(45,(uint64_t)&d,0,0);
}
/* Capture the active hosted foreground route before preparing a paste. */
static inline int64_t gultall_console_host_paste_route(uint64_t host) {
    return gultall_console_session(GULTALL_CONSOLE_HOST_PASTE_ROUTE,host,0,0);
}
static inline int64_t gultall_console_host_paste_begin(uint64_t host,uint64_t route,uint64_t bytes,_Bool allow_breaks) {
    uint64_t d[5]={40,1,route,bytes,allow_breaks};
    return gultall_console_session(GULTALL_CONSOLE_HOST_PASTE_BEGIN,host,(uint64_t)d,0);
}
/* Text must remain readable and stable until return. The operation can wait
 * for reader backpressure. A successful call accepts the complete chunk. */
static inline int64_t gultall_console_host_paste_append(uint64_t host,uint64_t transfer,uint64_t offset,const void *text,uint64_t bytes) {
    uint64_t d[6]={48,1,transfer,offset,(uint64_t)text,bytes};
    return gultall_console_session(GULTALL_CONSOLE_HOST_PASTE_APPEND,host,(uint64_t)d,0);
}
static inline int64_t gultall_console_host_paste_finish(uint64_t host,uint64_t transfer) {
    return gultall_console_session(GULTALL_CONSOLE_HOST_PASTE_FINISH,host,transfer,0);
}
static inline int64_t gultall_console_host_paste_abort(uint64_t host,uint64_t transfer) {
    return gultall_console_session(GULTALL_CONSOLE_HOST_PASTE_ABORT,host,transfer,0);
}
/* Hosted CONTROL only. Explicit native Num/Caps mask for subsequent virtual
 * reports. It produces no key transition and has no physical LED authority. */
static inline int64_t gultall_console_host_set_locks(uint64_t host,uint64_t mask) {
    return gultall_console_session(GULTALL_CONSOLE_HOST_SET_LOCKS,host,mask,0);
}
/* Returns 1 when the input endpoint carries this process's lending authority. */
static inline int64_t gultall_console_can_lend(uint64_t input) {
    return gultall_console_session(GULTALL_CONSOLE_CAN_LEND,input,0,0);
}
/* Isolate input on the active leaf lease using a READ_INPUT endpoint. The
 * caller must lead the lease or belong to its foreground job and share the
 * job leader's identity transition. Returns 0 or negative errno. The first
 * success clears pending input and marks the lease for discard on return.
 * Repeats preserve new records. SYNC before reading again. */
static inline int64_t gultall_console_isolate_input(uint64_t input) {
    return gultall_console_session(30,input,0,0);
}
/* The lender queries its loan controller. Returns 0, 1, or negative errno. */
static inline int64_t gultall_console_loan_isolated(uint64_t controller) {
    return gultall_console_session(31,controller,0,0);
}
/* Select a background or stopped job from its active lender. 0 transfers input,
 * 1 means the child already exited, and negative values are errno. */
static inline int64_t gultall_console_job_foreground(uint64_t controller) {
    return gultall_console_session(32,controller,0,0);
}
/* Wait for a quiescent stop and recover input (0), or terminal retirement (1). */
static inline int64_t gultall_console_job_wait_stop(uint64_t controller) {
    return gultall_console_session(33,controller,0,0);
}
/* Resume a stopped job without transferring input. 0 resumes, 1 is terminal. */
static inline int64_t gultall_console_job_background(uint64_t controller) {
    return gultall_console_session(34,controller,0,0);
}
/* Host arguments to CREATE/RESIZE and KEY, respectively. Positive geometry.
 * Key values 0/1/2 are release/press/repeat. DRAIN takes 256 resident bytes
 * held exclusively writable for the call. It returns 1..256 bytes, 0 for
 * clear/home, 257 for an ANSI recovery boundary, or -11 if no record is
 * available. Controls do not write the buffer. Discard tentative bytes on error.
 * Only the private control handle can inject input or drain output. A Ctrl+C
 * press routed to an active job requests interruption. */
static inline uint64_t gultall_console_geometry(uint32_t columns,uint32_t rows) {
    return columns | ((uint64_t)rows<<32);
}
static inline uint64_t gultall_console_key(uint32_t code,uint32_t value) {
    return code | ((uint64_t)value<<32);
}
static inline int64_t gultall_console_default(void) { return gultall_console_session(14,0,0,0); }
/* Open the active job's stdout terminal for paging or another explicit
 * terminal interaction. The owned handle carries READ, WRITE and QUERY. */
static inline int64_t gultall_console_open_job_terminal(void) {
    return gultall_console_session(GULTALL_CONSOLE_OPEN_JOB_TERMINAL,0,0,0);
}
static inline uint64_t gultall_console_input(const gultall_startup *s) { return s->version==4 ? ((const gultall_startup_console*)s)->console_input : 0; }

static inline uint64_t gultall_grant(const gultall_startup *s, uint64_t i) {
    return i<s->grant_count ? ((const gultall_startup_grant*)s->grants)[i].handle : 0;
}
static inline uint64_t gultall_argument(const gultall_startup *s) {
    if(s->argc<2) return 0;
    const unsigned char *p=(void*)((const uint64_t*)s->argv)[1]; uint64_t v=0;
    while(*p>='0' && *p<='9') { unsigned digit=*p++-'0'; if(v>(UINT64_MAX-digit)/10) return 0; v=v*10+digit; }
    return *p ? 0 : v;
}
static inline int gultall_startup_valid(const gultall_startup *s) {
    if (!s || !((s->size==80 && s->version==3) || (s->size==96 && s->version==4)))
        return 0;
    const gultall_startup_environment *env = (const gultall_startup_environment*)s;
    return !s->flags && !s->reserved &&
        s->argc<=UINT64_MAX/8-1 && s->grant_count<=UINT64_MAX/24 && s->argv &&
        ((const uint64_t*)s->argv)[s->argc]==0 && (!s->grant_count || s->grants) &&
        env->environment_count<=UINT64_MAX/8-1 && env->envp &&
        ((const uint64_t*)env->envp)[env->environment_count]==0;
}
static inline int gultall_expect_grants(const gultall_startup *s, uint64_t count, uint64_t type, uint64_t rights) {
    if(!gultall_startup_valid(s) || s->grant_count!=count) return 0;
    const gultall_startup_grant *g=(void*)s->grants;
    for(uint64_t i=0;i<count;i++) if(!g[i].handle || g[i].type!=type || g[i].rights!=rights) return 0;
    return 1;
}
static inline _Noreturn void gultall_exit_status(uint32_t code) { gultall_raw(1,code,0,0); __builtin_unreachable(); }
/* Anonymous pipe ends are owned handles, usable with fs_read/fs_write at
 * offset zero. Standard stream calls transfer one byte interval. Console stdin
 * reads require an active input lease, otherwise they return EACCES (-13).
 * Writes bound to native ext4 use gultall_fs_write staging and accepted-prefix
 * semantics. Cancellation waits for an admitted commit to finish. */
#define GULTALL_PIPE_READ 15
#define GULTALL_PIPE_WRITE 16
#define GULTALL_STREAM_INHERIT UINT64_MAX
#define GULTALL_STREAM_INHERIT_IF_AVAILABLE (UINT64_MAX - 1)
typedef struct { uint64_t read, write; } gultall_pipe_ends;
static inline int64_t gultall_pipe_create(gultall_pipe_ends *ends) { return gultall_raw(51,(uint64_t)ends,0,0); }
static inline int64_t gultall_stdin_read(void *buffer,uint64_t bytes) { return gultall_raw(52,0,(uint64_t)buffer,bytes); }
static inline int64_t gultall_stdout_write(const void *buffer,uint64_t bytes) { return gultall_raw(52,1,(uint64_t)buffer,bytes); }
static inline int64_t gultall_stderr_write(const void *buffer,uint64_t bytes) { return gultall_raw(52,2,(uint64_t)buffer,bytes); }
#define GULTALL_PROCESS_COMPLETION 7
#define GULTALL_PROCESS_WAIT 1
#define GULTALL_WAIT_FINITE_DEADLINE 1
#define GULTALL_PROCESS_EXITED 1
#define GULTALL_PROCESS_FAULTED 2
#define GULTALL_PROCESS_OUT_OF_MEMORY 3
#define GULTALL_PROCESS_TERMINATED 4
/* TERMINATED detail for job interruption. Status is 130. */
#define GULTALL_PROCESS_JOB_INTERRUPT 3
/* Console spawn v3 flags at byte 16. JOB requires a lending endpoint
 * and UINT64_MAX output_grant. BACKGROUND requires JOB and defers input. */
#define GULTALL_SPAWN_JOB 1
#define GULTALL_SPAWN_BACKGROUND 2
typedef struct { uint64_t address, bytes; } gultall_arg;
typedef struct { uint64_t size, version, flags, path, path_bytes, arguments, argument_count, grants, grant_count, environment, environment_count; } gultall_spawn_environment_desc;
/* Call 38 v7, flags zero. Inherit login, job and streams. Use the retained
 * METADATA directory as cwd. Bare commands are direct no-follow regular children. Directory,
 * script and executable quarantine checks are ordered with launch admission. */
typedef struct { gultall_spawn_environment_desc base; uint64_t directory; } gultall_spawn_folder_desc;
_Static_assert(sizeof(gultall_spawn_folder_desc) == 96, "folder spawn ABI");
typedef struct { gultall_spawn_environment_desc base; uint64_t foreground,console_rights,output_grant,input_authority,input_profile; } gultall_spawn_console_desc;
/* Version 4 extends the console plan with three independent stream sources.
 * Zero selects the child's default console. UINT64_MAX inherits the parent's
 * corresponding stream. GULTALL_STREAM_INHERIT_IF_AVAILABLE does the same
 * when a binding or directional default exists, otherwise selects the child
 * default. It grants no console rights. With a new console loan, inherited console stdin
 * uses the child's endpoint and READ right. Other values name directional
 * pipe or file handles. */
typedef struct { gultall_spawn_console_desc base; uint64_t stdin_handle,stdout_handle,stderr_handle; } gultall_spawn_streams_desc;
typedef struct { uint64_t fd, parent_handle; } gultall_spawn_fd;
typedef struct { uint64_t fd, child_handle, kind, rights; } gultall_startup_fd;
/* Call 38 version 8. Base's foreground field selects an optional directory.
 * Keep the ordered input records and all counted vectors readable until return. */
typedef struct { gultall_spawn_streams_desc base; uint64_t fds, fd_count; } gultall_spawn_hosted_desc;
_Static_assert(sizeof(gultall_spawn_hosted_desc) == 168 && sizeof(gultall_spawn_fd) == 16
               && sizeof(gultall_startup_fd) == 32, "hosted spawn ABI");
#define GULTALL_HOSTED_REGULAR 1
#define GULTALL_HOSTED_DIRECTORY 2
#define GULTALL_HOSTED_PIPE_READ 15
#define GULTALL_HOSTED_PIPE_WRITE 16
#define GULTALL_HOSTED_STREAM 22
/* Call 67 captures one implicit native standard binding as an owned handle,
 * retaining FS_METADATA when the backing regular-file binding carried it. */
static inline int64_t gultall_hosted_capture_stream(uint64_t stream) {
    return gultall_raw(67, 0, stream, 0);
}
/* Call 67 sets or queries the shared cursor and returns its signed position.
 * SEEK_END (whence=2) requires FS_METADATA on direct and captured file handles. */
static inline int64_t gultall_hosted_seek(uint64_t handle, int64_t offset, uint64_t whence) {
    uint64_t desc[] = {32, 1, (uint64_t)offset, whence};
    return gultall_raw(67, 1, handle, (uintptr_t)desc);
}
/* Null/zero queries count. Keep an output array resident and writable. */
static inline int64_t gultall_hosted_startup_fds(gultall_startup_fd *fds, uint64_t count) {
    return gultall_raw(67, 2, (uintptr_t)fds, count);
}
/* Call 67 returns binding kind (1 regular, 2 pipe, 3 console). */
static inline int64_t gultall_hosted_stream_kind(uint64_t handle) {
    return gultall_raw(67, 3, handle, 0);
}
/* Call 67 releases legacy standard bindings after the runtime adopts them. */
static inline int64_t gultall_hosted_release_standard(void) {
    return gultall_raw(67, 4, 0, 0);
}
/* Call 67 derives an owned READ-only endpoint from a captured readable
 * console binding. The original input lease still governs reads and SYNC. */
static inline int64_t gultall_hosted_console_input(uint64_t handle) {
    return gultall_raw(67, 5, handle, 0);
}
/* Version 5 is for init's explicit login launch with the verified home as cwd.
 * Older spawn versions inherit membership. Startup remains version 4. */
typedef struct { gultall_spawn_streams_desc base; uint64_t session; } gultall_spawn_login_desc;
/* Version 6. Bootstrap init only, using protected native service paths. */
typedef struct { gultall_spawn_login_desc base; uint64_t role; } gultall_spawn_service_desc;
enum { GULTALL_SERVICE_PROTECTED=0, GULTALL_SERVICE_CRASH_CONSUMER=1, GULTALL_SERVICE_RUNAS_BROKER,
       GULTALL_SERVICE_GREETER, GULTALL_SERVICE_COMPOSITOR,
       GULTALL_SERVICE_STORAGE_FIXTURE };
_Static_assert(sizeof(gultall_spawn_service_desc)==168, "service spawn ABI");
enum { GULTALL_LOGIN_CREATE=1, GULTALL_LOGIN_CLOSE, GULTALL_LOGIN_STATUS,
       GULTALL_LOGIN_SELF_ACCOUNT, GULTALL_LOGIN_SELF_SESSION, GULTALL_LOGIN_DIRECTORY,
       GULTALL_LOGIN_LOOKUP_DIRECTORY, GULTALL_LOGIN_CREATE_GREETER,
       GULTALL_LOGIN_SETTINGS_ENDPOINT, GULTALL_LOGIN_CREATE_MAINTENANCE,
       GULTALL_LOGIN_PROVISION_HOME, GULTALL_LOGIN_ACCOUNT_ENDPOINT,
       GULTALL_LOGIN_PREPARE_TAGS, GULTALL_LOGIN_PUBLISH_TAGS, GULTALL_LOGIN_DISCARD_TAGS,
       GULTALL_LOGIN_CREATE_UNLOCK_GREETER, GULTALL_LOGIN_PROVISION_ADMIN_HOME,
       GULTALL_LOGIN_VALIDATE_HOME, GULTALL_LOGIN_CHECK_RUNAS_POLICY,
       GULTALL_LOGIN_CLOSE_DIRECT_ADMIN,
       /* CHECK_SENDER uses the login control or runasd RECEIVE handle, the
        * authenticated process in account, and origin ID in home_generation. */
       GULTALL_LOGIN_CHECK_SENDER,
       /* Account retirement uses handle and the account UUID in partition. */
       GULTALL_LOGIN_BEGIN_ACCOUNT_RETIREMENT,
       GULTALL_LOGIN_ABORT_ACCOUNT_RETIREMENT, GULTALL_LOGIN_RESERVE_PRINCIPAL,
       GULTALL_LOGIN_LAUNCH_CONTEXT, GULTALL_LOGIN_FORGET_VERIFICATION,
       GULTALL_LOGIN_SUSPEND_VERIFICATION, GULTALL_LOGIN_RESUME_VERIFICATION,
       GULTALL_LOGIN_CAPTURE_EXECUTABLE, GULTALL_LOGIN_REVALIDATE_EXECUTABLE,
       GULTALL_LOGIN_BROKER_TEST_SPAWN, GULTALL_LOGIN_BROKER_TEST_PUBLISHED,
       GULTALL_LOGIN_RUNAS_ENDPOINT, GULTALL_LOGIN_RUNAS_FORGET, GULTALL_LOGIN_RUNAS_CONTROL,
       GULTALL_LOGIN_RUNAS_AUDIT_SLOT, GULTALL_LOGIN_RUNAS_POLICY_SNAPSHOT,
       GULTALL_LOGIN_RUNAS_POLICY_UPDATE, GULTALL_LOGIN_RUNAS_RESERVE_TARGET,
       GULTALL_LOGIN_RUNAS_TAG_UPDATE, GULTALL_LOGIN_RUNAS_AUDIT_IDENTITY,
       GULTALL_LOGIN_RUNAS_REQUEST_SIZE, GULTALL_LOGIN_RUNAS_SPAWN,
       GULTALL_LOGIN_RUNAS_PUBLISHED, GULTALL_LOGIN_RUNAS_CREDENTIALS_BEGIN,
       GULTALL_LOGIN_RUNAS_CREDENTIALS_END, GULTALL_LOGIN_RUNAS_POLICY_GENERATION,
       GULTALL_LOGIN_RUNAS_PARENT, GULTALL_LOGIN_RUNAS_RECOVER_COMPLETION,
       GULTALL_LOGIN_RUNAS_CHECK_REMOUNT = 51, GULTALL_LOGIN_EXECUTABLE_LOCATION,
       /* Bootstrap-only installed clock edit. Supply the session handle,
        * sender process in account, origin session in home_generation,
        * and UTC Unix seconds in the low eight bytes of partition. */
       GULTALL_LOGIN_SET_CLOCK, GULTALL_LOGIN_SELF_IDENTITY };
#define GULTALL_RUNAS_VERIFIED_REMOUNT 2
enum { GULTALL_RUNAS_POLICY_GENERATION, GULTALL_RUNAS_POLICY_BEGIN,
       GULTALL_RUNAS_POLICY_COMMITTED, GULTALL_RUNAS_POLICY_UNCERTAIN };
enum { GULTALL_RUNAS_TAG_BEGIN = 1, GULTALL_RUNAS_TAG_FINISH };
#define GULTALL_RUNAS_AUDIT_SLOT_BYTES 512
#define GULTALL_RUNAS_AUDIT_SLOT_COUNT 16384
#define GULTALL_RUNAS_DENIAL_SLOT_COUNT 8192
enum { GULTALL_RUNAS_AUDIT_READ_LAUNCH, GULTALL_RUNAS_AUDIT_WRITE_LAUNCH,
       GULTALL_RUNAS_AUDIT_READ_DENIAL, GULTALL_RUNAS_AUDIT_WRITE_DENIAL,
       GULTALL_RUNAS_AUDIT_RESERVE_LAUNCH,
       GULTALL_RUNAS_AUDIT_BUFFER_LAUNCH, GULTALL_RUNAS_AUDIT_BUFFER_DENIAL };
typedef struct {
    uint64_t size, version, flags, operation, handle, account, name, name_bytes;
    uint8_t partition[16];
    uint64_t home_inode, home_generation;
} gultall_login_desc;
/* RUNAS_ENDPOINT requires an installed or paired live login. Requests
 * attach SEND|SHUTDOWN for the reply first and
 * optionally RECEIVE for the counted request carrier second. */
/* RUNAS_CHECK_REMOUNT takes the broker's captured executable witness in
 * handle and zero unused fields. Returns 0 for the packaged command and
 * eligible direct machine owner. */
/* Runasd supplies its scoped RECEIVE grant. Bootstrap init may read or fund
 * through an active installed login control on behalf of its direct owner.
 * Version 1 uses
 * account for the operation above, home_inode for the zero-based slot, and
 * name/name_bytes for the 512-byte resident buffer. All other payload fields
 * are zero. A read returns 0 beyond EOF. A committed transfer returns 512.
 * RESERVE_LAUNCH takes only the RECEIVE handle and selector. Returns 0
 * after physical reservation or a negative errno. Partial reservation can
 * survive an error. WRITE_DENIAL returns EAGAIN until reservation succeeds. */
/* AUDIT_IDENTITY takes the broker RECEIVE handle and a writable 24-byte
 * name/name_bytes output. All other payload fields are zero. On success
 * RAX is 0 and the output holds the 16-byte boot ID and broker process ID. */
/* REQUEST_SIZE takes only a RECEIVE handle attached to an authenticated runas
 * request. It returns the queued message size or EAGAIN if no message remains.
 * The sender may race the subsequent nonblocking receive. */
/* CREDENTIALS_BEGIN and END take the active login control with zero unused
 * fields. POLICY_GENERATION takes the scoped RECEIVE grant. PARENT and
 * RECOVER_COMPLETION also take the authenticated sender PID in account and
 * session in home_generation. PARENT writes name/name_bytes (32), and
 * RECOVER_COMPLETION takes the recorded child PID in home_inode and returns
 * its existing WAIT handle in the client's table. */
/* POLICY_SNAPSHOT takes the broker RECEIVE handle. Set name/name_bytes to
 * the resident policy output and home_inode to a disjoint writable array of
 * three u64 values (mount, entry, policy generation). Set all three fields to zero for a size
 * query. Returns policy bytes, or ERANGE if a supplied buffer is too small. */
/* POLICY_UPDATE is bootstrap-only. Account selects the action and
 * home_generation is zero for GENERATION/BEGIN or the returned generation
 * for COMMITTED/UNCERTAIN. All other payload fields are zero. */
/* RESERVE_TARGET uses the broker RECEIVE handle, name/name_bytes for the
 * counted login name, and home_inode for a writable 16-byte UUID. Success
 * returns a private principal handle. TAG_UPDATE uses a bootstrap login
 * control handle, action in account, and generation in home_generation
 * (zero for BEGIN; the returned generation for FINISH). */
/* LAUNCH_CONTEXT accepts a login control or runasd RECEIVE handle. It uses
 * account for the authenticated sender process,
 * home_generation for its origin generation, partition[0:8] for the hosted
 * terminal and name/name_bytes for this resident writable result.
 * FORGET_VERIFICATION takes the same selector with no output. */
typedef struct { uint64_t verification, terminal_verification, job_generation; } gultall_login_launch_context;
/* CAPTURE_EXECUTABLE takes the bootstrap origin control or runasd RECEIVE
 * handle, sender process in account,
 * sender generation in home_generation, and the counted executable pathname
 * in name/name_bytes. The first u64 in partition is the principal reservation.
 * The second is 1 for an absolute path protected against caller changes, or 0
 * for a path without that restriction. Returns a private witness handle.
 * Either trusted holder uses only its witness handle for REVALIDATE_EXECUTABLE.
 * It returns 0 on success. EXECUTABLE_LOCATION uses the same witness and
 * name/name_bytes for a writable buffer and its capacity (both zero to query).
 * It returns the immutable absolute source pathname's byte count. The output
 * has no NUL terminator. A short buffer returns -ERANGE without writing. */
_Static_assert(sizeof(gultall_login_launch_context)==24,"login launch context ABI");
typedef struct { gultall_login_desc base; uint8_t uuid[16]; } gultall_login_create_desc;
/* Qualification only. Bootstrap init and runasd use their private witnesses.
 * Keep all counted buffers resident. The returned wait handle belongs to
 * the authenticated client. Concurrent tags or filesystem edits can return
 * ESTALE. Bootstrap init may set the rewrite flag to qualify this fence.
 * The test operation selectors require a qualification kernel. */
#define GULTALL_RUNAS_SCRIPT_SOURCE "/dev/fd/runas-script"
#define GULTALL_LOGIN_BROKER_TEST_REWRITE 1
typedef struct {
    uint64_t size, version, flags, operation, witness, terminal;
    uint64_t session_epoch, terminal_epoch, job_epoch, deadline;
    uint64_t arguments, argument_count, environment, environment_count;
    uint64_t policy_generation;
} gultall_login_broker_test_desc;
_Static_assert(sizeof(gultall_login_broker_test_desc)==120,"broker test ABI");
static inline int64_t gultall_login_broker_test_spawn(const gultall_login_broker_test_desc *d) {
    return gultall_raw(53, (uint64_t)d, 0, 0);
}
/* Return the committed child ID, or ENOENT when the witness has no child. */
static inline int64_t gultall_login_broker_test_published(uint64_t witness) {
    const gultall_login_broker_test_desc d = {
        .size = sizeof d, .version = 3, .operation = GULTALL_LOGIN_BROKER_TEST_PUBLISHED,
        .witness = witness,
    };
    return gultall_raw(53, (uint64_t)&d, 0, 0);
}
/* Production launch uses version 4 and the nonzero allocated request
 * sequence after the version 3 prefix. Flags are zero for ordinary
 * delegation or 2 to request a one-shot remount grant after fresh owner
 * verification for the protected remount executable. Qualifying inspection still
 * uses version 3. Only runasd can use these private witness selectors. */
typedef struct { gultall_login_broker_test_desc base; uint64_t sequence; } gultall_runas_spawn_desc;
_Static_assert(sizeof(gultall_runas_spawn_desc)==128,"runas spawn ABI");
static inline int64_t gultall_runas_spawn(const gultall_runas_spawn_desc *d) {
    return gultall_raw(53, (uint64_t)d, 0, 0);
}
static inline int64_t gultall_runas_published(uint64_t witness) {
    const gultall_login_broker_test_desc d = {
        .size = sizeof d, .version = 3, .operation = GULTALL_LOGIN_RUNAS_PUBLISHED,
        .witness = witness,
    };
    return gultall_raw(53, (uint64_t)&d, 0, 0);
}
_Static_assert(sizeof(gultall_spawn_login_desc)==160 && sizeof(gultall_login_desc)==96 &&
               sizeof(gultall_login_create_desc)==112,"local login ABI");
/* Version 2, 112 bytes, init-only CREATE, VALIDATE_HOME or RESERVE_PRINCIPAL.
 * The latter passes the origin login control handle in base.handle.
 * Validation checks
 * the same binding without admitting a login. Supply the protected account UUID
 * along with the local ID, name, partition GUID, home inode and generation.
 * The descriptor and counted name must remain readable through return. */
static inline int64_t gultall_login_create(const gultall_login_create_desc *d) {
    return gultall_raw(53,(uint64_t)d,0,0);
}
/* Version 2, init-only PROVISION_HOME or PROVISION_ADMIN_HOME. Supply the
 * local ID, name and UUID. Include the partition GUID for ADMIN recovery.
 * base.handle names a writable pair of u64s for inode and generation.
 * The descriptor and name must be resident and readable. */
static inline int64_t gultall_login_provision_home(const gultall_login_create_desc *d) {
    return gultall_raw(53,(uint64_t)d,0,0);
}
/* PREPARE_TAGS takes the control handle and a sorted, counted array of
 * non-nil UUID bytes in name/name_bytes. PUBLISH_TAGS and DISCARD_TAGS
 * consume the prepared snapshot using the control handle. For all three
 * select the registered UUID through partition, or use zero for the origin.
 * Inputs must be resident and readable through return. Init owns CLOSE
 * and STATUS. CLOSE/STATUS return 0 active, 1 draining or 2 retired.
 * The self queries return 0 outside an active login. LOOKUP_DIRECTORY installs
 * a LOOKUP-only handle for the calling process's active login. */
static inline int64_t gultall_login_control(const gultall_login_desc *d) { return gultall_raw(53,(uint64_t)d,0,0); }
enum { GULTALL_LOGIN_ADMINISTRATOR_ACCOUNT = 1 };
/* Validate the broker-private remount witness. A non-NULL owner_uuid points
 * to 16 resident writable bytes for the designated machine owner's UUID. */
static inline int64_t gultall_runas_check_remount(uint64_t witness, unsigned char *owner_uuid) {
    const gultall_login_desc d = {
        .size = sizeof d, .version = 1, .operation = GULTALL_LOGIN_RUNAS_CHECK_REMOUNT,
        .handle = witness, .name = (uint64_t)owner_uuid, .name_bytes = owner_uuid ? 16 : 0,
    };
    return gultall_login_control(&d);
}
/* A null pointer with zero capacity queries the output size. Each copy
 * writes the header followed by sorted 16-byte tag UUIDs. The caller owns
 * the resident buffer and keeps it writable through the call. ERANGE leaves
 * the buffer untouched when membership grew between requests. */
typedef struct {
    uint32_t account, name_bytes;
    unsigned char name[32];
} gultall_identity_header;
_Static_assert(sizeof(gultall_identity_header) == 40, "identity header ABI");
static inline int64_t gultall_self_identity(void *output, uint64_t capacity) {
    gultall_login_desc d = {
        .size = sizeof d, .version = 1, .operation = GULTALL_LOGIN_SELF_IDENTITY,
        .name = (uint64_t)output, .name_bytes = capacity,
    };
    return gultall_login_control(&d);
}
static inline int64_t gultall_runas_executable_location(uint64_t witness, void *output, uint64_t capacity) {
    const gultall_login_desc d = {
        .size = sizeof(d), .version = 1, .operation = GULTALL_LOGIN_EXECUTABLE_LOCATION,
        .handle = witness, .name = capacity ? (uint64_t)output : 0, .name_bytes = capacity
    };
    return gultall_login_control(&d);
}
_Static_assert(sizeof(gultall_spawn_streams_desc)==152 && sizeof(gultall_pipe_ends)==16,"standard stream ABI");
_Static_assert(sizeof(gultall_spawn_console_desc)==128 && sizeof(gultall_startup_console)==96,"console launch ABI");

_Static_assert(sizeof(gultall_spawn_environment_desc)==88 && sizeof(gultall_startup_environment)==80,"environment ABI");
/* Pass a validated, live v3 or v4 startup record. Both share the environment
 * prefix. The returned array and its strings are borrowed startup storage. */
static inline uint64_t gultall_environment_count(const gultall_startup *s) { return ((const gultall_startup_environment*)s)->environment_count; }
static inline const char *const *gultall_environment_strings(const gultall_startup *s) { return (const char *const *)((const gultall_startup_environment*)s)->envp; }
typedef struct { uint64_t size, version, flags, handles, count, deadline_ns, result, reserved; } gultall_wait_desc;
typedef struct { uint64_t size, version, index, process_id, kind, status, detail, reserved; } gultall_wait_result;
/* See SYSCALLS.md call 38 for descriptor and counted-input requirements.
 * Console v3 may request a new job with the flags above. Publication from
 * a closed job returns ECANCELED, including when requesting a new job.
 * Snapshot-capable images can fault in private pages after publication.
 * An allocation failure in a userspace page fault reports
 * GULTALL_PROCESS_OUT_OF_MEMORY to process_wait. A failed ext4 page read
 * reports GULTALL_PROCESS_FAULTED, vector 14.
 * Virtio-fs executables are staged eagerly and may reflect concurrent host
 * writes. Validation and mapping use those same private bytes. A short
 * virtio-fs transfer or disk/transport read failure returns EIO before
 * publishing a child. A #! directive can name one absolute native ELF
 * interpreter and one optional literal argument. Child argv becomes
 * interpreter, optional argument, original path, original argv tail.
 * Malformed ELF or shebang (including a second shebang) returns ENOEXEC.
 * Missing interpreters return ENOENT; other lookup errors propagate.
 * The interpreter reopens the source with the child's ordinary authority.
 * A local endpoint RECEIVE startup grant returns EACCES.
 * See call 38 for header bounds, layouts, registers and input lifetimes. */
static inline int64_t gultall_process_spawn(uint64_t descriptor) { return gultall_raw(38,descriptor,0,0); }
/* A finite wait with count zero requires a writable result but allocates no
 * wait backing. See SYSCALLS.md call 39 for deadlines and errors. */
static inline int64_t gultall_process_wait(uint64_t descriptor) { return gultall_raw(39,descriptor,0,0); }
#define GULTALL_POWER_SHUTDOWN 1
#define GULTALL_POWER_REBOOT 2
#define GULTALL_POWER_REMOUNT_ROOT 3
/* Call 59 borrows the descriptors and tables during capture. Only the
 * packaged live installer can capture and confirm its process-bound plan. */
typedef struct {
    uint64_t size, version, flags, disk, revision, plan;
} gultall_install_review_disk;
typedef struct {
    uint64_t size, version, flags, reinstall, count, disks;
} gultall_install_review_desc;

static inline int64_t gultall_install_review_submit(const gultall_install_review_desc *desc) {
    return gultall_raw(59, 0, (uint64_t)(uintptr_t)desc, 0);
}
static inline int64_t gultall_install_review_confirm(uint64_t review) {
    return gultall_raw(59, 3, review, 1);
}
static inline int64_t gultall_install_review_abort(uint64_t review) {
    return gultall_raw(59, 5, review, 0);
}

/* This operation requires an eligible active local login. An installed
 * delegated Administrator is eligible while direct sign-in is disabled.
 * The verified pre-login greeter may request power. A native foreground
 * command from the protected recovery shell can request its bound action. An unlock
 * greeter receives EACCES. Refusal/preflight errors are negative errno.
 * Mapped writeback can return ENOSPC (-28) for missing blocks or E2BIG
 * (-7) for journal capacity, leaving the session usable. After services
 * retire, final mapped flush failure emits diagnostics and halts. */
static inline int64_t gultall_local_power_request(uint64_t action) {
    return gultall_raw(54, 1, action, 0);
}
/* Attempt the same authorized action even if volume preflight reports EIO.
 * ENOSPC and E2BIG still return to the requester. After service retirement,
 * final mapped flush failure emits diagnostics and proceeds to firmware.
 * Recent writes to failed volumes may be lost. */
static inline int64_t gultall_local_power_force(uint64_t action) {
    return gultall_raw(54, 5, action, 0);
}
static inline int64_t gultall_local_power_wait(void) { return gultall_raw(54, 2, 0, 0); }
static inline int64_t gultall_local_power_serve(void) { return gultall_raw(54, 3, 0, 0); }
static inline int64_t gultall_local_logout(void) { return gultall_raw(54, 4, 0, 0); }
static inline int64_t gultall_ioctl(uint64_t handle, uint64_t op, uint64_t arg) { return gultall_raw(37, handle, op, arg); }

typedef struct {
    uint64_t size, version, flags, path, length;
} gultall_ramfs_request;
_Static_assert(sizeof(gultall_ramfs_request) == 40, "ramfs ioctl request ABI");
#define GULTALL_RAMFS_MOUNT 0x500
#define GULTALL_RAMFS_UNMOUNT 0x501

/* Pass a METADATA directory handle as the path base. The request and its
 * counted path must remain readable until the call returns. */
static inline int64_t gultall_ramfs_ioctl(uint64_t directory, uint64_t operation,
                                           const gultall_ramfs_request *request) {
    return gultall_ioctl(directory, operation, (uint64_t)(uintptr_t)request);
}
/* Native block-device ioctls (call 37). */
enum {
    GULTALL_DISK_INFO = 0x400, GULTALL_DISK_PARTITION, GULTALL_DISK_REPLACE_GPT,
    GULTALL_DISK_FORMAT_EXT4, GULTALL_DISK_MOUNT, GULTALL_DISK_RESCAN,
    GULTALL_DISK_MOUNT_PATH, GULTALL_DISK_UNMOUNT, GULTALL_DISK_QUERY_MOUNT_PATH,
    GULTALL_DISK_CHECK, GULTALL_DISK_REPAIR, GULTALL_DISK_NEXT_RECOVERY_FILE, GULTALL_DISK_RECOVER_FILE,
    GULTALL_DISK_GPT_BOUNDS, GULTALL_DISK_GPT_APPEND, GULTALL_DISK_GPT_TABLE, GULTALL_DISK_GPT_WRITE,
    GULTALL_DISK_FORMAT_CAPACITY, GULTALL_DISK_INSTALL_RESERVE, GULTALL_DISK_INSTALL_COMMIT,
    GULTALL_DISK_INSTALL_FORMAT, GULTALL_DISK_INSTALL_RELEASE, GULTALL_DISK_INSTALL_MOUNT,
    GULTALL_DISK_INSTALL_SEAL, GULTALL_DISK_INSTALL_FILE, GULTALL_DISK_INSTALL_ESP_BEGIN,
    GULTALL_DISK_INSTALL_ESP_WRITE, GULTALL_DISK_INSTALL_ESP_FLUSH,
    GULTALL_DISK_INSTALL_ESP_VERIFY, GULTALL_DISK_INSTALL_ESP_READ,
    GULTALL_DISK_FORMAT_FAT32, GULTALL_DISK_FORMAT_EXFAT,
    GULTALL_VOLUME_RECEIVE, GULTALL_VOLUME_REPLY, GULTALL_VOLUME_GEOMETRY,
    GULTALL_VOLUME_READ, GULTALL_VOLUME_WRITE, GULTALL_VOLUME_FLUSH,
    /* Read a mounted label or probe an unmounted removable partition. */
    GULTALL_DISK_QUERY_LABEL
};
/* A format cursor of 1 validates the optional counted UTF-8 volume label
 * and target revision without writing the disk. */
#define GULTALL_DISK_FORMAT_VALIDATE_LABEL UINT64_C(1)
/* Confined filesystem worker ioctl bounds: Receive requires exactly
 * GULTALL_VOLUME_MESSAGE_BYTES, Reply accepts GULTALL_VOLUME_REPLY_MIN_BYTES
 * through GULTALL_VOLUME_MESSAGE_BYTES, and Read/Write remain capped at
 * GULTALL_VOLUME_SECTOR_MAX_BYTES. */
enum {
    GULTALL_VOLUME_MESSAGE_BYTES = 36864,
    GULTALL_VOLUME_REPLY_MIN_BYTES = 16,
    GULTALL_VOLUME_SECTOR_MAX_BYTES = 4096,
};
enum { GULTALL_DISK_BUSY=1, GULTALL_DISK_GPT=2, GULTALL_DISK_MAP_UNAVAILABLE=4, GULTALL_DISK_LONG_MOUNT_PATH=8, GULTALL_DISK_HOTPLUG=16, GULTALL_DISK_MBR=32, GULTALL_DISK_WHOLE_VOLUME=64 };
#define GULTALL_DISK_MOUNT_READ_ONLY 1
#define GULTALL_DISK_MOUNT_SESSION 2
typedef struct {
    uint64_t size, version, flags, revision, cursor, buffer, length;
} gultall_disk_request;
_Static_assert(sizeof(gultall_disk_request) == 56, "block ioctl request ABI");
typedef struct {
    uint64_t function, blocks, logical_size, namespace_id, revision, index, first, flags;
    uint8_t guid[16], kind[16], model[40], serial[20], name[32], alias[32], mount[260];
} gultall_disk_info;
typedef struct { uint64_t first, last, entries, alignment; } gultall_gpt_bounds;
typedef struct { uint64_t first, blocks; } gultall_gpt_range;
typedef struct { uint64_t block_bytes, blocks, free_blocks, free_inodes; } gultall_format_capacity;
_Static_assert(sizeof(gultall_format_capacity) == 32, "ext4 format capacity ABI");
enum { GULTALL_INSTALL_CURRENT_GPT, GULTALL_INSTALL_EDIT_GPT, GULTALL_INSTALL_INITIALIZE_GPT };
#define GULTALL_INSTALL_INSPECT_RETAINED 2
#define GULTALL_INSTALL_VERIFY_ACCOUNTS 3
typedef struct {
    uint64_t size, version, flags, edit, table, esp, root, fresh_data, retained_data;
} gultall_install_plan;
_Static_assert(sizeof(gultall_install_plan) == 72, "installation plan ABI");
enum { GULTALL_INSTALL_MKDIR=1, GULTALL_INSTALL_CREATE, GULTALL_INSTALL_SYMLINK,
       GULTALL_INSTALL_WRITE, GULTALL_INSTALL_READ, GULTALL_INSTALL_STAT, GULTALL_INSTALL_READLINK,
       GULTALL_INSTALL_MKDIR_OWNED };
typedef struct {
    uint64_t size, version, flags, action, path, path_length, mode, offset, buffer, length;
} gultall_install_file;
typedef struct { uint64_t kind, mode, size; } gultall_install_stat;
typedef struct { gultall_install_stat stat; uint64_t owner, inode, generation; } gultall_install_binding;
_Static_assert(sizeof(gultall_install_file) == 80 && sizeof(gultall_install_stat) == 24
    && sizeof(gultall_install_binding) == 48, "installer file ABI");
#define GULTALL_GPT_ENTRIES 128
typedef struct {
    uint8_t type[16], id[16];
    uint64_t first, last, attributes;
    uint16_t name[36];
} gultall_gpt_entry;
_Static_assert(sizeof(gultall_gpt_bounds) == 32 && sizeof(gultall_gpt_range) == 16, "GPT edit ABI");
_Static_assert(sizeof(gultall_gpt_entry) == 128, "GPT entry ABI");
enum { GULTALL_CHECK_CLEAN, GULTALL_CHECK_PENDING, GULTALL_CHECK_DAMAGED, GULTALL_CHECK_REPAIRED };
enum {
    GULTALL_CHECK_SUPERBLOCK=1, GULTALL_CHECK_JOURNAL, GULTALL_CHECK_ALLOCATION,
    GULTALL_CHECK_INODE, GULTALL_CHECK_DIRECTORY
};
enum {
    GULTALL_REPAIRED_REPLAY=1, GULTALL_REPAIRED_SUPERBLOCK=2, GULTALL_REPAIRED_RECOVERY_FLAG=4,
    GULTALL_REPAIRED_ORPHANS=8
};
/* 40-byte Check (0x409) and Repair (0x40a) result. When area is
 * GULTALL_CHECK_JOURNAL, subject is 0 if no specific journal record is
 * identified, or packs the offending 32-bit sequence in the high 32 bits
 * (subject >> 32) and the 32-bit logical journal block in the low 32 bits
 * (subject & 0xffffffffu). For allocation, inode and directory areas, subject
 * is the zero-based group or inode number where meaningful. */
typedef struct { uint64_t status, area, subject, actions, cause; } gultall_check_info;
typedef struct { uint64_t inode, bytes; } gultall_recovery_file;
_Static_assert(sizeof(gultall_check_info) == 40 && sizeof(gultall_recovery_file) == 16,
               "filesystem check ABI");
/* Call 37 takes the open disk or partition handle in RDI, operation in RSI
 * and readable request in RDX (size=56, version=1, flags=0). RAX is signed.
 * Clobbers RCX, R11, flags and memory. Mount path reads
 * length path bytes from buffer. Its revision is zero or the exact target's
 * METADATA handle for approved coverage. Unmount uses the CONTROL partition
 * handle and flushes pending mapped data before detach. Mapped ENOSPC (-28)
 * and E2BIG (-7) leave the volume mounted. Query mount path writes counted bytes to resident writable storage
 * and returns their length. Check and repair write gultall_check_info. Repair
 * takes the confirmed disk revision. Check requires revision zero. Both
 * require cursor zero. NEXT_RECOVERY_FILE requires revision zero, takes the
 * preceding u32 inode in cursor and writes gultall_recovery_file only on
 * return 1. RECOVER_FILE uses cursor for the u32 inode and revision for the
 * destination handle with WRITE and TRUNCATE. Its buffer and length are zero.
 * All four require an unmounted Linux GPT partition. With the required
 * rights, a non-block handle returns EOPNOTSUPP, and a whole disk without a
 * partition selected returns EINVAL. GPT_BOUNDS writes a resident writable
 * gultall_gpt_bounds on return 1. GPT_APPEND reads a counted array of
 * gultall_gpt_range (length in bytes) and returns 0 after verified publication.
 * Both use a whole-disk handle, the Info revision, and cursor zero. Append
 * requires CONTROL and an unmounted disk and can partially update GPT on I/O
 * failure. GPT_TABLE copies 128 entries to a resident writable array and
 * returns 1. GPT_WRITE reads the same array and returns 0 after verification.
 * Both use the whole disk and revision. GPT_TABLE requires a zero cursor.
 * GPT_WRITE uses cursor zero to edit a verified GPT or one to initialize.
 * Zero PARTUUID requests generation. Replace verifies the media against
 * the published map after checking the revision; a mismatch returns ESTALE
 * before node retirement. For Append, Write and Replace, GUID generation
 * returns EOPNOTSUPP if the CPU lacks RDRAND and EIO if generation fails.
 * FORMAT_CAPACITY takes a whole disk with METADATA, the Info revision and
 * a proposed sector count in cursor. It writes a 32-byte resident capacity
 * record and returns 1 without accessing media. ENOSPC means too small and
 * EOPNOTSUPP means unsupported geometry. Revision mismatch returns ESTALE.
 * Mount path returns EACCES if covering an entry in a sticky directory
 * when the caller owns neither the directory nor the covered entry.
 * INSTALL operations and ESP_READ require the packaged Bitblast executable
 * in an active live session. EACCES reports missing authorization. Installed
 * missing-data recovery rejects block CONTROL operations with EACCES.
 * INSTALL_RESERVE uses whole-disk CONTROL, the Info revision, cursor zero,
 * and a readable gultall_install_plan (size=72, version=1, flags=0). GPT edits
 * include a readable array of 128 entries. The other INSTALL operations
 * use the same open in the admitting process with zero request fields,
 * except INSTALL_FORMAT and INSTALL_MOUNT take a CONTROL partition handle in
 * cursor. MOUNT uses revision 0 for writing, 1 for checking a new volume,
 * and GULTALL_INSTALL_INSPECT_RETAINED for the reserved retained partition.
 * Inspection issues no writes or flushes. Pending restoration or replay returns EBUSY.
 * Retained inspection validates the account store in the kernel and permits
 * only sealing or releasing the mount. FILE returns EACCES on this mount.
 * Retained account errors include ENOENT, EBADMSG, EOPNOTSUPP and ESTALE.
 * INSTALL_VERIFY_ACCOUNTS validates a sealed fresh data partition with the
 * same errors and then permits readback. A different role returns EACCES.
 * A dirty journal without an ext4 recovery flag returns EIO. INSTALL_FILE
 * takes a readable gultall_install_file in buffer (size/length 80, version 1,
 * flags 0), and returns 0 for creation or bytes transferred. Counted
 * paths above 256 bytes, ext4 creation names above 255 bytes, and a
 * 4096-byte non-NUL symlink target return ENAMETOOLONG. Symlink targets
 * can contain 1–4095 non-NUL bytes. Output must be resident and writable.
 * File data and ESP chunks are limited to 4 KiB per call.
 * INSTALL_STAT takes a 24-byte gultall_install_stat or 48-byte
 * gultall_install_binding output. INSTALL_MKDIR_OWNED creates a mode-0700
 * directory on the writable fresh data volume. Offset is a nonzero u32 local
 * owner ID, mode is zero, and buffer names the readable 16-byte non-nil
 * owner UUID with length 16. Read-only mounts return EROFS and the writable
 * root mount returns EACCES.
 * ESP_BEGIN uses the partition handle in cursor and image size in
 * length. ESP_WRITE/VERIFY use revision for byte offset and a readable chunk.
 * ESP_READ uses the offline ESP CONTROL handle, Info revision, logical LBA
 * in cursor and a resident writable byte-addressable output with a length
 * in whole logical sectors. Other stages
 * return 0. See docs/SYSCALLS.md for roles, exclusion and errors.
 * Keep buffers valid and synchronize concurrent accesses.
 * See docs/SYSCALLS.md for fields and errors. */
static inline int64_t gultall_disk_ioctl(uint64_t handle, uint64_t operation,
                                       const gultall_disk_request *request) {
    return gultall_ioctl(handle, operation, (uint64_t)(uintptr_t)request);
}

#define GULTALL_STORAGE_MOUNT 1
#define GULTALL_STORAGE_MEDIA 2
#define GULTALL_MEDIA_UNKNOWN 0
#define GULTALL_MEDIA_FIXED 1
#define GULTALL_MEDIA_REMOVABLE 2
#define GULTALL_STORAGE_EXT4 1
#define GULTALL_STORAGE_RAMFS 2
#define GULTALL_STORAGE_DEVFS 3
#define GULTALL_STORAGE_VIRTIOFS 4
#define GULTALL_STORAGE_EMPTY 5
#define GULTALL_STORAGE_SYSFS 6
typedef struct {
    uint64_t size, version, flags, handle, result, mount_path, capacity;
} gultall_storage_desc;
typedef struct {
    uint64_t mount_id, backend, allocated_bytes, total_bytes, free_bytes, path_bytes;
    uint8_t volume[32], device[32];
} gultall_storage_info;
_Static_assert(sizeof(gultall_storage_desc) == 56 && sizeof(gultall_storage_info) == 112,
               "storage reporting ABI");
/* All modes require METADATA on the handle and current caller authority on
 * the inode, including through a retained or transferred handle (EACCES).
 * Flag zero reports allocated bytes (UINT64_MAX for virtio-fs) in a 112-byte
 * gultall_storage_info record and requires zero mount_path and capacity.
 * STORAGE_MOUNT (1) reports the 112-byte record and counted path, native
 * block names and ext4 capacity.
 * STORAGE_MEDIA (2) writes one little-endian uint64_t media class
 * (MEDIA_UNKNOWN=0, MEDIA_FIXED=1, MEDIA_REMOVABLE=2) to result and requires
 * zero mount_path and capacity. Combined flags 3 return EINVAL (-22);
 * unknown flag bits or versions return EOPNOTSUPP (-95).
 * The readable descriptor and each separate resident writable output must
 * live through the call. Returns zero or negative errno and leaves outputs
 * untouched on failure, including EFAULT and ERANGE for a short path buffer. */
static inline int64_t gultall_storage(uint64_t descriptor) { return gultall_raw(50, descriptor, 0, 0); }
/* Call 47 takes POWER_REMOUNT_ROOT in RDI and returns signed RAX, zero on
 * success. RSI/RDX are ignored. Standard syscall clobbers apply.
 * Live bootstrap init and an active brokered caller with an unused
 * remount grant are eligible.
 * Ineligible callers, including a child with a consumed grant, get EACCES
 * before action validation. An eligible caller with another selector gets
 * EINVAL. A valid brokered attempt consumes the grant before storage I/O.
 * Use the local power request (call 54) for shutdown and reboot. */
static inline int64_t gultall_power_transition(uint64_t action) { return gultall_raw(47, action, 0, 0); }

static inline uint64_t gultall_monotonic_time(void) { return (uint64_t)gultall_raw(40,0,0,0); }
_Static_assert(sizeof(gultall_arg)==16, "spawn ABI");
_Static_assert(sizeof(gultall_wait_desc)==64 && sizeof(gultall_wait_result)==64, "wait ABI");
_Static_assert(sizeof(gultall_startup_grant)==24, "startup grant ABI");
#define GULTALL_ENDPOINT_SENSITIVE UINT64_C(1)
typedef struct { uint64_t size, version, flags, slots, maximum; } gultall_endpoint_desc;
typedef struct { uint64_t size, version, flags, directory, name, name_bytes, object, rights; } gultall_publish_desc;
typedef struct { uint64_t size, version, flags, directory, name, name_bytes, type, rights; } gultall_open_desc;
typedef struct { uint64_t size, version, flags, endpoint, buffer, bytes; } gultall_message_desc;
#define GULTALL_MUTEX 1
#define GULTALL_SEMAPHORE 3
#define GULTALL_OBSERVE 1 /* reserved for mutexes/semaphores */
#define GULTALL_ACQUIRE 2
#define GULTALL_RELEASE 4
#define GULTALL_ENDPOINT 4
#define GULTALL_DIRECTORY 5
#define GULTALL_SEND 1
#define GULTALL_RECEIVE 2
#define GULTALL_SHUTDOWN 4
#define GULTALL_LOOKUP 1
#define GULTALL_PUBLISH 2
#define GULTALL_WAIT 1
#define GULTALL_OPEN_UNLINK 2
_Static_assert(sizeof(gultall_startup) == 64, "startup ABI");
_Static_assert(sizeof(gultall_endpoint_desc) == 40, "endpoint ABI");
_Static_assert(sizeof(gultall_publish_desc) == 64, "publish ABI");
_Static_assert(sizeof(gultall_open_desc) == 64, "open ABI");
_Static_assert(sizeof(gultall_message_desc) == 48, "message ABI");
static inline int64_t gultall_endpoint_create(uint64_t descriptor) { return gultall_raw(17, descriptor, 0, 0); }
/* Returns a rightless typed object handle with exact publication/unlink authority.
 * Publishing a local endpoint RECEIVE right returns EACCES. */
static inline int64_t gultall_object_publish(uint64_t descriptor) { return gultall_raw(18, descriptor, 0, 0); }
static inline int64_t gultall_object_open(uint64_t descriptor) { return gultall_raw(19, descriptor, 0, 0); }
/* Allocation-free unlink of this handle's publication; does not close the handle. */
static inline int64_t gultall_object_unlink(uint64_t handle) { return gultall_raw(20, handle, 0, 0); }
/* A destination that requires a local reply returns EACCES. */
static inline int64_t gultall_message_send(uint64_t descriptor) { return gultall_raw(21, descriptor, 0, 0); }
/* The full 48-byte descriptor must be resident/readable. Delivered bytes need
 * resident writable destination backing; absent pages return EFAULT, no population. */
static inline int64_t gultall_message_receive(uint64_t descriptor) { return gultall_raw(22, descriptor, 0, 0); }
static inline int64_t gultall_endpoint_shutdown(uint64_t handle) { return gultall_raw(23, handle, 0, 0); }
/* Attachment API, version 1. Send copies authority; received handles are unbound.
 * Receive buffers and descriptor must be resident. Output ranges must be disjoint.
 * On failure no handles become usable and the complete message remains queued. */
typedef struct { uint64_t size, version, flags, slots, maximum, attachments; } gultall_endpoint_ex_desc;
/* Mutually exclusive call 24 flags. LOCAL_RECEIVE retains RECEIVE in the
 * creator. REQUIRE_LOCAL_REPLY accepts only call 25 sends with one SEND
 * attachment to the sender's own LOCAL_RECEIVE endpoint. */
enum { GULTALL_ENDPOINT_LOCAL_RECEIVE = 1, GULTALL_ENDPOINT_REQUIRE_LOCAL_REPLY = 2 };
typedef struct { uint64_t handle, rights; } gultall_attachment;
typedef struct { uint64_t size, version, flags, endpoint, buffer, bytes, attachments, count; } gultall_send_ex_desc;
typedef struct { uint64_t size, version, flags, endpoint, buffer, bytes, handles, count, result; } gultall_receive_ex_desc;
typedef struct { uint64_t bytes, handles; } gultall_message_result;
_Static_assert(sizeof(gultall_endpoint_ex_desc) == 48, "extended endpoint ABI");
_Static_assert(sizeof(gultall_attachment) == 16, "attachment ABI");
_Static_assert(sizeof(gultall_send_ex_desc) == 64, "extended send ABI");
_Static_assert(sizeof(gultall_receive_ex_desc) == 72, "extended receive ABI");
_Static_assert(sizeof(gultall_message_result) == 16, "message result ABI");
static inline int64_t gultall_endpoint_create_ex(uint64_t descriptor) { return gultall_raw(24, descriptor, 0, 0); }
/* Sealed surface attachments require exactly SURFACE_READ (zero is EINVAL).
 * A scoped grant requires a destination in the same login (EACCES otherwise).
 * Missing or ineligible required local reply and local RECEIVE export return EACCES.
 * Surface producers cannot be attached (EOPNOTSUPP). */
static inline int64_t gultall_message_send_ex(uint64_t descriptor) { return gultall_raw(25, descriptor, 0, 0); }
/* Bootstrap init can set this flag on a login-service receive descriptor.
 * Its result range then holds 88 bytes, including the kernel's send-time
 * identity snapshot. Use those fields only after successful delivery. */
/* NONBLOCK returns EAGAIN in place of waiting on the receive queue. */
enum { GULTALL_RECEIVE_INCLUDE_SENDER = 1, GULTALL_RECEIVE_NONBLOCK = 2 };
typedef struct {
    uint64_t account, session;
    uint8_t effective[16], origin[16];
    uint64_t process, transition;
    uint64_t terminal; /* Bound or inherited hosted terminal instance. Zero means none. */
} gultall_message_sender;
typedef struct {
    uint64_t bytes, handles;
    gultall_message_sender sender;
} gultall_authenticated_message_result;
_Static_assert(sizeof(gultall_authenticated_message_result)==88,"authenticated receive ABI");
static inline int64_t gultall_message_receive_ex(uint64_t descriptor) { return gultall_raw(26, descriptor, 0, 0); }

/* Call 71 returns the calling process's boot-local identifier, shared by its threads. */
static inline uint64_t gultall_process_id(void) { return (uint64_t)gultall_raw(71, 0, 0, 0); }
/* Call 73 returns the hosted pid for self (zero) or a WAIT completion. */
static inline int64_t gultall_hosted_pid(uint64_t completion) {
    return gultall_raw(73, completion, 0, 0);
}
/* Call 72 checks R=1, W=2, X=4 against the current caller and resolved path.
 * Mask zero checks lookup alone. Keep the counted path readable and
 * synchronize edits through return. Returns zero or negative errno.
 * A byte count above INT64_MAX returns EOVERFLOW. No handle is granted. */
static inline int64_t gultall_fs_access(const char *path, uint64_t bytes, uint64_t mask) {
    return gultall_raw(72, (uint64_t)path, bytes, mask);
}

/* Filesystem ABI v1: paths/names are counted bytes, without NUL.
 * File open/create pins the effective private-home binding at acquisition.
 * Metadata and I/O enforce that binding for the caller, including after transfer.
 * FS_CREATE is create-exclusive. All output mappings must be resident/writable.
 * I/O returns a confirmed prefix on later failure. On virtio-fs an unanswered
 * mutation can return EIO (-5) with an unknown host outcome. Acknowledged writes
 * are visible on the host; close does not perform host fsync. Host access and
 * size failures can return EACCES (-13) and EFBIG (-27). See docs/SYSCALLS.md. */
#define GULTALL_FS_READ 1
#define GULTALL_FS_WRITE 2
#define GULTALL_FS_ENUMERATE 4
#define GULTALL_FS_METADATA 8
#define GULTALL_FS_TRUNCATE 16
#define GULTALL_FS_CONTROL 32
#define GULTALL_FS_CREATE 1
#define GULTALL_FS_DIRECTORY 2
/* Retain a bare final link. A trailing separator follows it and requires a
 * directory. With FS_REGULAR, reject a bare final link with EINVAL and allow
 * regular-file rights. Otherwise allow only METADATA and directory ENUMERATE.
 * Incompatible with FS_CREATE. */
#define GULTALL_FS_NOFOLLOW 4
/* Native regular-file append requires WRITE and permits CREATE. fs_write
 * requires offset zero. Standard output bindings honor append mode. */
#define GULTALL_FS_APPEND 8
/* The path selects a ramfs directory. Return an unnamed file with WRITE.
 * Use this flag alone, with regular-file rights and no input authority. */
#define GULTALL_FS_TEMPORARY 16
/* Open an existing regular file. Add FS_NOFOLLOW to reject a bare final link
 * in the same call that opens the checked file. */
#define GULTALL_FS_REGULAR 32
/* Bootstrap-only read open through protected native service bindings.
 * Permits only READ/METADATA with no other flags or authority handle;
 * invalid flag/rights combinations return EINVAL (-22) before the
 * bootstrap privilege check (EACCES, -13). */
#define GULTALL_FS_PROTECTED_SERVICE 64
/* Require a writable journaled ext4 parent before exclusive regular-file
 * creation. Must be combined with FS_CREATE and rejects DIRECTORY, NOFOLLOW,
 * TEMPORARY, REGULAR, and PROTECTED_SERVICE with EINVAL (-22) before
 * privilege or mount checks. Authorized under parent mutation/search without
 * requiring FS_METADATA; rejects non-ext4 mounts with EOPNOTSUPP (-95) and
 * read-only ext4 with EROFS (-30) before creating a name. */
#define GULTALL_FS_STAGE 128
/* Atomically create a new ext4 regular file or directory with the persistent
 * security.quarantine mark. Must be combined with FS_CREATE; rejects NOFOLLOW,
 * TEMPORARY, REGULAR, and PROTECTED_SERVICE with EINVAL (-22). Rejects non-ext4
 * mounts with EOPNOTSUPP (-95) and read-only ext4 with EROFS (-30) before
 * publishing a name. */
#define GULTALL_FS_QUARANTINE 256
/* Call 27 v1/v3/v6 opt-in shared cursor. V3 requires exclusive FS_CREATE and
 * an explicit creation ACL. Writable v1 files may also use FS_SYNC. */
#define GULTALL_FS_HOSTED_CURSOR 512
/* Call 27 v1 or hosted v6. Follow links and create a missing regular-file
 * leaf exclusively under its resolved parent, or open the existing file.
 * Permits native APPEND or HOSTED_CURSOR according to their usual rules.
 * Writable v1 opens may also use FS_SYNC with either permitted cursor mode.
 * Rejects other flags and CONTROL. Truncation requires a separate call. */
#define GULTALL_FS_CREATE_OR_OPEN 1024
/* Call 27 v1 regular-file open. Complete native ext4 writes durably.
 * Requires WRITE and rejects DIRECTORY and CONTROL. */
#define GULTALL_FS_SYNC 2048
#define GULTALL_FS_IO_CURSOR 4
#define GULTALL_FS_REMOVE_DIRECTORY 1
#define GULTALL_FS_FILE_KIND 1
#define GULTALL_FS_DIRECTORY_KIND 2
#define GULTALL_FS_DEVICE_KIND 3
#define GULTALL_FS_SYMLINK_KIND 4
typedef struct { uint64_t size, version, flags, path, path_bytes, rights; } gultall_fs_open_desc;
/* Call 27 v4, FS_REGULAR | FS_NOFOLLOW, rights restricted to READ and METADATA. */
typedef struct { gultall_fs_open_desc base; uint64_t directory; } gultall_fs_open_child_desc;
/* Call 27 version 6. Resolve the path relative to a retained directory. */
typedef gultall_fs_open_child_desc gultall_fs_open_hosted_desc;
_Static_assert(sizeof(gultall_fs_open_child_desc) == 56, "child open ABI");
typedef struct { gultall_fs_open_desc base; uint64_t authority; } gultall_fs_open_authorized_desc;
_Static_assert(sizeof(gultall_fs_open_desc) == 48, "filesystem ABI");
_Static_assert(sizeof(gultall_fs_open_authorized_desc) == 56, "filesystem ABI");
typedef struct { uint64_t size, version, flags, path, path_bytes; } gultall_fs_path_desc;
_Static_assert(sizeof(gultall_fs_path_desc) == 40, "filesystem ABI");
typedef struct {
    uint64_t size, version, flags, path, path_bytes, expected_instance, expected_inode;
} gultall_fs_remove_expected_desc;
_Static_assert(sizeof(gultall_fs_remove_expected_desc) == 56, "filesystem ABI");
typedef struct {
    uint64_t size, version, flags, path, path_bytes, handle;
} gultall_fs_remove_handle_desc;
_Static_assert(sizeof(gultall_fs_remove_handle_desc) == 48, "filesystem ABI");
typedef struct { uint64_t size, version, flags, handle, buffer, bytes, offset; } gultall_fs_io_desc;
_Static_assert(sizeof(gultall_fs_io_desc) == 56, "filesystem ABI");
typedef struct { uint64_t size, version, flags, handle, output; } gultall_fs_metadata_desc;
_Static_assert(sizeof(gultall_fs_metadata_desc) == 40, "filesystem ABI");
typedef struct { uint64_t size, version, flags, handle, cookie, buffer, capacity, result; } gultall_fs_enumerate_desc;
_Static_assert(sizeof(gultall_fs_enumerate_desc) == 64, "filesystem ABI");
typedef struct { uint64_t size, version, flags, handle, bytes; } gultall_fs_truncate_desc;
_Static_assert(sizeof(gultall_fs_truncate_desc) == 40, "filesystem ABI");
typedef struct { uint64_t size, version, flags, buffer, capacity; } gultall_fs_buffer_desc;
/* Call 36 v2, flags zero; writes the counted name of the retained directory. */
typedef struct { gultall_fs_buffer_desc base; uint64_t directory; } gultall_fs_directory_path_desc;
_Static_assert(sizeof(gultall_fs_directory_path_desc) == 48, "directory path ABI");
_Static_assert(sizeof(gultall_fs_buffer_desc) == 40, "filesystem ABI");
#define GULTALL_FS_RENAME_SOURCE_DIRECTORY 1
#define GULTALL_FS_RENAME_NO_REPLACE 2
#define GULTALL_FS_RENAME_MATCH_SOURCE 4
#define GULTALL_FS_RENAME_MATCH_DEST 8
#define GULTALL_FS_RENAME_PRESERVE_DEST_ACL 16
typedef struct { uint64_t size, version, flags, old_path, old_path_bytes, new_path, new_path_bytes; } gultall_fs_rename_desc;
_Static_assert(sizeof(gultall_fs_rename_desc) == 56, "filesystem ABI");
typedef struct {
    uint64_t size, version, flags, old_path, old_path_bytes, new_path, new_path_bytes,
        expected_source_instance, expected_source_inode,
        expected_dest_instance, expected_dest_inode;
} gultall_fs_rename_expected_desc;
_Static_assert(sizeof(gultall_fs_rename_expected_desc) == 88, "filesystem ABI");
typedef struct { uint64_t size, version, flags, target, target_bytes, path, path_bytes; } gultall_fs_symlink_desc;
_Static_assert(sizeof(gultall_fs_symlink_desc) == 56, "filesystem ABI");
typedef struct { uint64_t instance, inode, kind, bytes; } gultall_fs_metadata;
_Static_assert(sizeof(gultall_fs_metadata) == 32, "filesystem ABI");
typedef struct { uint64_t inode, kind, name_bytes, next_cookie; } gultall_fs_entry;
_Static_assert(sizeof(gultall_fs_entry) == 32, "filesystem ABI");
/* Version 2 of fs_stat and fs_enumerate appends advisory flags at byte 32.
 * The hint reports native ext4 execute bits and ramfs inventory markers. */
#define GULTALL_FS_EXECUTABLE_HINT 1
typedef struct { gultall_fs_metadata base; uint64_t flags; } gultall_fs_metadata_v2;
typedef struct { gultall_fs_entry base; uint64_t flags; } gultall_fs_entry_v2;
/* Version 4 fs_stat samples/waits for a directory entry change on an
 * ENUMERATE handle. since=0 samples; otherwise waits for a different value.
 * CANCEL permanently retires waits on this open. Supply zero output and since. */
typedef struct {
    uint64_t size, version, flags, handle, output, since;
} gultall_fs_directory_watch_desc;
_Static_assert(sizeof(gultall_fs_directory_watch_desc) == 48, "directory change ABI");
#define GULTALL_FS_DIRECTORY_WATCH_CANCEL UINT64_C(1)

/* Version 3 fs_stat returns signed Unix UTC seconds. INT64_MIN means absent. */
typedef struct {
    gultall_fs_metadata_v2 base;
    int64_t created, modified, accessed;
} gultall_fs_metadata_v3;
_Static_assert(sizeof(gultall_fs_metadata_v3) == 64, "filesystem timestamp ABI");
/* Version 5 appends owner/world RWX and subsecond stat fields. */
typedef struct {
    gultall_fs_metadata_v3 base;
    uint64_t permissions, created_ns, modified_ns, accessed_ns;
} gultall_fs_metadata_v5;
_Static_assert(sizeof(gultall_fs_metadata_v5) == 96, "filesystem extended stat ABI");
/* Version 6 reports a native regular file's content revision. Retain the
 * previous file handle when comparing records. */
typedef struct { uint64_t instance, inode, revision; } gultall_fs_content_revision;
_Static_assert(sizeof(gultall_fs_content_revision) == 24, "filesystem content revision ABI");
typedef struct {
    uint64_t size, version, flags, base_handle, path, path_bytes;
    int64_t atime_seconds;
    uint64_t atime_ns;
    int64_t mtime_seconds;
    uint64_t mtime_ns;
} gultall_fs_set_times_desc;
_Static_assert(sizeof(gultall_fs_set_times_desc) == 80, "filesystem set times ABI");
#define GULTALL_FS_TIMES_NOFOLLOW UINT64_C(1)
#define GULTALL_FS_TIMES_HANDLE UINT64_C(2)
#define GULTALL_FS_TIME_NOW UINT64_MAX
#define GULTALL_FS_TIME_OMIT (UINT64_MAX - 1)
/* Call 66. Updates timestamps on a path, an open filesystem handle with
 * FS_METADATA, or a captured regular-file HOSTED_STREAM handle with
 * FS_METADATA. Returns zero or negative errno (EINVAL on INT64_MIN explicit
 * seconds or out-of-range nanoseconds, EOPNOTSUPP for pipe/console bindings
 * checked before FS_METADATA, EACCES if FS_METADATA or VFS authority is
 * absent on a file handle). Keep desc and path readable. */
static inline int64_t gultall_fs_set_times(const gultall_fs_set_times_desc *desc) {
    return gultall_raw(66, (uintptr_t)desc, 0, 0);
}
_Static_assert(sizeof(gultall_fs_metadata_v2) == 40 && sizeof(gultall_fs_entry_v2) == 40,
               "filesystem reporting ABI");
/* Native ext4 defers caller cancellation through an admitted mutation.
 * An admitted create, rename, unlink, link or truncate can take effect
 * even if the caller exits before collecting the result.
 * For filesystem calls on virtio-fs, daemon ENFILE and EMFILE map to
 * ENOMEM (-12), host link limits can return EMLINK (-31), and names over
 * 255 bytes in host lookups or mutations return ENAMETOOLONG (-36).
 * Other unmapped daemon errors return EIO (-5). See docs/SYSCALLS.md for
 * the complete translation.
 * In production, graphics streams require bootstrap init. Other processes can
 * request METADATA alone for fs_stat using {48,1} or {56,2} with authority=0.
 * GRAPHICS_INFO returns ENOTTY on those metadata handles. Call 27 validates
 * nonzero version-2 authority before create publication. A failed create
 * leaves no new entry on native filesystems. After submission to virtio-fs,
 * a lost reply or daemon error can leave a created file or directory. The
 * call returns the mapped error without installing a handle. Only raw input
 * opens retain the input domain. For raw input devices, version 1 and
 * version 2 with zero authority allow exactly METADATA for filesystem
 * reporting. The handle has no input stream. Other authority-free opens
 * of input devices return EACCES.
 * Open /dev/klog with READ for a finite interval of retained records, or
 * /dev/klog-follow with READ to continue waiting for new records.
 * The M23 profile rejects WRITE and TRUNCATE opens. The journaled M24
 * profile permits WRITE and TRUNCATE opens and exclusive create. The M23
 * profile returns EROFS (-30) for mutation. Direct lookup of unsupported ext4
 * kinds returns EOPNOTSUPP (-95). Ordinary lookup follows ext4 symbolic
 * links, with ELOOP (-40) if more than 40 expansions are needed. Disk
 * failures can return EIO (-5). */
/* Ordinary callers receive EACCES for the primary /data/state tree. */
/* Call 27 version 3, 72 bytes. CREATE takes a complete serialized access
 * policy using the typed rule layout of call 55. The descriptor, counted
 * path and policy must be readable. */
typedef struct { gultall_fs_open_desc base; uint64_t authority, policy, policy_bytes; } gultall_fs_open_acl_desc;
enum { GULTALL_ACL_INSPECT = 1, GULTALL_ACL_SET_ACCESS, GULTALL_ACL_SET_DEFAULT_FILE,
       GULTALL_ACL_SET_DEFAULT_DIRECTORY, GULTALL_ACL_EDIT_ACCESS, GULTALL_ACL_TRANSFER_OWNER };
enum { GULTALL_ACL_NOFOLLOW = 1, GULTALL_ACL_HANDLE = 2,
       GULTALL_ACL_TYPED = 4,
       GULTALL_ACL_OWNER_NAME_MAX = 32,
       GULTALL_ACL_MAX_BYTES = 4096 - 32 - 28 - 4 };
/* Call 55 version 1. ACL_TYPED can accompany either path mode or ACL_HANDLE
 * for operations 1 through 5. A rule is UUID, allow, deny, kind (0 for tag,
 * 1 for user), and a zero byte, ordered by UUID then kind. An inspected ACL
 * containing users has header version 2. Without ACL_TYPED, user input is
 * invalid, and inspection or replacement involving existing user rules
 * returns EOVERFLOW (-75). Tag-only patches can still update their fields.
 * Without ACL_HANDLE, path and path_bytes name a readable counted NUL-free
 * path. With ACL_HANDLE, path is an open filesystem handle and path_bytes must
 * be 0 (combining NOFOLLOW and HANDLE returns EINVAL). INSPECT writes the
 * native ACL value and returns its length (non-owner handle inspection requires
 * FS_METADATA on the handle). SET operations read one serialized policy.
 * EDIT_ACCESS atomically merges a policy patch. A patch uses 255 for an omitted
 * mask and zero allow and deny to remove a principal. Edits return zero on success.
 * TRANSFER_OWNER requires ACL_HANDLE. Its input is a 16-byte expected owner
 * UUID followed by a 1–32 byte canonical name of an enabled ordinary account.
 * The transfer preserves permission masks, principal rules and directory defaults.
 * Inputs must stay readable and inspection output must stay resident and
 * writable through return. See call 55 in docs/SYSCALLS.md for path, handle,
 * descriptor, cancellation and policy errors. */
typedef struct {
    uint64_t size, version, flags, operation, path, path_bytes, buffer, bytes;
} gultall_fs_acl_desc;
_Static_assert(sizeof(gultall_fs_open_acl_desc) == 72 && sizeof(gultall_fs_acl_desc) == 64,
               "file ACL ABI");
static inline int64_t gultall_fs_open_acl(const gultall_fs_open_acl_desc *descriptor) {
    return gultall_raw(27, (uint64_t)descriptor, 0, 0);
}
static inline int64_t gultall_fs_acl(const gultall_fs_acl_desc *descriptor) {
    return gultall_raw(55, (uint64_t)descriptor, 0, 0);
}
enum { GULTALL_QUARANTINE_QUERY = 1, GULTALL_QUARANTINE_SET, GULTALL_QUARANTINE_CLEAR };
enum { GULTALL_QUARANTINE_NOFOLLOW = 1, GULTALL_QUARANTINE_HANDLE = 2 };
/* Call 62 version 1. When flags is 0 or GULTALL_QUARANTINE_NOFOLLOW, target
 * and target_bytes name a counted NUL-free path. When flags is
 * GULTALL_QUARANTINE_HANDLE, target is an open filesystem handle and
 * target_bytes must be 0. QUERY returns 0 (unmarked), 1 (marked), or negative
 * errno (EOPNOTSUPP -95 on non-ext4 backends). SET and CLEAR return 0 on
 * success, including repeated authorized mutations. See call 62 in
 * docs/SYSCALLS.md for authority, launch ordering, and error conditions. */
typedef struct {
    uint64_t size, version, flags, operation, target, target_bytes;
} gultall_fs_quarantine_desc;
_Static_assert(sizeof(gultall_fs_quarantine_desc) == 48, "file quarantine ABI");
static inline int64_t gultall_fs_quarantine(const gultall_fs_quarantine_desc *descriptor) {
    return gultall_raw(62, (uint64_t)descriptor, 0, 0);
}
/* READ opens of sysfs hardware maps require active effective Administrator
 * authority. Process report streams bind to the opening subject. */
static inline int64_t gultall_fs_open(uint64_t descriptor) { return gultall_raw(27, descriptor, 0, 0); }
/* Call 27 v5. The final word is a filesystem METADATA handle. Provision must
 * be 0 (lookup) or 1 (create missing Trash directories). Success returns the
 * caller's private directory with ENUMERATE | METADATA. */
static inline int64_t gultall_fs_open_trash(uint64_t source, uint64_t provision) {
    gultall_fs_open_authorized_desc desc = {
        {56, 5, provision, 0, 0, GULTALL_FS_ENUMERATE | GULTALL_FS_METADATA}, source
    };
    return gultall_fs_open((uint64_t)&desc);
}
/* A submitted virtio-fs mkdir can leave a directory after a lost reply or
 * daemon error. An admitted ext4 mkdir can take effect if the caller exits
 * before receiving the result. */
static inline int64_t gultall_fs_mkdir(uint64_t descriptor) { return gultall_raw(28, descriptor, 0, 0); }
/* A klog read uses offset zero. Short reads may split a timestamped line.
 * EOVERFLOW advances past evicted records. /dev/klog ends at its saved
 * boundary. /dev/klog-follow sleeps until a record arrives or the task is
 * cancelled (ECANCELED).
 * Sysfs reports require offset zero and retain staged bytes on EFAULT.
 * Hardware-map and process streams recheck the reading subject (EACCES).
 * Ext4 and virtio-fs reads can sleep before validating resident writable
 * output. EIO or EFAULT before delivery is negative; after delivery expect a
 * positive prefix.
 * A legacy ext4 indirect mapping returns EOPNOTSUPP (-95). */
static inline int64_t gultall_fs_read(uint64_t descriptor) { return gultall_raw(29, descriptor, 0, 0); }
/* Call 29, flag 1. A no-follow METADATA handle supplies a link target. The
 * result is a complete counted target, or ERANGE for insufficient capacity. */
static inline int64_t gultall_fs_read_link(uint64_t handle, void *buffer, uint64_t capacity) {
    gultall_fs_io_desc desc = {56, 1, 1, handle, (uint64_t)buffer, capacity, 0};
    return gultall_fs_read((uint64_t)&desc);
}
/* Call 29, flag 2. Copy at most capacity bytes of the counted target, with
 * no terminator. Keep the output resident, writable and exclusively owned. */
static inline int64_t gultall_fs_read_link_prefix(uint64_t handle, void *buffer, uint64_t capacity) {
    gultall_fs_io_desc desc = {56, 1, 2, handle, (uint64_t)buffer, capacity, 0};
    return gultall_fs_read((uint64_t)&desc);
}
/* Native ext4 writes report the accepted prefix, visible across opens.
 * FS_SYNC or fsync requests durability. Staging and temporary files opened
 * through call 27 also complete writes durably. Cancellation can leave a
 * positive prefix. Input is staged in 512-byte units before filesystem I/O.
 * Native ext4 writes and append to a leased executable return ETXTBSY (-26)
 * before progress, including through an already-open handle.
 * Extension and append update live shared mappings and zero-fill gaps.
 * Allocation can fail with ENOSPC (-28). Immutable, append-only and legacy
 * indirect files return EOPNOTSUPP (-95). A failed transaction can return EIO
 * and require recovery. */
static inline int64_t gultall_fs_write(uint64_t descriptor) { return gultall_raw(30, descriptor, 0, 0); }
/* Wait for native filesystem data and metadata durability. Recovery can
 * use the committed journal before home checkpointing completes. Accepts
 * WRITE or METADATA on a file, or METADATA on a directory. Includes shared
 * mapped changes captured for writeback. A pre-submission ENOMEM preserves
 * accepted data for retry. Dirty sparse pages can cause ENOSPC (-28).
 * Mapped updates beyond journal transaction capacity return E2BIG (-7).
 * EIO includes delayed writeback failures. See call 68. */
static inline int64_t gultall_fsync(uint64_t handle) { return gultall_raw(68, handle, 0, 0); }
/* Ext4 aliases report the same on-disk inode within a VFS instance.
 * Keep the descriptor readable and the output resident, writable, and
 * synchronized until return. Writable ext4 and virtio-fs stat can sleep
 * before output validation. Descriptor version 1 writes 32 bytes. Version 2
 * writes 40 bytes, including advisory flags. Version 3 writes 64 bytes,
 * appending signed Unix UTC creation, modification, and access seconds
 * (INT64_MIN when absent). Version 5 writes 96 bytes (advisory permissions).
 * Version 6 (flags zero) writes 24-byte gultall_fs_content_revision for a
 * native regular file with METADATA rights and current authority, staging the
 * revision before validating the writable output; returns EBUSY (-16) for an
 * active content update, ramfs revision exhaustion, or an ext4 writable
 * shared admission (even before first touch) or cached shared pages awaiting
 * retirement, EOVERFLOW (-75) for
 * ext4 revision exhaustion, and EOPNOTSUPP (-95) for non-regular or
 * host-backed files. Errors (including ENOMEM -12, EIO -5, EFAULT -14, and
 * v6 errors) leave the output unchanged. */
static inline int64_t gultall_fs_stat(uint64_t descriptor) { return gultall_raw(31, descriptor, 0, 0); }
/* Ext4 and virtio-fs stage the entry before validating both resident writable
 * output ranges and copying either. EFAULT and ERANGE leave both untouched. At EOF both
 * ranges must still be writable. Version 2 appends flags to the 32-byte
 * result. Ext4 links report GULTALL_FS_SYMLINK_KIND
 * and their own inode. Unsupported inode kinds are skipped. On
 * virtio-fs, cookies greater than 2 are local to the open description and
 * are published only after both outputs are delivered. */
static inline int64_t gultall_fs_enumerate(uint64_t descriptor) { return gultall_raw(32, descriptor, 0, 0); }
/* Ext4 grows sparsely and reclaims blocks on shrink. Large shrinks use
 * persistent reaping and media failure can require reboot recovery.
 * Truncation of a leased ext4 executable returns ETXTBSY (-26).
 * Shrink revokes affected shared translations and discards bytes beyond
 * committed EOF. Growth zero-fills newly exposed bytes. */
static inline int64_t gultall_fs_truncate(uint64_t descriptor) { return gultall_raw(33, descriptor, 0, 0); }
/* RDI points to a 56-byte version-1 gultall_fs_rename_desc or an 88-byte
 * version-2 gultall_fs_rename_expected_desc. RAX is zero or negative errno.
 * Keep the descriptor and both counted paths readable and synchronized.
 * Both final names must be ordinary components without a trailing separator.
 * Flags zero on version 1 atomically replaces compatible targets on one
 * journaled ext4 or virtio-fs mount. SOURCE_DIRECTORY requires the source
 * entry itself to be a directory (ENOTDIR on ext4, EOPNOTSUPP on virtio-fs).
 * NO_REPLACE returns EEXIST (-17) if new_path already exists and cannot be
 * combined with MATCH_DEST or PRESERVE_DEST_ACL (EINVAL). Version 2 adds
 * MATCH_SOURCE, MATCH_DEST, and PRESERVE_DEST_ACL (EINVAL on version 1);
 * unused expected fields must be zero (EINVAL). Under the ext4 namespace
 * writer lock, MATCH_SOURCE requires old_path to exist (ENOENT (-2) if absent)
 * and match (expected_source_instance, expected_source_inode) (ESTALE (-116)
 * if present with a different identity), and MATCH_DEST requires new_path to
 * exist and match (expected_dest_instance, expected_dest_inode) (ESTALE (-116)
 * on absence or mismatch); callers relying on object identity across calls
 * must keep an open handle to each expected inode until fs_rename returns so
 * ext4 cannot reclaim and reuse its inode number. PRESERVE_DEST_ACL requires
 * new_path to exist (ESTALE). If old_path and new_path refer to the same inode
 * after NO_REPLACE, MATCH_SOURCE, MATCH_DEST, and PRESERVE_DEST_ACL
 * destination-existence checks, fs_rename returns 0 as a no-op before checking
 * PRESERVE_DEST_ACL authorization. Otherwise, PRESERVE_DEST_ACL requires
 * ACL-edit authority on old_path and matching source/destination native ACL
 * owner UUIDs (EACCES), and atomically copies new_path's current effective
 * native ACL onto old_path inside the rename transaction. Any version-2
 * descriptor (including zero flags and zero expected fields) and any nonzero
 * version-1 flag return EOPNOTSUPP (-95) on virtio-fs. Unknown flags or
 * versions return EOPNOTSUPP (-95); wrong sizes return EINVAL (-22). Across
 * mounts, parent
 * search and protected path and name checks precede EXDEV. Same-mount rename
 * requires both parents' mutation authority. A sticky parent additionally
 * requires ownership of the parent or the source or replaced entry it contains.
 * Local FAT32/exFAT supports SOURCE_DIRECTORY, NO_REPLACE (EEXIST even
 * for aliases) and v2 MATCH_SOURCE. Keep the source handle open through
 * the call. A different instance or changed inode returns ESTALE. The
 * worker checks the source and destination in one serialized request.
 * A busy source can return EBUSY. MATCH_DEST and PRESERVE_DEST_ACL
 * return EOPNOTSUPP on these volumes.
 * Failure returns EACCES. An authorized same-mount move across a home boundary
 * preserves the inode. Standard clobbers apply. */
static inline int64_t gultall_fs_rename(uint64_t descriptor) { return gultall_raw(46, descriptor, 0, 0); }
/* Create an exclusive link on journaled ext4. RDI points to the readable
 * 56-byte version-1 descriptor, flags zero; target and path are counted
 * readable strings without NUL. RAX is zero or negative errno. See the
 * filesystem reference for synchronization, limits, and failure behavior. */
static inline int64_t gultall_fs_symlink(uint64_t descriptor) { return gultall_raw(48, descriptor, 0, 0); }
/* Unlink removes the final name, including an ext4 symbolic link. Version 1
 * uses a 40-byte gultall_fs_path_desc. Version 2 uses a 56-byte
 * gultall_fs_remove_expected_desc and removes the entry only if its
 * (instance, inode) identity matches, returning ESTALE (-116) on mismatch and
 * EOPNOTSUPP (-95) on virtio-fs. Version 3 uses a 48-byte
 * gultall_fs_remove_handle_desc carrying an open filesystem handle (no
 * FS_METADATA right required; EBADF (-9) if invalid or non-filesystem), pins
 * that inode through the call, and extracts (expected_instance, expected_inode)
 * from the in-memory inode without disk I/O or metadata allocation. On native
 * ext4 and ramfs, the identity check and unlink run under the parent mutation
 * lock (and ext4 namespace writer lock). On confined removable FAT volumes,
 * versions 2 and 3 with a non-empty path serialize an f_stat identity check
 * and f_unlink inside the per-volume worker; an active worker file data open
 * on the matching node (e.g. a concurrent read between FUSE OPEN and RELEASE)
 * returns EBUSY (-16), whereas an idle userspace handle does not keep a worker
 * FIL open (unlinking detaches the node so later I/O on that handle returns
 * ENOENT, -2; a metadata-only handle suffices to pin the node ID), and
 * empty-path version 3 returns EOPNOTSUPP (-95).
 * When path == 0 and path_bytes == 0 in version 3 on native ext4/ramfs, the
 * kernel unlinks the handle's own created entry directly from its pinned
 * parent directory inode without re-resolving any pathname (matching entry
 * membership identity and (instance, inode) and reauthorizing the parent's
 * current ACL and home binding even if the parent or an ancestor was renamed);
 * non-zero path with path_bytes == 0 returns EINVAL (-22), and virtio-fs,
 * devfs, and confined FAT return EOPNOTSUPP (-95).
 * Version-2 callers relying on object identity across calls must keep an open
 * handle to the expected inode until fs_remove returns so ext4 cannot reclaim
 * and reuse its on-disk inode number in the interim.
 * Journaled ext4 retains the unlinked inode while references pin it. Removal
 * in a sticky directory requires ownership of the directory or entry,
 * otherwise EACCES (-13). M23 removal returns EROFS (-30). */
static inline int64_t gultall_fs_remove(uint64_t descriptor) { return gultall_raw(34, descriptor, 0, 0); }
static inline int64_t gultall_fs_chdir(uint64_t descriptor) { return gultall_raw(35, descriptor, 0, 0); }
/* Virtio-fs getcwd can sleep while checking retained bindings before output
 * validation. A missing or replaced binding of the cwd or an ancestor
 * returns ENOENT, including replacement by a symlink. Transport failure is EIO. */
static inline int64_t gultall_fs_getcwd(uint64_t descriptor) { return gultall_raw(36, descriptor, 0, 0); }
typedef struct { uint64_t size, version, flags, buffer, capacity, path, path_bytes; } gultall_fs_resolve_path_desc;
_Static_assert(sizeof(gultall_fs_resolve_path_desc) == 56, "resolved path ABI");
/* Call 36 version 3. Copy the absolute name of the resolved path with no NUL.
 * Keep the counted input readable and the output resident and writable. */
static inline int64_t gultall_fs_resolve_path(const char *path, uint64_t path_bytes,
                                                char *buffer, uint64_t capacity) {
    gultall_fs_resolve_path_desc desc = {
        sizeof(desc), 3, 0, (uintptr_t)buffer, capacity, (uintptr_t)path, path_bytes
    };
    return gultall_fs_getcwd((uintptr_t)&desc);
}
/* op alone defines arg (zero, scalar or address). Only the returned byte prefix
 * is valid after partial record reads; outputs require resident writable pages. */
#define GULTALL_MOCK_POST 1
#define GULTALL_MOCK_GET_INFO 2
typedef struct { uint64_t size, version, record_bytes, capacity, connected; } gultall_mock_info;
typedef struct { uint64_t sequence, value; } gultall_mock_record;
_Static_assert(sizeof(gultall_mock_info) == 40, "mock info ABI");
_Static_assert(sizeof(gultall_mock_record) == 16, "mock record ABI");
/* Native input ABI v1. SYNC reports kernel-observed state; virtio transport
 * loss can leave it stale. New opens require SYNC before a nonempty read. */
#define GULTALL_INPUT_INFO 0x100
#define GULTALL_INPUT_CAPS 0x101
#define GULTALL_INPUT_SYNC 0x102
#define GULTALL_INPUT_SET_LEDS 0x103
/* Virtual report flags: when bit 2 is set, low bits are host Num/Caps state. */
#define GULTALL_INPUT_LOCK_STATE 4u
#define GULTALL_POINTER_CAPS 0x104
#define GULTALL_EV_KEY 1
#define GULTALL_EV_REL 2
#define GULTALL_EV_PASTE 0x101
#define GULTALL_PASTE_BEGIN 1
#define GULTALL_PASTE_SCALAR 2
#define GULTALL_PASTE_END 3
#define GULTALL_PASTE_CANCEL 4
#define GULTALL_REL_X 0
#define GULTALL_REL_Y 1
#define GULTALL_REL_WHEEL 8
#define GULTALL_KEY_POWER 116
#define GULTALL_BTN_LEFT 0x110
#define GULTALL_LED_NUM 1
#define GULTALL_LED_CAPS 2
#define GULTALL_INPUT_KEY_BYTES 96
#define GULTALL_INPUT_OBSERVED_STATE_ONLY 2
#define GULTALL_INPUT_CONNECTED 1
typedef struct { uint64_t time_ns, source, sequence; uint16_t type, code;
    int32_t value; uint32_t flags, modifiers; } gultall_input_event;
typedef struct { uint64_t size, version, source, record_bytes, capacity,
    key_bytes, flags, sequence; } gultall_input_info;
typedef struct { uint64_t size, version, source, sequence, modifiers, flags;
    uint8_t keys[GULTALL_INPUT_KEY_BYTES]; } gultall_input_state;
/* caps.types indexes event types. keys indexes native key and button codes. */
typedef struct { uint64_t size, version, source, types, flags, reserved;
    uint8_t keys[GULTALL_INPUT_KEY_BYTES]; } gultall_input_caps;
_Static_assert(sizeof(gultall_input_event)==40, "input event ABI");
_Static_assert(sizeof(gultall_input_info)==64, "input info ABI");
_Static_assert(sizeof(gultall_input_state)==144, "input state ABI");
_Static_assert(sizeof(gultall_input_caps)==144, "input caps ABI");
typedef struct { uint64_t size,version,source,axes; } gultall_pointer_caps;
_Static_assert(sizeof(gultall_pointer_caps)==32,"pointer caps ABI");
/* Initialize {32,1}; remaining output must be resident and writable. */
static inline int64_t gultall_pointer_get_caps(uint64_t h,gultall_pointer_caps *d) { return gultall_ioctl(h,GULTALL_POINTER_CAPS,(uint64_t)d); }
static inline int64_t gultall_input_get_info(uint64_t h, gultall_input_info *d) { return gultall_ioctl(h,GULTALL_INPUT_INFO,(uint64_t)d); }
static inline int64_t gultall_input_get_caps(uint64_t h, gultall_input_caps *d) { return gultall_ioctl(h,GULTALL_INPUT_CAPS,(uint64_t)d); }
static inline int64_t gultall_input_sync(uint64_t h, gultall_input_state *d) { return gultall_ioctl(h,GULTALL_INPUT_SYNC,(uint64_t)d); }
/* Immediate desired mask (Num=1, Caps=2), not a pointer. Requires raw CONTROL
 * or seat OUTPUT. Returns accepted-source count, not hardware completion. No
 * lock state is queried; unsupported sources are skipped. See SYSCALLS.md for
 * asynchronous failure and partial multi-source submission semantics. */
static inline int64_t gultall_input_set_leds(uint64_t h, uint64_t mask) { return gultall_ioctl(h,GULTALL_INPUT_SET_LEDS,mask); }
/* Copied-frame graphics. Requires an init-opened graphics description. An
 * init startup grant shares that description and cannot be redelegated.
 * INFO requires METADATA and initialized {72,1};
 * remaining output must be resident/writable. Ignore output on failure.
 * ACQUIRE, PRESENT and RELEASE require WRITE|CONTROL on the same open.
 * PRESENT pixels and the descriptor must stay readable until the call returns.
 * All pixels must be resident. Other writers must coordinate frame contents. */
#define GULTALL_GRAPHICS_INFO 0x300
#define GULTALL_GRAPHICS_ACQUIRE 0x301
#define GULTALL_GRAPHICS_PRESENT 0x302
#define GULTALL_GRAPHICS_PRESENT_REGION 0x304
#define GULTALL_GRAPHICS_PANEL_BRIGHTNESS 0x305
#define GULTALL_GRAPHICS_PANEL_LID_LOCK 0x306
#define GULTALL_GRAPHICS_RELEASE 0x303
#define GULTALL_GRAPHICS_BGRX 1
typedef struct { uint64_t size,version,generation,connected,width,height,stride,frame_bytes,format; } gultall_graphics_info;
typedef struct { uint64_t size,version,generation,pixels,frame_bytes,flags; } gultall_graphics_present_desc;
_Static_assert(sizeof(gultall_graphics_info)==72 && sizeof(gultall_graphics_present_desc)==48,"graphics ABI");
static inline int64_t gultall_graphics_get_info(uint64_t h,gultall_graphics_info *d) { return gultall_ioctl(h,GULTALL_GRAPHICS_INFO,(uint64_t)d); }
static inline int64_t gultall_graphics_acquire(uint64_t h) { return gultall_ioctl(h,GULTALL_GRAPHICS_ACQUIRE,0); }
/* Select panel brightness in hundredths of a percent, 1 through 10000. */
static inline int64_t gultall_graphics_panel_brightness(uint64_t h, uint64_t level) {
    return gultall_ioctl(h, GULTALL_GRAPHICS_PANEL_BRIGHTNESS, level);
}
/* Set 0 (off) or 1 (on) and return the pending lid-lock latch bit. */
static inline int64_t gultall_graphics_panel_lid_lock(uint64_t h, uint64_t enabled) {
    return gultall_ioctl(h, GULTALL_GRAPHICS_PANEL_LID_LOCK, enabled);
}
/* Set frame.size=64. Pixel rows use full-frame stride and remain resident and
 * stable across the call. See SYSCALLS.md for source and lease requirements. */
typedef struct { gultall_graphics_present_desc frame; uint32_t x,y,width,height; } gultall_graphics_present_region_desc;
_Static_assert(sizeof(gultall_graphics_present_region_desc)==64,"graphics region ABI");
static inline int64_t gultall_graphics_present_region(uint64_t h,const gultall_graphics_present_region_desc *d) { return gultall_ioctl(h,GULTALL_GRAPHICS_PRESENT_REGION,(uint64_t)d); }
static inline int64_t gultall_graphics_present(uint64_t h,const gultall_graphics_present_desc *d) { return gultall_ioctl(h,GULTALL_GRAPHICS_PRESENT,(uint64_t)d); }
static inline int64_t gultall_graphics_release(uint64_t h) { return gultall_ioctl(h,GULTALL_GRAPHICS_RELEASE,0); }
/* Managed seats: IDs are metadata, never reopen authority. */
#define GULTALL_INPUT_MANAGER 8
#define GULTALL_SEAT_CONTROL 9
#define GULTALL_SEAT_SUBSCRIPTION 10
#define GULTALL_SEAT_MANAGE 1
#define GULTALL_SEAT_SUBSCRIBE 2
#define GULTALL_SEAT_CONSUME 4
#define GULTALL_SEAT_DELEGATE 8
#define GULTALL_SEAT_OUTPUT 16
/* Call 42 operation. Argument names a child input-domain controller.
 * Rights is 1 to suspend or 0 to resume this domain on the seat. */
#define GULTALL_SEAT_ROUTE_DOMAIN 8
#define GULTALL_SEAT_SOURCE_KEYBOARD 1
#define GULTALL_SEAT_SOURCE_OBSERVED 2
#define GULTALL_SEAT_SOURCE_POINTER 4
#define GULTALL_SEAT_SOURCE_TOUCHPAD 8
typedef struct { uint64_t size,version,operation,handle,argument,rights,output,output_bytes; } gultall_seat_desc;
typedef struct { uint64_t size,version,seat,record_bytes,capacity,inventory_generation,stream_sequence,flags; } gultall_seat_info;
typedef struct { uint64_t source,sequence,flags; uint32_t modifiers,reserved; uint8_t keys[96]; } gultall_seat_entry;
typedef struct { uint64_t size,version,entries,entry_capacity,entry_count,inventory_generation,stream_sequence,aggregate_modifiers,flags,reserved; } gultall_seat_state;
_Static_assert(sizeof(gultall_seat_desc)==64 && sizeof(gultall_seat_entry)==128 && sizeof(gultall_seat_state)==80,"seat ABI");
static inline int64_t gultall_seat_control(gultall_seat_desc *d) { return gultall_raw(42,(uint64_t)d,0,0); }
static inline int64_t gultall_seat_create(uint64_t manager,uint64_t rights) { gultall_seat_desc d={64,1,1,manager,0,rights,0,0};return gultall_seat_control(&d); }
static inline int64_t gultall_seat_bind(uint64_t seat,uint64_t input) { gultall_seat_desc d={64,1,4,seat,input,0,0,0};return gultall_seat_control(&d); }
static inline int64_t gultall_seat_unbind(uint64_t seat,uint64_t source) { gultall_seat_desc d={64,1,5,seat,source,0,0,0};return gultall_seat_control(&d); }
static inline int64_t gultall_seat_subscribe(uint64_t seat,uint64_t rights) { gultall_seat_desc d={64,1,7,seat,0,rights,0,0};return gultall_seat_control(&d); }
static inline int64_t gultall_seat_get_info(uint64_t h,gultall_seat_info *d) { return gultall_ioctl(h,0x200,(uint64_t)d); }
/* Active console leases snapshot before the first complete unread report.
 * Successful SYNC skips any partial report suffix and preserves complete
 * reports. With no complete report, after loss or isolation, and for ordinary
 * seat subscriptions, SYNC uses the live boundary. Failure consumes no input. */
static inline int64_t gultall_seat_sync(uint64_t h,gultall_seat_state *d) { return gultall_ioctl(h,0x201,(uint64_t)d); }
/* Standard stdin may be a native seat. SYNC requires an active input lease
 * (EACCES otherwise) and uses the same descriptor and
 * lease checks as the handle-based seat SYNC. */
static inline int64_t gultall_stdin_is_console(void) { return gultall_raw(52,3,0,0); }
static inline int64_t gultall_stdin_sync(gultall_seat_state *d) { return gultall_raw(52,4,(uint64_t)d,0); }
/* Version 2 also returns a per-FIFO loss generation. Zero means no loss.
 * Compare only snapshots of the same FIFO. Failed calls leave *loss unchanged;
 * descriptor output is tentative except for entry_count on ERANGE. */
static inline int64_t gultall_seat_sync_with_loss(uint64_t h,gultall_seat_state *d,uint64_t *loss) {
    d->version=2;
    int64_t result=gultall_seat_sync(h,d);
    if(result==0)*loss=d->reserved;
    return result;
}
/* Sealed surface attachments carry exactly this right. See call 56 for
 * mapping ownership, revocation, failure behavior, and session scope.
 * Wrong-kind handles return EBADF. Create or seal may return EINVAL
 * when reserving a handle during process termination. */
#define GULTALL_SURFACE_READ 1
static inline int64_t gultall_surface_create(uint64_t length) {
    return gultall_raw(56, 0, length, 0);
}
static inline int64_t gultall_surface_write(uint64_t handle) {
    return gultall_raw(56, 1, handle, 0);
}
static inline int64_t gultall_surface_seal(uint64_t handle, uint64_t address) {
    return gultall_raw(56, 2, handle, address);
}
static inline int64_t gultall_surface_read(uint64_t handle, uint64_t length) {
    return gultall_raw(56, 3, handle, length);
}
/* Request termination of an authorized live process by its boot-local PID.
 * Success accepts cancellation. Completion and reclamation are asynchronous.
 * RAX returns zero or the negative errno documented for native call 57. */
static inline int64_t gultall_process_terminate(uint64_t pid) {
    return gultall_raw(57, pid, 0, 0);
}

/* Bootstrap init only. Request cancellation using a WAIT completion handle.
 * Completion remains asynchronous. A retired target returns ESTALE. */
static inline int64_t gultall_service_terminate(uint64_t completion) {
    return gultall_raw(57, completion, 0, 1);
}

/* Call 58 operations 0–5 require the crash daemon grant. Op 6 reads personal events. See SYSCALLS.md
 * for record offsets, signed results, and the resident buffer contract. */
#define GULTALL_CRASH_PATH_BYTES 192
#define GULTALL_CRASH_SLOT_BYTES 2048
#define GULTALL_CRASH_SLOTS 64
#define GULTALL_CRASH_EXCEPTION 1
#define GULTALL_CRASH_DEMAND_EXHAUSTION 2
#define GULTALL_CRASH_INVALID_RETURN 3
typedef struct {
    uint64_t id, boot, monotonic_ns, utc_seconds, process, thread, vector,
             instruction, reason, dropped, storage_failures, path_len, path_truncated;
    uint8_t sha256[32], path[GULTALL_CRASH_PATH_BYTES];
    uint64_t load_bias; /* main executable relocation, zero for fixed images */
    uint64_t module_bias; /* relocation of faulting library or interpreter */
    uint8_t module_sha256[32]; /* all zero when unavailable */
} gultall_crash_event;
_Static_assert(sizeof(gultall_crash_event) == 376, "crash event ABI");

/* Returns 1 after copying a record, or 0 when none is ready. A lazy image's
 * oldest record can remain pending until its exact image digest is ready.
 * Failure to queue or read a required main digest counts as a dropped record.
 * A failed module read, or unavailable worker admission with a known main
 * digest, leaves the main record ready with zero module fields and no drop. */
static inline int64_t gultall_crash_peek(gultall_crash_event *event) {
    return gultall_raw(58, 0, (uint64_t)event, sizeof(*event));
}
typedef struct {
    gultall_crash_event event;
    uint64_t module_len, module_truncated;
    uint8_t module_path[GULTALL_CRASH_PATH_BYTES];
} gultall_personal_crash;
_Static_assert(sizeof(gultall_personal_crash) == 584, "personal crash ABI");

/* Read the next personal event after an ID (initially 0). Pass a writable,
 * resident event. Returns 1 on copy, 0 if absent, or negative errno. */
static inline int64_t gultall_crash_personal(uint64_t after, gultall_personal_crash *event) {
    return gultall_raw(58, 6, after, (uintptr_t)event);
}
/* User-mode trap state. RIP is event.instruction. Address is valid for vector 14. */
typedef struct {
    uint64_t rax, rbx, rcx, rdx, rsi, rdi, rbp, rsp;
    uint64_t r8, r9, r10, r11, r12, r13, r14, r15;
    uint64_t flags, cs, ss, error, address;
} gultall_crash_registers;
typedef struct {
    gultall_personal_crash personal;
    gultall_crash_registers registers;
} gultall_crash_details;
_Static_assert(sizeof(gultall_crash_details) == 752, "crash details ABI");

static inline int64_t gultall_crash_read_details(uint64_t after, gultall_crash_details *details) {
    return gultall_raw(58, 7, after, (uintptr_t)details);
}
static inline int64_t gultall_crash_ack(uint64_t id) {
    return gultall_raw(58, 1, id, 0);
}
static inline int64_t gultall_crash_bind_boot(uint64_t proposed) {
    return gultall_raw(58, 2, proposed, 0);
}
static inline int64_t gultall_crash_read_slot(uint64_t slot, uint8_t bytes[static GULTALL_CRASH_SLOT_BYTES]) {
    return gultall_raw(58, 3, slot, (uint64_t)bytes);
}
static inline int64_t gultall_crash_write_slot(uint64_t slot, const uint8_t bytes[static GULTALL_CRASH_SLOT_BYTES]) {
    return gultall_raw(58, 4, slot, (uint64_t)bytes);
}
static inline int64_t gultall_crash_storage_failed(void) {
    return gultall_raw(58, 5, 0, 0);
}

#endif
