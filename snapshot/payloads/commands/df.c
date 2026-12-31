#include "storage_ui.h"

static int inspect(const char *path, bool human) {
    int64_t handle = open_path(path, 0, GULTALL_FS_METADATA);
    if (handle == -21) handle = open_path(path, GULTALL_FS_DIRECTORY, GULTALL_FS_METADATA);
    if (handle < 0) return error("df", path, handle);
    user_buffer mount = {0};
    gultall_storage_info info;
    int64_t result = -34;
    while (result == -34) {
        if (mount.capacity > UINT64_MAX / 2 ||
            !user_grow(&mount, mount.capacity ? mount.capacity * 2 : 4096)) {
            result = -12;
            break;
        }
        gultall_storage_desc d = {
            sizeof d, 1, GULTALL_STORAGE_MOUNT, handle, PTR(&info), PTR(mount.data), mount.capacity
        };
        result = gultall_storage(PTR(&d));
    }
    if (result == 0) {
        storage_counted_path((const uint8_t *)path, user_strlen(path));
        text("  mount=");
        storage_counted_path(mount.data, info.path_bytes);
        text("  volume=");
        if (info.volume[0]) storage_path(info.volume);
        else text("-");
        text("  disk=");
        if (info.device[0]) storage_path(info.device);
        else text("-");
        text("  type=");
        switch (info.backend) {
        case GULTALL_STORAGE_EXT4: text("ext4"); break;
        case GULTALL_STORAGE_RAMFS: text("ramfs"); break;
        case GULTALL_STORAGE_DEVFS: text("devfs"); break;
        case GULTALL_STORAGE_SYSFS: text("sysfs"); break;
        case GULTALL_STORAGE_VIRTIOFS: text("virtio-fs"); break;
        default: text("empty"); break;
        }
        if (info.backend == GULTALL_STORAGE_EXT4) {
            if (human) {
                text("  total="); storage_human_size(info.total_bytes);
                text("  used="); storage_human_size(info.total_bytes - info.free_bytes);
                text("  free="); storage_human_size(info.free_bytes);
            } else {
                text("  total="); number(info.total_bytes);
                text("  used="); number(info.total_bytes - info.free_bytes);
                text("  free="); number(info.free_bytes);
                text(" bytes");
            }
        } else text("  capacity unavailable");
        text("\n");
    }
    user_free(&mount);
    gultall_handle_close(handle);
    return result < 0 ? error("df", path, result) : 0;
}

int payload_main(const gultall_startup *startup) {
    (void)startup;
    const char *const *paths = (const void *)native_command_result.operands.data;
    uint64_t count = native_command_result.operands.length / sizeof *paths;
    int status = 0;
    bool human = command_get(&native_command_result, "human")->count != 0;
    if (!count) status = inspect(".", human);
    for (uint64_t i = 0; i < count; ++i) status |= inspect(paths[i], human);
    return finish(status);
}
