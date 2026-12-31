#include "user_memory.h"

#define PTR(p) ((uint64_t)(uintptr_t)(p))

static int64_t open(const char *path, uint64_t rights, uint64_t version) {
    gultall_fs_open_authorized_desc d = {
        {version == 1 ? 48 : 56, version, 0, PTR(path), user_strlen(path), rights}, 0
    };
    return gultall_fs_open(PTR(&d));
}

static int check_input(void) {
    const char *keyboard = "/dev/keyboard-i8042";
    for (uint64_t version = 1; version <= 2; ++version) {
        int64_t handle = open(keyboard, GULTALL_FS_METADATA, version);
        if (handle < 0) return 1;
        gultall_fs_metadata meta;
        gultall_fs_metadata_desc stat = {sizeof stat, 1, 0, handle, PTR(&meta)};
        gultall_input_event event;
        gultall_fs_io_desc read = {sizeof read, 1, 0, handle, PTR(&event), sizeof event, 0};
        gultall_input_info info = {.size = sizeof info, .version = 1};
        gultall_input_state state = {.size = sizeof state, .version = 1};
        if (gultall_fs_stat(PTR(&stat)) != 0 || meta.kind != GULTALL_FS_DEVICE_KIND ||
            gultall_fs_read(PTR(&read)) != -13 || gultall_input_sync(handle, &state) != -13 ||
            gultall_input_set_leds(handle, 0) != -13 || gultall_input_get_info(handle, &info) != -25 ||
            gultall_handle_close(handle) != 0) return 2;
        if (open(keyboard, GULTALL_FS_METADATA | GULTALL_FS_READ, version) != -13 ||
            open(keyboard, GULTALL_FS_CONTROL, version) != -13) return 3;
    }
    return 0;
}

static int check_mount(uint64_t partition) {
    static const char data[] = "/data";
    static const char name[] = "ioctl-probe";
    static const char mounted[] = "/mnt/ioctl-probe";
    const char other[] = "/mnt";
    gultall_fs_open_desc dir = {sizeof dir, 1, GULTALL_FS_DIRECTORY, PTR(other),
                              sizeof other - 1, GULTALL_FS_METADATA};
    int64_t wrong = gultall_fs_open(PTR(&dir));
    if (wrong < 0) return 17;
    gultall_disk_request request = {sizeof request, 1, 0, (uint64_t)wrong, 0,
                                  PTR(data), sizeof data - 1};
    if (gultall_disk_ioctl(partition, GULTALL_DISK_MOUNT_PATH, &request) != -116) return 18;

    request.revision = 0;
    request.buffer = PTR(name);
    request.length = sizeof name - 1;
    if (gultall_disk_ioctl(partition, GULTALL_DISK_MOUNT, &request) != 0) return 19;

    char path[sizeof mounted] = {0};
    request.buffer = PTR(path);
    request.length = sizeof mounted - 2;
    if (gultall_disk_ioctl(partition, GULTALL_DISK_QUERY_MOUNT_PATH, &request) != -34 || path[0])
        return 20;
    request.length = sizeof path;
    if (gultall_disk_ioctl(partition, GULTALL_DISK_QUERY_MOUNT_PATH, &request) != sizeof mounted - 1 ||
        !user_equal(path, mounted)) return 21;
    request.buffer = request.length = 0;
    if (gultall_disk_ioctl(partition, GULTALL_DISK_UNMOUNT, &request) != 0 ||
        gultall_handle_close(wrong) != 0) return 22;
    return 0;
}

static int check_capacity(uint64_t disk, uint64_t partition) {
    gultall_disk_info info;
    gultall_disk_request request = {sizeof request, 1, 0, 0, 0, PTR(&info), sizeof info};
    if (gultall_disk_ioctl(disk, GULTALL_DISK_INFO, &request) != 1) return 23;
    gultall_format_capacity capacity = {0};
    request.revision = info.revision + 1;
    request.cursor = 16384;
    request.buffer = PTR(&capacity);
    request.length = sizeof capacity;
    if (gultall_disk_ioctl(disk, GULTALL_DISK_FORMAT_CAPACITY, &request) != -116) return 24;
    request.revision = info.revision;
    if (gultall_disk_ioctl(partition, GULTALL_DISK_FORMAT_CAPACITY, &request) != -22) return 25;
    request.cursor = 8;
    if (gultall_disk_ioctl(disk, GULTALL_DISK_FORMAT_CAPACITY, &request) != -28) return 26;
    request.cursor = 16384;
    if (capacity.blocks != 0 || gultall_disk_ioctl(disk, GULTALL_DISK_FORMAT_CAPACITY, &request) != 1 ||
        capacity.block_bytes != 4096 || capacity.blocks != 2048 ||
        capacity.free_blocks != 891 || capacity.free_inodes != 2038) return 27;
    return 0;
}

static int check_reservation(uint64_t partition) {
    int64_t lease = open("/dev/nvme0", GULTALL_FS_METADATA | GULTALL_FS_CONTROL, 1);
    int64_t peer = open("/dev/nvme0", GULTALL_FS_CONTROL, 1);
    int64_t boot = open("/dev/usb0", GULTALL_FS_METADATA | GULTALL_FS_CONTROL, 1);
    if (lease < 0 || peer < 0 || boot < 0) return 28;
    gultall_disk_info info;
    gultall_disk_request query = {sizeof query, 1, 0, 0, 0, PTR(&info), sizeof info};
    if (gultall_disk_ioctl(lease, GULTALL_DISK_INFO, &query) != 1) return 29;
    gultall_install_plan plan = {.size = sizeof plan, .version = 1, .retained_data = 2};
    gultall_disk_request reserve = {sizeof reserve, 1, 0, info.revision + 1, 0,
                                  PTR(&plan), sizeof plan};
    static const char mount_name[] = "ioctl-reservation-busy";
    gultall_disk_request mount = {sizeof mount, 1, 0, 0, 0,
                                    PTR(mount_name), sizeof mount_name - 1};
    if (gultall_disk_ioctl(partition, GULTALL_DISK_MOUNT, &mount) != 0 ||
        gultall_disk_ioctl(lease, GULTALL_DISK_INSTALL_RESERVE, &reserve) != -16)
        return 38;
    mount.buffer = mount.length = 0;
    if (gultall_disk_ioctl(partition, GULTALL_DISK_UNMOUNT, &mount) != 0 ||
        gultall_disk_ioctl(lease, GULTALL_DISK_INFO, &query) != 1)
        return 39;
    reserve.revision = info.revision + 1;
    if (gultall_disk_ioctl(lease, GULTALL_DISK_INSTALL_RESERVE, &reserve) != -116) return 30;
    reserve.revision = info.revision;
    if (gultall_disk_ioctl(lease, GULTALL_DISK_INSTALL_RESERVE, &reserve) != 0) return 31;
    gultall_disk_request empty = {sizeof empty, 1, 0, 0, 0, 0, 0};
    if (gultall_disk_ioctl(peer, GULTALL_DISK_INSTALL_RESERVE, &reserve) != -16 ||
        gultall_disk_ioctl(peer, GULTALL_DISK_RESCAN, &empty) != -16 ||
        gultall_disk_ioctl(peer, GULTALL_DISK_INSTALL_RELEASE, &empty) != -13) return 32;
    empty.cursor = partition;
    if (gultall_disk_ioctl(lease, GULTALL_DISK_INSTALL_FORMAT, &empty) != -13) return 33;
    if (gultall_handle_close(lease) != 0 ||
        gultall_disk_ioctl(peer, GULTALL_DISK_INSTALL_RESERVE, &reserve) != 0) return 34;
    empty.cursor = 0;
    if (gultall_disk_ioctl(peer, GULTALL_DISK_INSTALL_RELEASE, &empty) != 0 ||
        gultall_handle_close(peer) != 0) return 35;
    if (gultall_disk_ioctl(boot, GULTALL_DISK_INFO, &query) != 1) return 36;
    reserve.revision = info.revision;
    if (gultall_disk_ioctl(boot, GULTALL_DISK_INSTALL_RESERVE, &reserve) != -13 ||
        gultall_handle_close(boot) != 0) return 37;
    return 0;
}

static int check_disk(void) {
    int64_t file = open("/etc/version.jsonc", GULTALL_FS_METADATA, 1);
    int64_t disk = open("/dev/nvme0", GULTALL_FS_METADATA, 1);
    int64_t partition = open("/dev/nvme0p2", GULTALL_FS_METADATA | GULTALL_FS_CONTROL, 1);
    if (file < 0 || disk < 0 || partition < 0) return 4;

    gultall_check_info result = {.status = UINT64_MAX};
    gultall_disk_request d = {sizeof d, 1, 0, 0, 0, PTR(&result), sizeof result};
    uint64_t op = GULTALL_DISK_CHECK;
    if (gultall_disk_ioctl(file, op, &d) != -95) return 5;
    if (gultall_disk_ioctl(disk, op, &d) != -22) return 6;
    d.revision = 1;
    if (gultall_disk_ioctl(partition, op, &d) != -22) return 7;
    d.revision = 0;
    d.cursor = 1;
    if (gultall_disk_ioctl(partition, op, &d) != -22) return 8;
    op = GULTALL_DISK_REPAIR;
    gultall_disk_info info;
    gultall_disk_request query = {sizeof query, 1, 0, 0, 0, PTR(&info), sizeof info};
    if (gultall_disk_ioctl(partition, GULTALL_DISK_INFO, &query) != 1) return 9;
    d.revision = info.revision;
    if (gultall_disk_ioctl(partition, op, &d) != -22 || result.status != UINT64_MAX) return 10;

    gultall_recovery_file candidate = {.inode = UINT64_MAX};
    op = GULTALL_DISK_NEXT_RECOVERY_FILE;
    d.buffer = PTR(&candidate);
    d.length = sizeof candidate;
    d.cursor = 0;
    d.revision = 1;
    if (gultall_disk_ioctl(partition, op, &d) != -22 || candidate.inode != UINT64_MAX) return 11;
    d.revision = 0;
    d.cursor = (uint64_t)UINT32_MAX + 1;
    if (gultall_disk_ioctl(partition, op, &d) != -22 || candidate.inode != UINT64_MAX) return 12;
    op = GULTALL_DISK_RECOVER_FILE;
    d.cursor = 11;
    d.length = 0;
    if (gultall_disk_ioctl(partition, op, &d) != -22) return 13;
    d.buffer = 0;
    d.length = sizeof candidate;
    if (gultall_disk_ioctl(partition, op, &d) != -22) return 14;
    d.length = 0;
    d.revision = file;
    if (gultall_disk_ioctl(partition, op, &d) != -13) return 15;
    int status = check_capacity(disk, partition);
    if (status == 0) status = check_reservation(partition);
    return status ? status : check_mount(partition);
}

int payload_main(const gultall_startup *startup __attribute__((unused))) {
    int status = check_input();
    if (status == 0) status = check_disk();
    if (status != 0) return status;
    static const char pass[] = "M29b storage ABI and input isolation PASS\n";
    return gultall_console_write(PTR(pass), sizeof pass - 1) != sizeof pass - 1;
}
