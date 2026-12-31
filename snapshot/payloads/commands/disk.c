#include "storage_input.h"

static int64_t show_long_mount_path(const gultall_disk_info *part) {
    char path[sizeof part->name + 6] = "/dev/";
    for (uint64_t i = 0; i < sizeof part->name && part->name[i]; ++i)
        path[5 + i] = part->name[i];
    int64_t handle = open_path(path, 0, GULTALL_FS_METADATA);
    if (handle < 0) return handle;
    user_buffer buffer = {0};
    int64_t result = -34;
    while (result == -34) {
        if (buffer.capacity > UINT64_MAX / 2 ||
            !user_grow(&buffer, buffer.capacity ? buffer.capacity * 2 : 512)) {
            result = -12;
            break;
        }
        result = storage_call(handle, GULTALL_DISK_QUERY_MOUNT_PATH, 0, 0,
                              buffer.data, buffer.capacity);
    }
    if (result > 0) {
        text("    mounted at ");
        storage_label(buffer.data, (uint64_t)result);
        text("\n");
    }
    user_free(&buffer);
    gultall_handle_close(handle);
    return result;
}

static int64_t partitions(uint64_t handle, const gultall_disk_info *disk) {
    if (!(disk->flags & (GULTALL_DISK_GPT | GULTALL_DISK_MBR | GULTALL_DISK_WHOLE_VOLUME))) {
        text(disk->flags & GULTALL_DISK_MAP_UNAVAILABLE ? "  Partition map unavailable.\n"
                                                    : "  No verified GPT.\n");
        return 0;
    }
    uint64_t cursor = 0;
    for (;;) {
        gultall_disk_info part;
        int64_t result = storage_call(handle, GULTALL_DISK_PARTITION, 0, cursor, &part, sizeof part);
        if (result <= 0) return result;
        if (part.revision != disk->revision) return -116;
        storage_partition(&part);
        if (part.flags & GULTALL_DISK_LONG_MOUNT_PATH) {
            result = show_long_mount_path(&part);
            if (result < 0 && result != -2) return result;
        }
        cursor = part.index;
    }
}

static int list(void) {
    int64_t dir = open_path("/dev", GULTALL_FS_DIRECTORY, GULTALL_FS_ENUMERATE);
    if (dir < 0) return error("disk", "/dev", dir);
    user_buffer path = {0};
    int64_t result = 0;
    if (!user_grow(&path, 4096)) {
        result = -12;
        goto done;
    }
    memcpy(path.data, "/dev/", 5);
    uint64_t cursor = 0;
    for (;;) {
        gultall_fs_entry entry;
        gultall_fs_enumerate_desc d = {64, 1, 0, dir, cursor,
            PTR(path.data + 5), path.capacity - 6, PTR(&entry)};
        result = gultall_fs_enumerate(PTR(&d));
        if (result == -34) {
            path.length = 5;
            if (path.capacity > UINT64_MAX / 2 || !user_grow(&path, path.capacity * 2)) {
                result = -12;
                break;
            }
            continue;
        }
        if (result <= 0) break;
        cursor = entry.next_cookie;
        if (entry.kind != GULTALL_FS_DEVICE_KIND) continue;
        path.data[5 + entry.name_bytes] = 0;
        int64_t handle = open_path((const char*)path.data, 0, GULTALL_FS_METADATA);
        if (handle == -2 || handle == -19 || handle == -13) continue;
        if (handle < 0) {
            result = handle;
            break;
        }
        gultall_disk_info info;
        result = storage_info(handle, &info);
        if (result == 1 && !info.index) {
            storage_identity(&info);
            if (info.alias[0]) {
                text("  alias ");
                storage_path(info.alias);
                text("\n");
            }
            result = partitions(handle, &info);
        }
        gultall_handle_close(handle);
        if (result < 0 && result != -95 && result != -116) break;
    }
done:
    user_free(&path);
    gultall_handle_close(dir);
    return result < 0 ? error("disk", "list", result) : finish(0);
}

#include "disk_editor.h"

static int mount_partition(uint64_t handle, const char *path, const gultall_startup *startup) {
    uint64_t length = user_strlen(path);
    uint64_t mode = command_get(&native_command_result, "read-only")->count
        ? GULTALL_DISK_MOUNT_READ_ONLY : 0;
    int64_t result = storage_call(handle, GULTALL_DISK_MOUNT_PATH, 0, mode, (void*)path, length);
    if (result == -39) {
        int64_t target = open_path(path, GULTALL_FS_DIRECTORY, GULTALL_FS_METADATA);
        if (target < 0) return error("disk mount", path, target);
        storage_input input = {0};
        result = storage_input_open(&input, startup);
        if (result >= 0) {
            text("Mounting at ");
            storage_label((const uint8_t*)path, length);
            text(" will hide the directory's contents until you unmount the partition.\n");
            result = storage_confirm(&input);
        }
        storage_input_close(&input);
        if (result > 0)
            result = storage_call(handle, GULTALL_DISK_MOUNT_PATH, (uint64_t)target, mode,
                                  (void*)path, length);
        else if (!result) {
            gultall_handle_close(target);
            text("Mount canceled.\n");
            return finish(0);
        }
        gultall_handle_close(target);
    }
    if (result < 0) return error("disk mount", path, result);
    text("Mounted ");
    storage_label((const uint8_t*)path, length);
    text("\n");
    return finish(0);
}

static int ramfs(const char *path, uint64_t operation) {
    int64_t base = open_path(".", GULTALL_FS_DIRECTORY, GULTALL_FS_METADATA);
    if (base < 0) return error("disk", ".", base);
    gultall_ramfs_request request = {
        .size = sizeof request, .version = 1, .path = (uint64_t)(uintptr_t)path,
        .length = user_strlen(path),
    };
    int64_t result = gultall_ramfs_ioctl(base, operation, &request);
    gultall_handle_close(base);
    if (result < 0) return error("disk", path, result);
    text(operation == GULTALL_RAMFS_MOUNT ? "Mounted ramfs at " : "Unmounted ramfs at ");
    text(path);
    text("\n");
    return finish(0);
}

int payload_main(const gultall_startup *startup) {
    const char *op = native_command_result.interface->id;
    if (user_equal(op, "list")) return list();
    if (user_equal(op, "disk")) return usage("disk <list|edit|rescan|mount|unmount|mount-ramfs|unmount-ramfs>");
    const char *const *args = (const char *const *)native_command_result.operands.data;
    if (user_equal(op, "mount-ramfs")) return ramfs(args[0], GULTALL_RAMFS_MOUNT);
    if (user_equal(op, "unmount-ramfs")) return ramfs(args[0], GULTALL_RAMFS_UNMOUNT);
    int64_t handle = open_path(args[0], 0, GULTALL_FS_METADATA | GULTALL_FS_CONTROL);
    if (handle < 0) return error("disk", args[0], handle);
    int status;
    if (user_equal(op, "edit")) {
        status = edit(handle, args[0], startup);
    } else if (user_equal(op, "rescan")) {
        int64_t result = storage_call(handle, GULTALL_DISK_RESCAN, 0, 0, 0, 0);
        if (result < 0) status = error("disk rescan", args[0], result);
        else { text("Partition devices refreshed.\n"); status = finish(0); }
    } else if (user_equal(op, "unmount")) {
        int64_t result = storage_call(handle, GULTALL_DISK_UNMOUNT, 0, 0, 0, 0);
        if (result == -16) {
            text("Volume is busy. Close open files, leave its directories, and unmount any volumes it contains.\n");
            status = finish(1);
        } else if (result < 0) status = error("disk unmount", args[0], result);
        else { text("Unmounted "); text(args[0]); text("\n"); status = finish(0); }
    } else {
        status = mount_partition(handle, args[1], startup);
    }
    gultall_handle_close(handle);
    return status;
}
