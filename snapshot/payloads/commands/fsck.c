#include "storage_input.h"

static void report_actions(uint64_t actions) {
    if (actions & GULTALL_REPAIRED_SUPERBLOCK) text("Restored the primary superblock.\n");
    if (actions & GULTALL_REPAIRED_REPLAY) text("Replayed the committed journal transactions.\n");
    if (actions & GULTALL_REPAIRED_ORPHANS) text("Completed pending orphan cleanup.\n");
    if (actions & GULTALL_REPAIRED_RECOVERY_FLAG) text("Cleared the journal recovery flag.\n");
}

static int report(const gultall_check_info *info) {
    report_actions(info->actions);
    switch (info->status) {
    case GULTALL_CHECK_CLEAN:
    case GULTALL_CHECK_REPAIRED:
        text("Ext4 metadata is consistent. Safe to mount.\n");
        return finish(0);
    case GULTALL_CHECK_PENDING:
        text("Interrupted write requires native recovery. Unsafe to mount as-is.\n");
        text("Run fsck repair on the same unmounted partition.\n");
        break;
    default:
        text("Unsafe to mount. Unresolved damage or an unsupported layout in ");
        switch (info->area) {
        case GULTALL_CHECK_SUPERBLOCK: text("the superblock"); break;
        case GULTALL_CHECK_JOURNAL:
            text("the journal");
            if (info->subject) {
                text(" (sequence "); number(info->subject >> 32);
                text(", block "); number(info->subject & 0xffffffffu); text(")");
            }
            break;
        case GULTALL_CHECK_ALLOCATION: text("allocation metadata, group "); number(info->subject); break;
        case GULTALL_CHECK_INODE: text("inode "); number(info->subject); break;
        case GULTALL_CHECK_DIRECTORY: text("directory inode "); number(info->subject); break;
        default: text("filesystem metadata"); break;
        }
        text(" (error -"); number(info->cause); text(": ");
        text(native_error_text(info->cause)); text(").\n");
        if (info->area == GULTALL_CHECK_JOURNAL && info->cause == 95) {
            text("Use Linux e2fsck on an unmounted copy to recover this journal.\n");
        }
        text("Use fsck recoverable to locate readable files.\n");
        break;
    }
    return finish(1);
}

static int check(uint64_t handle, const char *path, const gultall_startup *startup, bool repair) {
    uint64_t revision = 0;
    if (repair) {
        gultall_disk_info target;
        int64_t result = storage_info(handle, &target);
        if (result < 0 || !target.index) return error("fsck repair", path, result < 0 ? result : -22);
        storage_identity(&target);
        storage_partition(&target);
        if (target.flags & GULTALL_DISK_BUSY) return error("fsck repair", "partition is mounted", -16);
        text("Repair can update this partition's journal, superblock and orphan metadata.\n");
        storage_input input = {0};
        result = storage_input_open(&input, startup);
        if (result >= 0) result = storage_confirm(&input);
        storage_input_close(&input);
        if (result < 0) return error("fsck repair", path, result);
        if (result == 0) {
            text("No changes written.\n");
            return finish(0);
        }
        revision = target.revision;
    }
    gultall_check_info info;
    int64_t result = storage_call(handle, repair ? GULTALL_DISK_REPAIR : GULTALL_DISK_CHECK,
                                  revision, 0, &info, sizeof info);
    if (result < 0) {
        if (repair && result == -13) {
            text("Repair requires storage authority in an authorized live session.\n");
        }
        if (repair) text("Repair did not finish. Check the partition again before mounting.\n");
        return error("fsck", path, result);
    }
    return report(&info);
}

static int list(uint64_t handle, const char *path) {
    uint64_t cursor = 0;
    for (;;) {
        gultall_recovery_file file;
        int64_t result = storage_call(handle, GULTALL_DISK_NEXT_RECOVERY_FILE, 0,
                                      cursor, &file, sizeof file);
        if (result < 0) return error("fsck recoverable", path, result);
        if (result == 0) break;
        text("inode "); number(file.inode); text("  ");
        number(file.bytes); text(" bytes readable\n");
        cursor = file.inode;
        if (!flush()) return 1;
    }
    if (!cursor) text("No readable regular files found.\n");
    return finish(0);
}

static int recover(uint64_t source, const char *inode, const char *path) {
    uint64_t number_to_copy;
    if (!decimal(inode, &number_to_copy) || !number_to_copy || number_to_copy > UINT32_MAX)
        return usage("fsck recover PARTITION INODE NEW_FILE");
    gultall_disk_info target;
    int64_t result = storage_info(source, &target);
    if (result < 0 || !target.index)
        return error("fsck recover", "source partition", result < 0 ? result : -22);
    if (target.flags & GULTALL_DISK_BUSY)
        return error("fsck recover", "source partition is mounted", -16);
    int64_t destination = open_path(path, GULTALL_FS_CREATE, GULTALL_FS_WRITE | GULTALL_FS_TRUNCATE);
    if (destination < 0) return error("fsck recover", path, destination);
    result = storage_call(source, GULTALL_DISK_RECOVER_FILE, (uint64_t)destination,
                          number_to_copy, 0, 0);
    gultall_handle_close(destination);
    if (result < 0) {
        text("Recovery failed. The new destination may contain a partial file.\n");
        return error("fsck recover", path, result);
    }
    text("Recovered inode "); number(number_to_copy); text(" to ");
    storage_counted_path((const uint8_t *)path, user_strlen(path)); text(".\n");
    return finish(0);
}

int payload_main(const gultall_startup *startup) {
    const char *op = native_command_result.interface->id;
    if (user_equal(op, "fsck")) return usage("fsck <check|repair|recoverable|recover>");
    const char *const *args = (const void *)native_command_result.operands.data;
    bool repair = user_equal(op, "repair");
    bool copy = user_equal(op, "recover");
    uint64_t rights = GULTALL_FS_METADATA;
    if (repair || copy) rights |= GULTALL_FS_CONTROL;
    int64_t source = open_path(args[0], 0, rights);
    if (source < 0) return error("fsck", args[0], source);
    int result;
    if (user_equal(op, "recoverable")) result = list(source, args[0]);
    else if (copy) result = recover(source, args[1], args[2]);
    else result = check(source, args[0], startup, repair);
    gultall_handle_close(source);
    return result;
}
