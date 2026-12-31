#include "commands/common.h"

static int64_t query(uint64_t op) {
    gultall_login_desc desc = { .size = sizeof desc, .version = 1, .operation = op };
    return gultall_login_control(&desc);
}

static int sensitive_endpoint(void) {
    gultall_endpoint_desc desc = { sizeof desc, 1, GULTALL_ENDPOINT_SENSITIVE, 1, 4097 };
    if (gultall_endpoint_create(PTR(&desc)) != -22)
        return 12;
    desc.maximum = 8;
    int64_t handle = gultall_endpoint_create(PTR(&desc));
    if (handle <= 0)
        return 13;
    uint64_t word = UINT64_C(0xd4b76818c724903b);
    gultall_message_desc message = { sizeof message, 1, 0, (uint64_t)handle, PTR(&word), sizeof word };
    if (gultall_message_send(PTR(&message)) != sizeof word)
        return 14;
    word = 0;
    if (gultall_message_receive(PTR(&message)) != sizeof word || word != UINT64_C(0xd4b76818c724903b))
        return 15;
    return 0;
}

static int64_t rename_entry(const char *from, const char *to) {
    gultall_fs_rename_desc desc = {
        sizeof desc, 1, 0, PTR(from), user_strlen(from), PTR(to), user_strlen(to)
    };
    return gultall_fs_rename(PTR(&desc));
}

static bool same_name_inode(int64_t handle, const char *name) {
    gultall_fs_metadata old, current;
    int64_t opened = open_path(name, 0, GULTALL_FS_METADATA);
    if (opened < 0) return false;
    bool same = metadata(handle, &old) == 0 && metadata(opened, &current) == 0 &&
                old.instance == current.instance && old.inode == current.inode;
    gultall_handle_close(opened);
    return same;
}

static bool enumerates_item(int64_t directory) {
    char name[8];
    gultall_fs_entry entry;
    const gultall_fs_enumerate_desc desc = {
        sizeof desc, 1, 0, (uint64_t)directory, 2, PTR(name), sizeof name, PTR(&entry)
    };
    return gultall_fs_enumerate(PTR(&desc)) == 1 && entry.name_bytes == 4 &&
           name[0] == 'i' && name[1] == 't' && name[2] == 'e' && name[3] == 'm';
}

static int rename_home_boundary(void) {
    const char *inside = "/home/root/m32a-rename";
    const char *outside = "/data/shared/m32a-rename";
    const char *other = "/data/home/alice/m32a-rename";
    uint64_t marker = UINT64_C(0x6a89b9f859d153e2), readback = 0;
    int64_t file = open_path(inside, GULTALL_FS_CREATE,
                            GULTALL_FS_READ | GULTALL_FS_WRITE | GULTALL_FS_METADATA);
    if (file < 0 || io(30, file, &marker, sizeof marker, 0) != sizeof marker)
        return 18;
    if (rename_entry(inside, other) != -13 || rename_entry(inside, outside) != 0 ||
        open_path(inside, 0, GULTALL_FS_METADATA) != -2 || !same_name_inode(file, outside))
        return 19;
    if (rename_entry(outside, other) != -13 || rename_entry(outside, inside) != 0 ||
        open_path(outside, 0, GULTALL_FS_METADATA) != -2 || !same_name_inode(file, inside) ||
        io(29, file, &readback, sizeof readback, 0) != sizeof readback || readback != marker)
        return 20;
    if (rename_entry(inside, "/tmp/m32a-rename") != -18 || path_call(34, inside, 0) != 0)
        return 21;
    gultall_handle_close(file);

    const char *public_dir = "/data/shared/m32a-dir";
    const char *private_dir = "/home/root/m32a-dir";
    const char *descendant = "/data/shared/m32a-dir/child";
    if (path_call(28, public_dir, 0) || path_call(28, descendant, 0) ||
        path_call(35, descendant, 0))
        return 22;
    int64_t directory = open_path(".", GULTALL_FS_DIRECTORY, GULTALL_FS_ENUMERATE);
    file = open_path("item", GULTALL_FS_CREATE, GULTALL_FS_METADATA);
    if (file < 0 || directory < 0 || rename_entry(public_dir, private_dir) != 0 ||
        !same_name_inode(file, "item") || !same_name_inode(file, "/home/root/m32a-dir/child/item") ||
        !enumerates_item(directory))
        return 23;
    if (rename_entry(private_dir, public_dir) != 0 || !same_name_inode(file, "item") ||
        !same_name_inode(file, "/data/shared/m32a-dir/child/item") || !enumerates_item(directory) ||
        path_call(34, "item", 0))
        return 24;
    gultall_handle_close(file);
    if (path_call(35, "/home/root", 0) || path_call(34, descendant, GULTALL_FS_REMOVE_DIRECTORY) ||
        path_call(34, public_dir, GULTALL_FS_REMOVE_DIRECTORY))
        return 25;
    char name[2];
    gultall_fs_entry entry;
    const gultall_fs_enumerate_desc dot = {
        sizeof dot, 1, 0, (uint64_t)directory, 0, PTR(name), sizeof name, PTR(&entry)
    };
    if (gultall_fs_enumerate(PTR(&dot)) != 1 || entry.name_bytes != 1 || name[0] != '.')
        return 38;
    gultall_handle_close(directory);
    return 0;
}

enum {
    PRE_MOVE, REL_OPEN, ABS_OPEN, REL_CREATE, ABS_CREATE, AFTER_MOVE_OUT, HOME_FILES
};
// The test-only init acquires these files, then grants them at Alice's launch.
static int check_granted_home_files(const gultall_startup *start) {
    unsigned failures = 0;
    const uint64_t marker = UINT64_C(0x48a591cefb7be97d);
    if (start->grant_count != HOME_FILES)
        return 39;
    for (unsigned i = 0; i < HOME_FILES; ++i) {
        uint64_t file = gultall_grant(start, i), word = marker, readback = 0;
        gultall_fs_metadata stat;
        int64_t stat_result = metadata(file, &stat);
        int64_t write_result = io(30, file, &word, sizeof word, 0);
        int64_t read_result = io(29, file, &readback, sizeof readback, 0);
        int64_t truncate_result = truncate_file(file);
        bool allowed = i == PRE_MOVE || i == AFTER_MOVE_OUT;
        bool correct = allowed
            ? stat_result == 0 && write_result == sizeof word && read_result == sizeof readback &&
                readback == marker && truncate_result == 0
            : stat_result == -13 && write_result == -13 && read_result == -13 && truncate_result == -13;
        if (!correct)
            failures |= 1u << i;
        gultall_handle_close(file);
    }
    return (int)failures;
}

static int64_t move(const char *source, const char *target) {
    static const char name[] = "/bin/mv";
    const gultall_arg args[] = {
        {PTR(name), sizeof name - 1}, {PTR(source), user_strlen(source)}, {PTR(target), user_strlen(target)}
    };
    const gultall_spawn_environment_desc spawn = {sizeof spawn, 2, 0, PTR(name), sizeof name - 1, PTR(args), 3, 0, 0, 0, 0};
    int64_t child = gultall_process_spawn(PTR(&spawn));
    if (child < 0) return child;
    uint64_t handle = (uint64_t)child;
    gultall_wait_result result;
    const gultall_wait_desc wait = {sizeof wait, 1, 0, PTR(&handle), 1, 0, PTR(&result), 0};
    int64_t status = gultall_process_wait(PTR(&wait));
    gultall_handle_close(handle);
    if (status < 0) return status;
    return result.kind == GULTALL_PROCESS_EXITED ? (int64_t)result.status : -5;
}

static int move_mount_boundary(void) {
    const char *source = "/home/root/m32a-move";
    const char *target = "/tmp/m32a-move";
    const char *readonly = "/etc/m32a-move";
    uint64_t marker = UINT64_C(0xf8132a016cda0cea), readback[2];
    int64_t file = open_path(source, GULTALL_FS_CREATE, GULTALL_FS_READ | GULTALL_FS_WRITE);
    if (file < 0 || io(30, file, &marker, sizeof marker, 0) != sizeof marker)
        return 26;
    gultall_handle_close(file);
    if (move(source, readonly) != 1 || open_path(readonly, 0, GULTALL_FS_METADATA) != -2)
        return 27;
    file = open_path(source, 0, GULTALL_FS_READ);
    if (file < 0 || io(29, file, readback, sizeof readback, 0) != sizeof marker || readback[0] != marker)
        return 28;
    gultall_handle_close(file);
    file = open_path(target, GULTALL_FS_CREATE, GULTALL_FS_WRITE);
    if (file < 0 || io(30, file, &marker, sizeof marker, sizeof marker) != sizeof marker)
        return 29;
    gultall_handle_close(file);
    if (move(source, target) != 0 || open_path(source, 0, GULTALL_FS_METADATA) != -2)
        return 30;
    file = open_path(target, 0, GULTALL_FS_READ);
    if (file < 0 || io(29, file, readback, sizeof readback, 0) != sizeof marker || readback[0] != marker)
        return 31;
    gultall_handle_close(file);
    if (move(target, source) != 0 || open_path(target, 0, GULTALL_FS_METADATA) != -2)
        return 32;
    file = open_path(source, 0, GULTALL_FS_READ);
    if (file < 0 || io(29, file, readback, sizeof readback, 0) != sizeof marker || readback[0] != marker ||
        path_call(34, source, 0))
        return 33;
    gultall_handle_close(file);

    // The destination copy succeeds before removal fails on read-only root.
    const char *version = "/etc/version.jsonc";
    if (move(version, target) != 1)
        return 34;
    file = open_path(version, 0, GULTALL_FS_READ);
    int64_t copy = open_path(target, 0, GULTALL_FS_READ);
    char original[256], copied[256];
    if (file < 0 || copy < 0)
        return 35;
    int64_t bytes = io(29, file, original, sizeof original, 0);
    if (bytes <= 0 || bytes >= (int64_t)sizeof original ||
        io(29, copy, copied, sizeof copied, 0) != bytes || path_call(34, target, 0))
        return 36;
    for (int64_t i = 0; i < bytes; i++)
        if (original[i] != copied[i]) return 37;
    gultall_handle_close(copy);
    gultall_handle_close(file);
    return 0;
}

int payload_main(const gultall_startup *start) {
    const int64_t session = query(GULTALL_LOGIN_SELF_SESSION);
    int64_t account = query(GULTALL_LOGIN_SELF_ACCOUNT);
    if (account == 1001 && session > 0)
        return check_granted_home_files(start);
    if (account != 1000)
        return 1;
    if (session <= 0)
        return 9;
    if (query(GULTALL_LOGIN_CREATE) != -13 || query(GULTALL_LOGIN_DIRECTORY) != -13)
        return 10;
    if (query(GULTALL_LOGIN_LOOKUP_DIRECTORY) <= 0)
        return 11;
    if (gultall_local_power_request(GULTALL_POWER_SHUTDOWN) != -13 ||
        gultall_local_power_request(GULTALL_POWER_REBOOT) != -13 ||
        gultall_local_power_serve() != -13 || gultall_local_power_wait() != -13 ||
        gultall_local_logout() != -13)
        return 17;
    if (open_path("/home/root", GULTALL_FS_DIRECTORY, GULTALL_FS_METADATA) <= 0 ||
        open_path("/data/home/alice", GULTALL_FS_DIRECTORY, GULTALL_FS_METADATA) != -13 ||
        open_path("/data/state/accounts", 0, GULTALL_FS_READ) != -13 ||
        open_path("/data/etc/init/services/unauthorized.jsonc", GULTALL_FS_CREATE, GULTALL_FS_WRITE) != -13)
        return 2;
    if (open_path("login-probe-file", start->argc == 2 ? 0 : GULTALL_FS_CREATE,
                  GULTALL_FS_METADATA) < 0)
        return 3;
    if (start->argc == 2) {
        uint64_t done = gultall_grant(start, 0);
        gultall_message_desc message = {sizeof message,1,0,done,PTR(&session),sizeof session};
        if (gultall_message_send(PTR(&message)) != sizeof session)
            return 4;
        gultall_wait_result result;
        gultall_wait_desc sleep = {sizeof sleep,1,1,0,0,UINT64_MAX,PTR(&result),0};
        gultall_process_wait(PTR(&sleep));
        return 5;
    }
    int rename = rename_home_boundary();
    if (rename != 0)
        return rename;
    int moved = move_mount_boundary();
    if (moved != 0)
        return moved;
    int sensitive = sensitive_endpoint();
    if (sensitive != 0)
        return sensitive;
    int64_t disk = open_path("/dev/vd0", 0, GULTALL_FS_METADATA | GULTALL_FS_CONTROL);
    if (disk <= 0 || gultall_ioctl((uint64_t)disk, GULTALL_DISK_INSTALL_RESERVE, 0) != -13)
        return 16;
    gultall_endpoint_desc endpoint = {sizeof endpoint,1,0,1,sizeof session};
    int64_t ready = gultall_endpoint_create(PTR(&endpoint));
    if (ready < 0)
        return 6;
    static const char path[] = "/tests/login_probe";
    const gultall_arg args[] = {{PTR(path),sizeof path-1},{PTR("child"),5}};
    const gultall_attachment grant = {(uint64_t)ready,1};
    const gultall_spawn_environment_desc spawn = {sizeof spawn,2,0,PTR(path),sizeof path-1,PTR(args),2,PTR(&grant),1, 0, 0};
    if (gultall_process_spawn(PTR(&spawn)) < 0)
        return 7;
    int64_t child_session = 0;
    gultall_message_desc reply = {sizeof reply,1,0,(uint64_t)ready,PTR(&child_session),sizeof child_session};
    if (gultall_message_receive(PTR(&reply)) != sizeof child_session || child_session != session)
        return 8;
    return 0;
}
