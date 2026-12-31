#include "storage_input.h"

static int create(uint64_t handle, const char *path, const gultall_startup *startup,
                  uint64_t operation, const char *filesystem, const char *label) {
    gultall_disk_info info;
    int64_t result = storage_info(handle, &info);
    if (result < 0 || !info.index) return error("format", path, result < 0 ? result : -22);
    storage_identity(&info);
    storage_partition(&info);
    if (info.flags & GULTALL_DISK_BUSY) return error("format", "partition is mounted", -16);
    if (!(info.flags & GULTALL_DISK_GPT))
        return error("format", "target is not a GPT partition", -95);
    uint64_t label_bytes = label ? user_strlen(label) : 0;
    if (label) {
        result = label_bytes ? storage_call(handle, operation, info.revision,
                                            GULTALL_DISK_FORMAT_VALIDATE_LABEL,
                                            (void *)label, label_bytes) : -22;
        if (result < 0) return error("format", "volume label validation failed", result);
        text("Volume label ");
        text(label);
        text("\n");
    }
    text("Creating ");
    text(filesystem);
    text(" replaces the existing filesystem and makes data in this partition inaccessible.\n");
    storage_input input = {0};
    result = storage_input_open(&input, startup);
    if (result >= 0) result = storage_confirm(&input);
    storage_input_close(&input);
    if (result < 0) return error("format", path, result);
    if (result == 0) {
        text("No changes written.\n");
        return finish(0);
    }
    result = storage_call(handle, operation, info.revision, 0, (void *)label, label_bytes);
    if (result < 0) return error("format", path, result);
    text(filesystem);
    text(" created and flushed.\n");
    return finish(0);
}

int payload_main(const gultall_startup *startup) {
    const command_value *type = command_get(&native_command_result, "type");
    if (!type || !type->value) return usage("format -T FILESYSTEM [-L LABEL] PARTITION");
    const char *filesystem = type->value;
    uint64_t operation;
    if (user_equal(filesystem, "ext4")) operation = GULTALL_DISK_FORMAT_EXT4;
    else if (user_equal(filesystem, "fat32")) operation = GULTALL_DISK_FORMAT_FAT32;
    else if (user_equal(filesystem, "exfat")) operation = GULTALL_DISK_FORMAT_EXFAT;
    else return usage("format -T FILESYSTEM [-L LABEL] PARTITION");
    const command_value *label = command_get(&native_command_result, "label");
    const char *const *args = (const char *const *)native_command_result.operands.data;
    int64_t handle = open_path(args[0], 0, GULTALL_FS_METADATA | GULTALL_FS_CONTROL);
    if (handle < 0) return error("format", args[0], handle);
    int status = create(handle, args[0], startup, operation, filesystem, label ? label->value : NULL);
    gultall_handle_close(handle);
    return status;
}
