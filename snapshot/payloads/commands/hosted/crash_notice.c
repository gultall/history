// Personal reads are non-consuming so the command and desktop can inspect
// the same fault. No file, process or desktop handles cross the syscall.
#include "../../lib/gultall.h"
#include "crash_notice.h"
#include <string.h>

static int module_fault(const gultall_crash_event *event) {
    static const uint8_t zero[32];
    return memcmp(event->module_sha256, zero, sizeof zero) != 0;
}

int personal_match(const uint8_t *digest, uint64_t *pid, uint64_t *tid, uint64_t *pc, uint64_t *bias) {
    gultall_personal_crash record = {0};
    const gultall_crash_event *event = &record.event;
    int found = 0;
    int64_t status;
    while ((status = gultall_crash_personal(event->id, &record)) == 1) {
        int module = module_fault(event);
        if (memcmp(module ? event->module_sha256 : event->sha256, digest, 32)) continue;
        *pid = event->process;
        *tid = event->thread;
        *pc = event->instruction;
        *bias = module ? event->module_bias : event->load_bias;
        found = 1;
    }
    return status < 0 ? -1 : found;
}

int watch_crashes(void) {
    gultall_crash_details details = {0};
    const gultall_personal_crash *record = &details.personal;
    const gultall_crash_event *event = &record->event;
    const gultall_crash_registers *r = &details.registers;
    for (;;) {
        int64_t result = gultall_crash_read_details(event->id, &details);
        if (result < 0) return 1;
        if (!result) {
            if (gultall_nanosleep(250000000) < 0) return 1;
            continue;
        }
        int module = module_fault(event);
        struct crash_info info = {
            .path = event->path, .length = event->path_len, .truncated = event->path_truncated,
            .module_path = record->module_path, .module_length = record->module_len,
            .module_truncated = record->module_truncated,
            .pid = event->process, .tid = event->thread, .pc = event->instruction,
            .reason = event->reason, .vector = event->vector,
            .bias = module ? event->module_bias : event->load_bias,
            .general = {r->rax, r->rbx, r->rcx, r->rdx, r->rsi, r->rdi, r->rbp, r->rsp,
                        r->r8, r->r9, r->r10, r->r11, r->r12, r->r13, r->r14, r->r15},
            .flags = r->flags, .cs = r->cs, .ss = r->ss, .error = r->error, .address = r->address,
            .digest = module ? event->module_sha256 : event->sha256,
        };
        show_notice(&info);
    }
}
