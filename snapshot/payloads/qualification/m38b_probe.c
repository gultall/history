#include "../lib/gultall.h"

static int same(const char *left, const char *right) {
    while (*left && *left == *right) {
        left++;
        right++;
    }
    return *left == *right;
}

static int burst(int paced) {
    const char path[] = "/tests/m38b_probe";
    const char argument[] = "fault";
    const gultall_arg args[] = {
        {(uint64_t)path, sizeof(path) - 1},
        {(uint64_t)argument, sizeof(argument) - 1},
    };
    gultall_spawn_environment_desc spawn = {
        sizeof spawn, 2, 0, (uint64_t)path, sizeof(path) - 1,
        (uint64_t)args, sizeof(args) / sizeof(args[0]), 0, 0, 0, 0,
    };
    for (unsigned i = 0; i < 72; i++) {
        int64_t handle = gultall_process_spawn((uint64_t)&spawn);
        if (handle <= 0) return 3;
        gultall_wait_result result;
        gultall_wait_desc wait = {
            .size = sizeof(wait), .version = 1, .handles = (uint64_t)&handle,
            .count = 1, .result = (uint64_t)&result,
        };
        int64_t rc = gultall_process_wait((uint64_t)&wait);
        if (gultall_handle_close(handle) != 0 || rc != 0 ||
            result.kind != GULTALL_PROCESS_FAULTED || result.detail != 6) return 4;
        if (paced && i % 8 == 7) {
            wait.flags = GULTALL_WAIT_FINITE_DEADLINE;
            wait.handles = 0;
            wait.count = 0;
            wait.deadline_ns = gultall_monotonic_time() + 250000000;
            if (gultall_process_wait((uint64_t)&wait) != -110) return 5;
        }
    }
    return 0;
}

int payload_main(const gultall_startup *startup) {
    if (startup->argc < 2) return 1;
    const char *const *argv = (const char *const *)startup->argv;
    const char *mode = argv[1];
    if (startup->argc == 3 && same(mode, "terminate")) {
        uint64_t pid = 0;
        for (const char *ch = argv[2]; *ch; ch++) {
            if (*ch < '0' || *ch > '9' || pid > UINT64_MAX / 10 - 1) return 1;
            pid = pid * 10 + (unsigned)(*ch - '0');
        }
        return gultall_process_terminate(pid) != 0;
    }
    if (startup->argc != 2) return 1;
    if (same(mode, "empty")) {
        gultall_personal_crash record;
        gultall_crash_details details;
        details.registers.rax = 42;
        if (gultall_crash_read_details(0, &details) || details.registers.rax != 42) return 2;
        record.event.id = 99;
        return gultall_crash_personal(0, &record) != 0 || record.event.id != 99;
    }
    if (same(mode, "personal") || same(mode, "paged")) {
        int page = same(mode, "paged");
        gultall_personal_crash event, again;
        if (gultall_crash_personal(0, &event) != 1 || !event.event.id ||
            event.event.vector != (page ? 14 : 6) || !event.event.thread || event.event.dropped || event.event.storage_failures)
            return 2;
        if (gultall_crash_personal(0, &again) != 1 || again.event.id != event.event.id ||
            gultall_raw(58, 6, 0, 0) != -14 ||
            gultall_crash_personal(event.event.id, &again) || again.event.id != event.event.id)
            return 3;
        gultall_crash_details details;
        if (gultall_crash_read_details(0, &details) != 1 ||
            details.personal.event.id != event.event.id ||
            details.personal.event.instruction != event.event.instruction ||
            gultall_raw(58, 7, 0, 0) != -14 ||
            gultall_crash_read_details(event.event.id, &details)) return 4;
        const gultall_crash_registers *r = &details.registers;
        if (!r->rsp || r->cs != 35 || r->ss != 27 || !(r->flags & 2) ||
            r->error != (page ? 4 : 0) || r->address != (page ? 0x456 : 0)) return 5;
        if (!page && (r->rax != 0x123456789abcdef0ULL || r->r15 != 0xfedcba9876543210ULL)) return 6;
        return 0;
    }
    if (same(mode, "normal")) return 7;
    if (same(mode, "denied")) {
        gultall_crash_event event;
        uint8_t slot[GULTALL_CRASH_SLOT_BYTES];
        for (unsigned i = 0; i < sizeof(slot); i++) ((volatile uint8_t *)slot)[i] = 0;
        return gultall_crash_peek(&event) != -13 || gultall_crash_ack(1) != -13 ||
               gultall_crash_bind_boot(1) != -13 || gultall_crash_read_slot(0, slot) != -13 ||
               gultall_crash_write_slot(0, slot) != -13 || gultall_crash_storage_failed() != -13;
    }
    if (same(mode, "fault")) __asm__ volatile(
        "movabs $0x123456789abcdef0, %%rax; movabs $0xfedcba9876543210, %%r15; ud2"
        ::: "rax", "r15");
    if (same(mode, "address")) __asm__ volatile("mov (%0), %%rax" :: "r"(0x456UL) : "rax", "memory");
    if (same(mode, "page")) __asm__ volatile("mov (%0), %%rax" :: "r"(0UL) : "rax", "memory");
    if (same(mode, "burst")) return burst(0);
    if (same(mode, "paced")) return burst(1);
    return 2;
}
