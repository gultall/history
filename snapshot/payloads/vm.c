#include "support.h"
#ifdef VM_SIBLINGS
static __attribute__((used,noinline)) void sibling(void) {
    hook(0x11a, 0);
    int64_t reserved=gultall_reserve(4096);
    check(reserved>0);
    check(gultall_release(reserved,4096)==0);
    hook(0x11b, 0);
}
__attribute__((naked)) static void sibling_entry(void) {
    __asm__ volatile("call sibling\nmov $7,%eax\nxor %edi,%edi\nsyscall\nud2");
}
#endif
#ifdef VM_SURFACE
#include <stdatomic.h>

#define check(condition) do { if (!(condition)) { hook(0x1ff, __LINE__); __builtin_trap(); } } while (0)


static atomic_int writer_active;
static atomic_int attempt_stale_store;

static __attribute__((used,noinline)) void surface_sibling(uint64_t address) {
    hook(0x11d, 0);
    WORD(address) = 0x1234abcd;
    atomic_store_explicit(&writer_active, 1, memory_order_release);
    while (!atomic_load_explicit(&attempt_stale_store, memory_order_acquire)) pause_cpu();
    WORD(address) = 0; // The sealed writer translation must fault.
    fail();
}

__attribute__((naked)) static void surface_sibling_entry(void) {
    __asm__ volatile("call surface_sibling\nud2");
}
#endif

#if defined(VM_PROTECT_WRITE) || defined(VM_PROTECT_EXEC)
#include <stdatomic.h>

static atomic_int access_primed;
static atomic_int protection_revoked;

static void protected_access(uint64_t address) {
#ifdef VM_PROTECT_WRITE
    WORD(address) = 0x1234;
#else
    execute(address);
#endif
}

THREAD_ENTRY(protection_peer) {
    hook(0x127, 1);
    protected_access(argument);
    hook(0x128, argument);
    atomic_store_explicit(&access_primed, 1, memory_order_release);
    while (!atomic_load_explicit(&protection_revoked, memory_order_acquire))
        pause_cpu();
    protected_access(argument);
    fail();
}
#endif

int payload_main(const gultall_startup *startup __attribute__((unused))) {
#ifdef VM_WORKER
    uint64_t id = hook(0x110, 0);
    for (uint64_t left = 24; left; --left) {
        int64_t base = gultall_allocate(0, 2097152, 3);
        if (base == -12) hook(0x112, 0);
        else {
            check(base > 0);
            for (uint64_t off = 0; off < 2097152; off += 4096) {
                check(WORD(base+off) == 0 && WORD(base+off+4088) == 0);
                WORD(base+off) = WORD(base+off+4088) = (id<<32)^left^off;
            }
            hook(0x102, 0);
            for (uint64_t off = 0; off < 2097152; off += 4096)
                check(WORD(base+off) == ((id<<32)^left^off) && WORD(base+off+4088) == ((id<<32)^left^off));
            check(gultall_release(base, 2097152) == 0);
            hook(0x114, 0);
        }
        hook(0x111, 0);
        if (left == 13) hook(0x116, 0);
    }
    hook(0x113, 0);
#elif defined(VM_SIBLINGS)
    gultall_thread_desc descriptor={48,1,0,(uint64_t)(uintptr_t)sibling_entry,0,4096};
    int64_t thread=gultall_thread_create((uint64_t)(uintptr_t)&descriptor);
    check(thread>0);
    int64_t buffer=gultall_allocate(0,2*1024*1024,3);
    check(buffer>0&&WORD(buffer)==0);
    check(gultall_release(buffer,2*1024*1024)==0);
    check(gultall_thread_join(thread)==0);
    check(gultall_handle_close(thread)==0);
#elif defined(VM_PROTECT_WRITE) || defined(VM_PROTECT_EXEC)
    hook(0x127, 0);
    int64_t base = gultall_mmap(0, 4096, 3, GULTALL_MAP_PRIVATE | GULTALL_MAP_ANONYMOUS,
                                 UINT64_MAX, 0);
    check(base > 0);
#ifdef VM_PROTECT_EXEC
    BYTE(base) = 0xc3; // RET
    check(gultall_mprotect(base, 4096, 5, 0) == 0);
#endif
    spawn(protection_peer_entry, base);
    while (!atomic_load_explicit(&access_primed, memory_order_acquire))
        pause_cpu();
    check(gultall_mprotect(base, 4096, GULTALL_PROT_READ, 0) == 0);
    hook(0x129, base);
    atomic_store_explicit(&protection_revoked, 1, memory_order_release);
    spin(); // The peer's denied access terminates the whole process.
#elif defined(VM_SURFACE)
    int64_t login = hook(0x11c, 0);
    int64_t unscoped = hook(0x11c, 1);
    check(login > 0 && unscoped > 0);
    check(gultall_surface_create(1) == -22);
    int64_t producer = gultall_surface_create(4096);
    check(producer > 0);
    check(gultall_surface_write(login) == -9);
    check(gultall_surface_seal(login, 0) == -9);
    check(gultall_surface_read(login, 4096) == -9);
    check(gultall_surface_read(producer, 4096) == -9);
    check(gultall_handle_close(login) == 0);
    gultall_endpoint_ex_desc ep = {48, 1, 0, 1, 8, 1};
    int64_t scoped = gultall_endpoint_create_ex((uint64_t)&ep);
    check(scoped > 0);
    gultall_attachment attachment = {producer, 1};
    gultall_send_ex_desc send = {64, 1, 0, scoped, 0, 0, (uint64_t)&attachment, 1};
    check(gultall_message_send_ex((uint64_t)&send) == -95);
    int64_t address = gultall_surface_write(producer);
    check(address > 0);
    hook(0x11f, address);
    gultall_thread_desc descriptor = {
        48, 1, 0, (uint64_t)(uintptr_t)surface_sibling_entry, address, 4096
    };
    int64_t thread = gultall_thread_create((uint64_t)(uintptr_t)&descriptor);
    check(thread > 0);
    while (!atomic_load_explicit(&writer_active, memory_order_acquire)) pause_cpu();
    hook(0x11e, 0); // Hold the target CPU's first acknowledgement for this root.
    int64_t sealed = gultall_surface_seal(producer, address);
    check(sealed > 0);
    check(gultall_surface_write(producer) == -16);
    check(gultall_surface_write(sealed) == -9);
    check(gultall_surface_seal(sealed, 0) == -9);
    check(gultall_surface_read(sealed, 8192) == -22);
    attachment.handle = sealed;
    attachment.rights = 0;
    check(gultall_message_send_ex((uint64_t)&send) == -22);
    attachment.rights = 2;
    check(gultall_message_send_ex((uint64_t)&send) == -13);
    attachment.rights = GULTALL_SURFACE_READ;
    send.endpoint = unscoped;
    check(gultall_message_send_ex((uint64_t)&send) == -13);
    send.endpoint = scoped;
    check(gultall_message_send_ex((uint64_t)&send) == 0);
    uint64_t received = 0;
    gultall_message_result result;
    gultall_receive_ex_desc receive = {
        72, 1, 0, scoped, 0, 0, (uint64_t)&received, 1, (uint64_t)&result
    };
    check(gultall_message_receive_ex((uint64_t)&receive) == 0);
    check(result.bytes == 0 && result.handles == 1 && received > 0);
    int64_t reader = gultall_surface_read(received, 4096);
    check(reader > 0 && WORD(reader) == 0x1234abcd);
    check(gultall_release(reader, 4096) == 0);
    check(gultall_handle_close(received) == 0);
    check(gultall_handle_close(scoped) == 0);
    check(gultall_handle_close(unscoped) == 0);
    hook(0x11e, sealed);
    check(gultall_handle_close(sealed) == 0);
    check(gultall_handle_close(producer) == 0);
    atomic_store_explicit(&attempt_stale_store, 1, memory_order_release);
    spin();
#elif defined(VM_REUSE)
    hook(0x119, 0);
    int64_t base = gultall_allocate(0, 69632, 3); check(base > 0);
    for (unsigned off = 0; off < 69632; off += 4096) { check(WORD(base+off) == 0); WORD(base+off) = 6789; }
    hook(0x119, base);
    for (unsigned off = 0; off < 69632; off += 4096) check(WORD(base+off) == 6789);
#elif defined(VM_EXHAUST_EXIT)
    hook(0x115, 0);
#elif defined(VM_RETIRE) || defined(VM_CHURN)
#ifdef VM_CHURN
    uint64_t length = 2097152;
#else
    uint64_t length = 33554432;
#endif
    int64_t base = gultall_allocate(0, length, 3); check(base > 0); BYTE(base) = 77;
#elif defined(VM_RESERVED)
    int64_t base = gultall_reserve(4096); check(base > 0); (void)WORD(base); fail();
#else
#ifdef VM_UNMAPPED
    uint64_t length = 69632;
#else
    uint64_t length = 4096;
#endif
#if defined(VM_RO)
    uint64_t permissions = 1;
#elif defined(VM_RX)
    uint64_t permissions = 5;
#else
    uint64_t permissions = 3;
#endif
    int64_t base = gultall_allocate(0, length, permissions); check(base > 0);
#if defined(VM_UNMAPPED) || defined(VM_UNMAPPED_LOCAL)
#ifdef VM_UNMAPPED
    hook(0x117, base);
#endif
    WORD(base) = 1234; hook(0x102, 0); check(WORD(base) == 1234);
    check(gultall_release(base, length) == 0);
#ifndef VM_UNMAPPED_LOCAL
    hook(0x118, 0); hook(0x102, 0);
#endif
    (void)WORD(base);
#elif defined(VM_RO)
    BYTE(base) = 1;
#elif defined(VM_NX)
    BYTE(base) = 0xc3; execute(base);
#elif defined(VM_RX)
    execute(base);
#endif
    fail();
#endif

    return 0;
}
