#include <stdatomic.h>
#include "../lib/gultall.h"

static _Noreturn void failed(unsigned line) {
    char location[] = "M46A syscall assertion at line 000\n";
    size_t first = sizeof location - 5;
    location[first] = '0' + line / 100 % 10;
    location[first + 1] = '0' + line / 10 % 10;
    location[first + 2] = '0' + line % 10;
    gultall_stderr_write(location, sizeof location - 1);
    gultall_exit_status(1);
}
#define check(condition) do { if (!(condition)) failed(__LINE__); } while (0)
#define PTR(p) ((uintptr_t)(p))

static int equal(const void *left, const void *right, size_t size) {
    const unsigned char *a = left, *b = right;
    for (size_t i = 0; i < size; ++i)
        if (a[i] != b[i]) return 0;
    return 1;
}

static uint32_t current_apic_id(void) {
    uint32_t eax = 1, ebx = 0, ecx = 0, edx = 0;
    __asm__ volatile("cpuid" : "+a"(eax), "=b"(ebx), "+c"(ecx), "=d"(edx));
    return ebx >> 24;
}

static inline void pause_cpu(void) { __asm__ volatile("pause" ::: "memory"); }

static inline void call_address(uint64_t address) {
    __asm__ volatile("call *%%rax" : "+a"(address)
                     : : "rcx", "rdx", "rsi", "rdi", "r8", "r9", "r10", "r11", "memory", "cc");
}

struct elf64_phdr {
    uint32_t p_type, p_flags;
    uint64_t p_offset, p_vaddr, p_paddr, p_filesz, p_memsz, p_align;
};

static atomic_int peer_mode;
static atomic_uint peer_apic;
static atomic_int peer_primed;
static atomic_int main_revoked;
static atomic_uint_fast64_t target_address;

__attribute__((used)) static uint64_t fault_peer(uint64_t arg) {
    (void)arg;
    uint64_t addr = atomic_load_explicit(&target_address, memory_order_acquire);
    int mode = atomic_load_explicit(&peer_mode, memory_order_acquire);
    atomic_store_explicit(&peer_apic, current_apic_id(), memory_order_release);
    if (mode == 1) {
        *(volatile uint64_t *)addr = 0x1234;
    } else if (mode == 2) {
        call_address(addr);
    } else {
        volatile uint8_t *byte = (volatile uint8_t *)addr;
        *byte = *byte;
    }
    atomic_store_explicit(&peer_primed, 1, memory_order_release);
    for (unsigned spin = 0; !atomic_load_explicit(&main_revoked, memory_order_acquire); ++spin) {
        pause_cpu();
        if (spin >= 200000) {
            gultall_nanosleep(100000);
            spin = 0;
        }
    }
    if (mode == 1) {
        *(volatile uint64_t *)addr = 0x5678;
    } else if (mode == 2) {
        call_address(addr);
    } else {
        volatile uint8_t *byte = (volatile uint8_t *)addr;
        *byte = (uint8_t)(*byte ^ 1);
    }
    return 1;
}

__attribute__((naked, used)) static void fault_peer_entry(void) {
    __asm__ volatile("call fault_peer\nmov %rax,%rdi\nmov $7,%eax\nsyscall\nud2");
}

static _Noreturn void run_fault_child(int mode) {
    uint64_t base = 0, len = 4096, prot_flags = 0;
    if (mode == 1 || mode == 2) {
        int64_t mapped = gultall_mmap(0, 4096, 3,
                                        GULTALL_MAP_PRIVATE | GULTALL_MAP_ANONYMOUS,
                                        UINT64_MAX, 0);
        check(mapped > 0);
        base = (uint64_t)mapped;
        if (mode == 2) {
            *(volatile uint8_t *)base = 0xc3; // RET
            check(gultall_mprotect(base, 4096, 5, 0) == 0);
        }
    } else {
        static const char library[] = "/lib/libm46a_native.so";
        char name[64];
        gultall_image_map_result image = {
            .size = sizeof image, .version = 1,
            .path = PTR(name), .path_capacity = sizeof name,
        };
        check(gultall_image_map(PTR(library), sizeof library - 1, 0, 0, PTR(&image)) == 0);
        const struct elf64_phdr *phdrs = (const struct elf64_phdr *)(uintptr_t)image.phdr;
        for (uint64_t i = 0; i < image.phnum; ++i) {
            if (phdrs[i].p_type == 0x6474e552U) {
                uint64_t start = image.load_bias + phdrs[i].p_vaddr;
                uint64_t end = start + phdrs[i].p_memsz;
                base = start & ~4095ULL;
                len = ((end + 4095ULL) & ~4095ULL) - base;
                break;
            }
        }
        check(base != 0 && len != 0);
        prot_flags = GULTALL_SEAL_RELRO;
    }

    atomic_store_explicit(&target_address, base, memory_order_release);
    atomic_store_explicit(&peer_mode, mode, memory_order_release);
    gultall_thread_desc thread = {48, 1, 0, PTR(fault_peer_entry), 0, 16384};
    int64_t handle = gultall_thread_create(PTR(&thread));
    check(handle > 0);
    for (unsigned spin = 0; !atomic_load_explicit(&peer_primed, memory_order_acquire); ++spin) {
        pause_cpu();
        if (spin >= 200000) {
            gultall_nanosleep(100000);
            spin = 0;
        }
    }
    check(gultall_mprotect(base, len, GULTALL_PROT_READ, prot_flags) == 0);
    atomic_store_explicit(&main_revoked, 1, memory_order_release);
    check(gultall_thread_join((uint64_t)handle) == 0);
    gultall_exit_status(2);
}

static void check_fault_child(const char *mode_arg, size_t mode_len) {
    static const char self[] = "/tests/m46a_syscalls";
    gultall_arg args[] = {
        {PTR(self), sizeof self - 1},
        {PTR(mode_arg), mode_len},
    };
    gultall_spawn_environment_desc spawn = {
        .size = sizeof spawn, .version = 2,
        .path = PTR(self), .path_bytes = sizeof self - 1,
        .arguments = PTR(args), .argument_count = 2,
    };
    int64_t child = gultall_process_spawn(PTR(&spawn));
    check(child > 0);
    gultall_wait_result result = {0};
    gultall_wait_desc wait = {sizeof wait, 1, 0, PTR(&child), 1, 0, PTR(&result), 0};
    check(gultall_process_wait(PTR(&wait)) == 0);
    check(gultall_handle_close((uint64_t)child) == 0);
    check(result.kind == GULTALL_PROCESS_FAULTED && result.detail == 14);
}

int payload_main(const gultall_startup *startup) {
    if (startup->argc == 2) {
        const char *text = (const char *)(uintptr_t)((const uint64_t *)(uintptr_t)startup->argv)[1];
        size_t len = 0;
        while (text[len])
            len++;
        if (len == 11 && equal(text, "fault-write", 11))
            run_fault_child(1);
        if (len == 10 && equal(text, "fault-exec", 10))
            run_fault_child(2);
        if (len == 11 && equal(text, "fault-relro", 11))
            run_fault_child(3);
    }

    static const char library[] = "/lib/libm46a_native.so";
    static const char invalid[] = "/lib/libm46a_malformed.so";
    static const char interpreter[] = "/tests/m46a_native";
    static const char missing[] = "/lib/libm46a_missing_direct.so";
    static const char directory[] = "/lib";

    gultall_fs_open_desc open = {
        sizeof open, 1, 0, PTR(library), sizeof library - 1, GULTALL_FS_READ
    };
    int64_t handle = gultall_fs_open(PTR(&open));
    check(handle > 0);
    check(gultall_mmap(0, 4096, 3, GULTALL_MAP_PRIVATE, handle, 0) == -95);
    check(gultall_mmap(0, 4096, 5, GULTALL_MAP_PRIVATE, handle, 0) == -95);
    check(gultall_handle_close(handle) == 0);
    check(gultall_mprotect(4096, UINT64_MAX, GULTALL_PROT_READ, 0) == -75);

    char name[64], original_name[64];
    for (size_t i = 0; i < sizeof name; ++i)
        name[i] = original_name[i] = '!';
    gultall_image_map_result output = {
        .size = sizeof output, .version = 1, .base = 9876,
        .path = PTR(name), .path_capacity = sizeof name,
    };
    gultall_image_map_result original = output;
    check(gultall_image_map(PTR(invalid), sizeof invalid - 1, 0, 0, PTR(&output)) == -8);
    check(equal(&output, &original, sizeof output) && equal(name, original_name, sizeof name));
    check(gultall_image_map(PTR(interpreter), sizeof interpreter - 1, 0, 0, PTR(&output)) == -95);
    check(equal(&output, &original, sizeof output) && equal(name, original_name, sizeof name));
    check(gultall_image_map(PTR(missing), sizeof missing - 1, 0, 0, PTR(&output)) == -2);
    check(equal(&output, &original, sizeof output) && equal(name, original_name, sizeof name));
    check(gultall_image_map(PTR(directory), sizeof directory - 1, 0, 0, PTR(&output)) == -22);
    check(equal(&output, &original, sizeof output) && equal(name, original_name, sizeof name));
    check(gultall_image_map(PTR(library), sizeof library - 1, 0, 0, 16) == -14);
    check(equal(&output, &original, sizeof output) && equal(name, original_name, sizeof name));
    check(gultall_image_map(PTR(library), sizeof library - 1, 0, 0, PTR(&output) + 1) == -22);
    check(equal(&output, &original, sizeof output) && equal(name, original_name, sizeof name));

    output.path = PTR(&output);
    original = output;
    check(gultall_image_map(PTR(library), sizeof library - 1, 0, 0, PTR(&output)) == -22);
    check(equal(&output, &original, sizeof output) && equal(name, original_name, sizeof name));

    output.path = PTR(name);
    output.path_capacity = 1;
    original = output;
    check(gultall_image_map(PTR(library), sizeof library - 1, 0, 0, PTR(&output)) == -34);
    check(equal(&output, &original, sizeof output) && equal(name, original_name, sizeof name));

    output.path_capacity = sizeof name;
    original = output;
    check(gultall_image_map(PTR(library), sizeof library - 1, PTR(&output) & ~4095ULL, 1,
                              PTR(&output)) == -22);
    check(equal(&output, &original, sizeof output) && equal(name, original_name, sizeof name));

    check(gultall_image_map(PTR(library), sizeof library - 1, 0, 0, PTR(&output)) == 0);
    check(output.base != 0 && output.span_bytes != 0
          && output.path_bytes == sizeof library - 1 && equal(name, library, sizeof library));

    gultall_image_map_result collide = {
        .size = sizeof collide, .version = 1, .base = 1234,
        .path = PTR(original_name), .path_capacity = sizeof original_name,
    };
    gultall_image_map_result collide_before = collide;
    check(gultall_image_map(PTR(library), sizeof library - 1, output.base, 1, PTR(&collide))
          == -17);
    check(equal(&collide, &collide_before, sizeof collide));
    check(gultall_munmap(output.base, output.span_bytes) == 0);

    check_fault_child("fault-write", 11);
    check_fault_child("fault-exec", 10);
    check_fault_child("fault-relro", 11);

    static const char passed[] = "M46A direct VM and image ABI: PASS (cpl3-faults=3)\n";
    return gultall_stdout_write(passed, sizeof passed - 1) == sizeof passed - 1 ? 0 : 1;
}
