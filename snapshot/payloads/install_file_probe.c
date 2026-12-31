#include "commands/common.h"

static int64_t disk_op(uint64_t handle, uint64_t operation, uint64_t revision,
                       uint64_t cursor, void *buffer, uint64_t bytes) {
    gultall_disk_request request = {sizeof request, 1, 0, revision, cursor, PTR(buffer), bytes};
    return gultall_disk_ioctl(handle, operation, &request);
}

static int64_t file_op(uint64_t disk, gultall_install_file *file) {
    return disk_op(disk, GULTALL_DISK_INSTALL_FILE, 0, 0, file, sizeof *file);
}

static int64_t mount_fresh(uint64_t disk, uint64_t part) {
    gultall_disk_info info;
    int64_t result = disk_op(disk, GULTALL_DISK_INFO, 0, 0, &info, sizeof info);
    if (result != 1) return result < 0 ? result : -1;
    gultall_install_plan plan = {.size = sizeof plan, .version = 1, .fresh_data = 1};
    result = disk_op(disk, GULTALL_DISK_INSTALL_RESERVE, info.revision, 0, &plan, sizeof plan);
    if (result != 0) return result;
    result = disk_op(disk, GULTALL_DISK_INSTALL_FORMAT, 0, part, 0, 0);
    if (result != 0) return result;
    return disk_op(disk, GULTALL_DISK_INSTALL_MOUNT, 0, part, 0, 0);
}

static int check_lengths(uint64_t disk, uint64_t part) {
    static char path[257], target[4097], actual[4095];
    for (unsigned i = 0; i < sizeof path; ++i) path[i] = 'p';
    path[1] = '/';
    for (unsigned i = 0; i < sizeof target; ++i) target[i] = 'x';

    int64_t result = mount_fresh(disk, part);
    if (result != 0) return error("fixture", "positive mount", result);
    gultall_install_file file = {sizeof file, 1, 0, GULTALL_INSTALL_MKDIR,
                               PTR(path), 1, 0755, 0, 0, 0};
    result = file_op(disk, &file);
    if (result != 0) return error("mkdir", "parent", result);
    file.action = GULTALL_INSTALL_SYMLINK;
    file.path_length = 256;
    file.mode = 0777;
    file.buffer = PTR(target);
    file.length = 4095;
    result = file_op(disk, &file);
    if (result != 0) return error("symlink", "256-byte path and 4095-byte target", result);
    file.action = GULTALL_INSTALL_READLINK;
    file.mode = 0;
    file.buffer = PTR(actual);
    result = file_op(disk, &file);
    if (result != sizeof actual) return error("readlink", "4095-byte target", result);
    for (unsigned i = 0; i < sizeof actual; ++i)
        if (actual[i] != target[i]) return error("readlink", "content mismatch", i);

    const char owned[] = "private";
    gultall_install_file owned_dir = {sizeof owned_dir, 1, 0, GULTALL_INSTALL_MKDIR_OWNED,
                                    PTR(owned), sizeof owned - 1, 0, 65537, 0, 0};
    result = file_op(disk, &owned_dir);
    if (result != 0) return error("mkdir", "32-bit private owner", result);
    result = disk_op(disk, GULTALL_DISK_INSTALL_SEAL, 0, 0, 0, 0);
    if (result != 0) return error("fixture", "seal populated volume", result);
    result = disk_op(disk, GULTALL_DISK_INSTALL_MOUNT, 1, part, 0, 0);
    if (result != 0) return error("fixture", "read-only mount", result);
    gultall_install_binding binding = {0};
    owned_dir.action = GULTALL_INSTALL_STAT;
    owned_dir.offset = 0;
    owned_dir.buffer = PTR(&binding);
    owned_dir.length = sizeof binding;
    result = file_op(disk, &owned_dir);
    if (result != sizeof binding || binding.owner != 65537 || binding.stat.kind != 1 ||
        binding.stat.mode != 0700 || binding.inode < 11 || binding.generation == 0)
        return error("stat", "durable inode binding", result);
    gultall_install_stat old_stat = {0};
    owned_dir.buffer = PTR(&old_stat);
    owned_dir.length = sizeof old_stat;
    result = file_op(disk, &owned_dir);
    if (result != sizeof old_stat || old_stat.mode != 0700)
        return error("stat", "original result size", result);
    result = disk_op(disk, GULTALL_DISK_INSTALL_RELEASE, 0, 0, 0, 0);
    if (result != 0) return error("fixture", "release", result);

    const struct {
        unsigned path_bytes, target_bytes;
        int expected;
        const char *label;
    } cases[] = {
        {257, 1, -36, "257-byte path"},
        {256, 1, -36, "256-byte ext4 name"},
        {1, 4096, -36, "4096-byte target"},
        {1, 4097, -22, "4097-byte target"},
    };
    path[1] = 'p';
    for (unsigned i = 0; i < sizeof cases / sizeof cases[0]; ++i) {
        // An admitted file error marks the plan failed. Use a fresh reservation
        // and private volume for each negative so every call reaches the ABI.
        result = mount_fresh(disk, part);
        if (result != 0) return error("fixture", cases[i].label, result);
        file.action = GULTALL_INSTALL_SYMLINK;
        file.path_length = cases[i].path_bytes;
        file.mode = 0777;
        file.buffer = PTR(target);
        file.length = cases[i].target_bytes;
        result = file_op(disk, &file);
        if (result != cases[i].expected) return error("unexpected symlink result", cases[i].label, result);
        result = disk_op(disk, GULTALL_DISK_INSTALL_RELEASE, 0, 0, 0, 0);
        if (result != 0) return error("release", cases[i].label, result);
    }
    return 0;
}

static int check_esp(uint64_t esp) {
    gultall_disk_info info;
    int64_t result = disk_op(esp, GULTALL_DISK_INFO, 0, 0, &info, sizeof info);
    if (result != 1) return error("info", "ESP", result);
    _Alignas(512) unsigned char output[513];
    output[0] = output[1] = 0xff;
    result = disk_op(esp, GULTALL_DISK_INSTALL_ESP_READ, info.revision, 0, output + 1, 512);
    if (result != 512 || output[0] != 0xff || output[1] != 0)
        return error("ESP read", "unaligned buffer with whole sector", result);
    result = disk_op(esp, GULTALL_DISK_INSTALL_ESP_READ, info.revision, 0, output + 1, 511);
    if (result != -22) return error("ESP read", "non-sector transfer length", result);
    return 0;
}

int payload_main(const gultall_startup *startup __attribute__((unused))) {
    const uint64_t rights = GULTALL_FS_CONTROL | GULTALL_FS_METADATA;
    int64_t disk = open_path("/dev/vd1", 0, rights);
    int64_t part = open_path("/dev/vd1p1", 0, rights);
    int64_t esp = open_path("/dev/vd1p2", 0, rights);
    if (disk < 0 || part < 0 || esp < 0) return error("open", "fixture disk", -2);
    if (check_lengths(disk, part) || check_esp(esp)) return 1;
    return !(text("M30a installation file lengths and ESP alignment PASS\n") && flush());
}
