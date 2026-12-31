// Opt-in guest client for M33 access checks and ext4 fault injection.
#include "commands/common.h"

enum { ARM_READ = 1, RELEASE_READ, PASSED_READ, ARM_ACCOUNTS, ARM_ACL, CHECK_STICKY };
enum { BEFORE = 1, AFTER, RESUME };
static const char probe[] = "/tests/m33_probe";
static const char tag_file[] = "/data/shared/m33-tag-file";
static const char acl_file[] = "/data/shared/m33-fault-file";

static int64_t control(uint64_t operation, uint64_t stage) {
    return gultall_raw(0x16a, operation, stage, 0);
}

static int child(uint64_t handle, uint64_t stage) {
    unsigned char byte = 0;
    if (!handle || control(ARM_READ, stage))
        return 1;
    int64_t count = io(29, handle, &byte, 1, 0);
    if (stage == BEFORE ? count != -13 || byte != 0 : count != 1 || byte != 't')
        return 2;
    byte = 0;
    if (io(29, handle, &byte, 1, 0) != -13 || byte != 0)
        return 3;
    return 0;
}

static int retained(uint64_t stage) {
    int64_t file = open_path(tag_file, 0, GULTALL_FS_READ);
    unsigned char byte = 0;
    if (file < 0 || io(29, file, &byte, 1, 0) != 1 || byte != 't')
        return 4;
    char mode[] = {(char)('0' + stage), 0};
    const gultall_arg args[] = {{PTR(probe), sizeof probe - 1}, {PTR(mode), 1}};
    const gultall_attachment grant = {(uint64_t)file, GULTALL_FS_READ};
    const gultall_spawn_environment_desc spawn = {
        sizeof spawn, 2, 0, PTR(probe), sizeof probe - 1, PTR(args), 2, PTR(&grant), 1, 0, 0,
    };
    int64_t process = gultall_process_spawn(PTR(&spawn));
    if (process < 0)
        return 5;
    gultall_wait_result result = {0};
    uint64_t completion = (uint64_t)process;
    const gultall_wait_desc wait = {
        sizeof wait, 1, GULTALL_WAIT_FINITE_DEADLINE, PTR(&completion), 1,
        gultall_monotonic_time() + UINT64_C(35000000000), PTR(&result), 0,
    };
    if (gultall_process_wait(PTR(&wait)) || result.kind != GULTALL_PROCESS_EXITED || result.status)
        return 6;
    byte = 0;
    if (io(29, file, &byte, 1, 0) != -13 || byte != 0)
        return 7;
    if (open_path(tag_file, 0, GULTALL_FS_READ) != -13 || control(PASSED_READ, stage))
        return 8;
    return 0;
}

static int64_t acl(uint64_t op, void *buffer, uint64_t bytes) {
    const gultall_fs_acl_desc d = {
        sizeof d, 1, 0, op, PTR(acl_file), sizeof acl_file - 1, PTR(buffer), bytes,
    };
    return gultall_fs_acl(&d);
}

static int acl_failure(void) {
    unsigned char before[24], after[24], policy[4] = {0};
    if (acl(GULTALL_ACL_INSPECT, before, sizeof before) != sizeof before || control(ARM_ACL, 0))
        return 9;
    if (acl(GULTALL_ACL_SET_ACCESS, policy, sizeof policy) != -12 ||
        acl(GULTALL_ACL_INSPECT, after, sizeof after) != sizeof after)
        return 10;
    for (unsigned i = 0; i < sizeof before; i++)
        if (before[i] != after[i])
            return 11;
    int64_t file = open_path(acl_file, 0, GULTALL_FS_READ);
    unsigned char byte = 0;
    if (file < 0 || io(29, file, &byte, 1, 0) != 1 || byte != 'a')
        return 12;
    text("ACL ENOMEM preserved state\n");
    return 0;
}

int payload_main(const gultall_startup *startup) {
    uint64_t mode = gultall_argument(startup);
    if (startup->grant_count == 1 && (mode == BEFORE || mode == AFTER))
        return child(gultall_grant(startup, 0), mode);
    int result = 13;
    switch (mode) {
    case BEFORE:
    case AFTER:
        result = retained(mode);
        break;
    case RESUME:
    case ARM_ACCOUNTS:
        result = control(mode == RESUME ? RELEASE_READ : ARM_ACCOUNTS, 0) != 0;
        break;
    case ARM_ACL:
        result = acl_failure();
        break;
    case CHECK_STICKY:
        result = control(CHECK_STICKY, 0);
        break;
    }
    if (result)
        return error("m33_probe", "stage", result);
    return finish(0);
}
