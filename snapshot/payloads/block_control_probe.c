#include "lib/gultall.h"
#include <stdbool.h>

static int64_t open(const char *path, uint64_t length, uint64_t rights) {
    gultall_fs_open_desc d = {48, 1, 0, (uint64_t)path, length, rights};
    return gultall_fs_open((uint64_t)&d);
}

static int64_t call(uint64_t handle, uint64_t op, uint64_t revision, gultall_disk_info *info) {
    gultall_disk_request d = {sizeof d, 1, 0, revision, 0,
                         (uint64_t)info, info ? sizeof *info : 0};
    return gultall_disk_ioctl(handle, op, &d);
}

static int64_t gpt(uint64_t handle, uint64_t op, uint64_t revision, uint64_t cursor,
                   const void *buffer, uint64_t length) {
    gultall_disk_request d = {sizeof d, 1, 0, revision, cursor,
                         (uint64_t)buffer, length};
    return gultall_disk_ioctl(handle, op, &d);
}

static bool check_transport(uint64_t disk, uint64_t metadata_only) {
    gultall_disk_info info;
    info.revision = UINT64_MAX;
    gultall_disk_request request = {sizeof request, 1, 0, 0, 0, (uint64_t)&info, sizeof info};
    if (gultall_raw(49, (uint64_t)&request, 0, 0) != -38 ||
        gultall_ioctl(disk, GULTALL_DISK_GPT_WRITE + 1, 1) != -25 ||
        gultall_ioctl(metadata_only, GULTALL_DISK_RESCAN, 1) != -13 ||
        gultall_ioctl(disk, GULTALL_DISK_INFO, 1) != -14) return false;
    request.size -= 8;
    if (gultall_disk_ioctl(disk, GULTALL_DISK_INFO, &request) != -22) return false;
    request.size = sizeof request;
    request.version = 2;
    if (gultall_disk_ioctl(disk, GULTALL_DISK_INFO, &request) != -95) return false;
    request.version = 1;
    request.flags = 1;
    if (gultall_disk_ioctl(disk, GULTALL_DISK_INFO, &request) != -95 ||
        info.revision != UINT64_MAX) return false;
    request.flags = 0;
    return gultall_disk_ioctl(metadata_only, GULTALL_DISK_INFO, &request) == 1;
}

static bool check_append(uint64_t disk, uint64_t part, uint64_t read_only, uint64_t boot,
                         uint64_t revision, const gultall_disk_info *existing) {
    gultall_gpt_bounds bounds = {0};
    if (gpt(part, GULTALL_DISK_GPT_BOUNDS, revision, 0, &bounds, sizeof bounds) != -22 ||
        gpt(disk, GULTALL_DISK_GPT_BOUNDS, revision - 1, 0, &bounds, sizeof bounds) != -116 ||
        gpt(disk, GULTALL_DISK_GPT_BOUNDS, revision, 0, &bounds, sizeof bounds - 1) != -22 ||
        gpt(disk, GULTALL_DISK_GPT_BOUNDS, revision, 0, &bounds, sizeof bounds) != 1 ||
        bounds.first > existing->first || bounds.last <= existing->first ||
        bounds.entries != 128 || bounds.alignment != 2048) return false;
    uint64_t first = existing->first + existing->blocks;
    first += (bounds.alignment - first % bounds.alignment) % bounds.alignment;
    if (bounds.last < first + bounds.alignment) return false;
    gultall_gpt_range valid = {first, bounds.alignment};
    if (gpt(read_only, GULTALL_DISK_GPT_APPEND, revision, 0, &valid, sizeof valid) != -13 ||
        gpt(part, GULTALL_DISK_GPT_APPEND, revision, 0, &valid, sizeof valid) != -22 ||
        gpt(boot, GULTALL_DISK_GPT_APPEND, revision, 0, &valid, sizeof valid) != -16 ||
        gpt(disk, GULTALL_DISK_GPT_APPEND, revision - 1, 0, &valid, sizeof valid) != -116 ||
        gpt(disk, GULTALL_DISK_GPT_APPEND, revision, 1, &valid, sizeof valid) != -22 ||
        gpt(disk, GULTALL_DISK_GPT_APPEND, revision, 0, &valid, 0) != -22 ||
        gpt(disk, GULTALL_DISK_GPT_APPEND, revision, 0, &valid, sizeof valid * 129) != -28 ||
        gpt(disk, GULTALL_DISK_GPT_APPEND, revision, 0, (void*)1, sizeof valid) != -14)
        return false;
    const struct { gultall_gpt_range range; int64_t result; } invalid[] = {
        {{first, 1}, -22},
        {{first + 1, 1}, -22},
        {{first + bounds.alignment, 0}, -22},
        {{first + bounds.alignment, UINT64_MAX}, -75},
        {{first + bounds.alignment, bounds.last - first + 2}, -22},
        {{existing->first, 1}, -22},
    };
    for (unsigned i = 0; i < sizeof invalid / sizeof *invalid; ++i) {
        gultall_gpt_range pair[] = {valid, invalid[i].range};
        if (gpt(disk, GULTALL_DISK_GPT_APPEND, revision, 0, pair, sizeof pair) != invalid[i].result)
            return false;
    }
    static const gultall_gpt_range full_table[128] = {0};
    if (gpt(disk, GULTALL_DISK_GPT_APPEND, revision, 0, full_table, sizeof full_table) != -28)
        return false;
    gultall_disk_info current;
    return call(disk, GULTALL_DISK_INFO, 0, &current) == 1 && current.revision == revision &&
           call(part, GULTALL_DISK_INFO, 0, &current) == 1;
}

static bool check_table(uint64_t disk, uint64_t read_only, uint64_t boot, uint64_t revision,
                        gultall_gpt_entry *table, uint64_t bytes) {
    if (gpt(disk, GULTALL_DISK_GPT_TABLE, revision - 1, 0, table, bytes) != -116 ||
        gpt(disk, GULTALL_DISK_GPT_TABLE, revision, 0, table, bytes - 1) != -22 ||
        gpt(disk, GULTALL_DISK_GPT_TABLE, revision, 0, table, bytes) != 1 ||
        gpt(read_only, GULTALL_DISK_GPT_WRITE, revision, 0, table, bytes) != -13 ||
        gpt(boot, GULTALL_DISK_GPT_WRITE, revision, 1, table, bytes) != -16 ||
        gpt(disk, GULTALL_DISK_GPT_WRITE, revision, 1, table, bytes) != -95 ||
        gpt(disk, GULTALL_DISK_GPT_WRITE, revision, 2, table, bytes) != -22 ||
        gpt(disk, GULTALL_DISK_GPT_WRITE, revision, 0, (void*)1, bytes) != -14)
        return false;

    table[0].first += 2048;
    if (gpt(disk, GULTALL_DISK_GPT_WRITE, revision, 0, table, bytes) != -22) return false;
    table[0].first -= 2048;
    table[1].first = 1;
    if (gpt(disk, GULTALL_DISK_GPT_WRITE, revision, 0, table, bytes) != -22) return false;
    table[1].first = table[0].first;
    table[1].last = table[0].last;
    for (unsigned i = 0; i < 16; ++i) table[1].type[i] = table[0].type[i];
    if (gpt(disk, GULTALL_DISK_GPT_WRITE, revision, 0, table, bytes) != -22) return false;
    gultall_disk_info current;
    return call(disk, GULTALL_DISK_INFO, 0, &current) == 1 && current.revision == revision;
}

static bool append_success(uint64_t disk, uint64_t part, const gultall_disk_info *old) {
    /* M29c fixture has p1 and p4, with space for one new range after each. */
    const gultall_gpt_range ranges[] = {{67584, 2048}, {401408, 4096}};
    gultall_disk_info current;
    if (gpt(disk, GULTALL_DISK_GPT_APPEND, old->revision, 0, ranges, sizeof ranges) != 0 ||
        call(disk, GULTALL_DISK_INFO, 0, &current) != 1 || current.revision == old->revision ||
        call(part, GULTALL_DISK_INFO, 0, &current) != -116) return false;
    const char paths[][sizeof "/dev/nvme0p2"] = {"/dev/nvme0p2", "/dev/nvme0p3"};
    for (unsigned i = 0; i < sizeof ranges / sizeof *ranges; ++i) {
        int64_t handle = open(paths[i], sizeof paths[i] - 1, GULTALL_FS_METADATA);
        if (handle < 0 || call(handle, GULTALL_DISK_INFO, 0, &current) != 1 ||
            current.index != i + 2 || current.revision == old->revision ||
            current.first != ranges[i].first || current.blocks != ranges[i].blocks) return false;
    }
    return true;
}

static bool replace_changed_media(uint64_t disk, uint64_t part, const gultall_disk_info *old) {
    gultall_disk_info before, after;
    return call(disk, GULTALL_DISK_INFO, 0, &before) == 1 && before.revision == old->revision &&
           call(disk, GULTALL_DISK_REPLACE_GPT, before.revision, 0) == -116 &&
           call(disk, GULTALL_DISK_INFO, 0, &after) == 1 && after.revision == before.revision &&
           after.flags == before.flags && call(part, GULTALL_DISK_INFO, 0, &after) == 1 &&
           after.revision == old->revision && after.first == old->first && after.blocks == old->blocks;
}

int payload_main(const gultall_startup *startup) {
    const char disk[] = "/dev/nvme0";
    const char part[] = "/dev/nvme0p1";
    const char boot[] = "/dev/usb0";
    const uint64_t metadata = GULTALL_FS_METADATA;
    const uint64_t control = metadata | GULTALL_FS_CONTROL;
    int64_t disk_open = open(disk, sizeof disk - 1, control);
    int64_t part_open = open(part, sizeof part - 1, control);
    if (disk_open < 0 || part_open < 0) return 1;
    gultall_disk_info old, replacement;
    if (startup->argc > 1) {
        if (startup->argc != 2 || call(part_open, GULTALL_DISK_INFO, 0, &old) != 1) return 1;
        switch (gultall_argument(startup)) {
        case 1: {
            static const char pass[] = "M29c direct GPT append and publication PASS\n";
            return !append_success(disk_open, part_open, &old) ||
                   gultall_console_write((uint64_t)pass, sizeof pass - 1) != sizeof pass - 1;
        }
        case 2: {
            static const char pass[] = "M29c GPT replace rejected changed media at current revision PASS\n";
            return !replace_changed_media(disk_open, part_open, &old) ||
                   gultall_console_write((uint64_t)pass, sizeof pass - 1) != sizeof pass - 1;
        }
        default: return 1;
        }
    }
    int64_t read_only = open(disk, sizeof disk - 1, metadata);
    int64_t boot_open = open(boot, sizeof boot - 1, control);
    if (read_only < 0 || boot_open < 0 || !check_transport(disk_open, read_only)) return 1;
    static const char transport[] = "M29d block ioctl request and retired syscall PASS\n";
    if (gultall_console_write((uint64_t)transport, sizeof transport - 1) != sizeof transport - 1)
        return 1;

    if (open(part, sizeof part - 1, GULTALL_FS_READ) != -13 ||
        call(read_only, GULTALL_DISK_RESCAN, 0, 0) >= 0 ||
        call(boot_open, GULTALL_DISK_RESCAN, 0, 0) != -16 ||
        call(part_open, GULTALL_DISK_INFO, 0, &old) != 1 ||
        call(disk_open, GULTALL_DISK_RESCAN, 0, 0) != 0) return 2;

    int64_t new_open = open(part, sizeof part - 1, control);
    if (new_open < 0 || call(new_open, GULTALL_DISK_INFO, 0, &replacement) != 1 ||
        old.revision == replacement.revision || old.first != replacement.first ||
        old.blocks != replacement.blocks ||
        call(part_open, GULTALL_DISK_INFO, 0, &old) != -116 ||
        call(part_open, GULTALL_DISK_FORMAT_EXT4, replacement.revision, 0) != -116 ||
        call(new_open, GULTALL_DISK_FORMAT_EXT4, old.revision, 0) != -116 ||
        call(disk_open, GULTALL_DISK_REPLACE_GPT, old.revision, 0) != -116) return 3;
    static const char pass[] = "M29a block handle rights and stale revisions PASS\n";
    if (gultall_console_write((uint64_t)pass, sizeof pass - 1) != sizeof pass - 1) return 4;
    if (!check_append(disk_open, new_open, read_only, boot_open, replacement.revision,
                      &replacement)) return 5;
    static const char append[] = "M29c GPT append validation and isolation PASS\n";
    if (gultall_console_write((uint64_t)append, sizeof append - 1) != sizeof append - 1) return 6;
    const uint64_t bytes = sizeof(gultall_gpt_entry) * GULTALL_GPT_ENTRIES;
    int64_t address = gultall_allocate(0, bytes, 3);
    if (address < 0) return 7;
    volatile uint8_t *pages = (void*)(uint64_t)address;
    for (uint64_t i = 0; i < bytes; i += 4096) pages[i] = 0;
    bool checked = check_table(disk_open, read_only, boot_open, replacement.revision,
                               (void*)(uint64_t)address, bytes);
    if (gultall_release(address, bytes) != 0 || !checked) return 8;
    static const char write[] = "M29c full GPT write validation and isolation PASS\n";
    return gultall_console_write((uint64_t)write, sizeof write - 1) != sizeof write - 1;
}
