#ifndef GULTALL_STORAGE_UI_H
#define GULTALL_STORAGE_UI_H

#include "common.h"

_Static_assert(sizeof(gultall_disk_info) == 480, "disk info");

static inline int64_t storage_call(uint64_t handle, uint64_t op, uint64_t revision,
                                   uint64_t cursor, void *buffer, uint64_t size) {
    gultall_disk_request request = {sizeof request, 1, 0, revision, cursor, PTR(buffer), size};
    return gultall_disk_ioctl(handle, op, &request);
}

static inline int64_t storage_info(uint64_t handle, gultall_disk_info *info) {
    return storage_call(handle, GULTALL_DISK_INFO, 0, 0, info, sizeof *info);
}

static inline void storage_label(const uint8_t *bytes, uint64_t length) {
    while (length && (!bytes[length - 1] || bytes[length - 1] == ' ')) --length;
    for (uint64_t i = 0; i < length; ++i) {
        char c = bytes[i] >= 32 && bytes[i] < 127 ? bytes[i] : '?';
        put(&c, 1);
    }
}

static inline void storage_path(const uint8_t name[32]) {
    text("/dev/");
    storage_label(name, 32);
}

/* Counted namespace paths may contain spaces, non-ASCII and terminal
 * control bytes. Escape byte values without losing their identity. */
static inline void storage_counted_path(const uint8_t *bytes, uint64_t length) {
    const char *hex = "0123456789abcdef";
    for (uint64_t i = 0; i < length; ++i) {
        uint8_t byte = bytes[i];
        if (byte == '\\') {
            text("\\\\");
        } else if (byte >= 32 && byte < 127) {
            put(&byte, 1);
        } else {
            char escaped[] = {'\\', 'x', hex[byte >> 4], hex[byte & 15]};
            put(escaped, sizeof escaped);
        }
    }
}

static inline void storage_identity(const gultall_disk_info *info) {
    storage_path(info->name);
    text("  ");
    storage_label(info->model, sizeof info->model);
    if (info->serial[0]) {
        text("  serial=");
        storage_label(info->serial, sizeof info->serial);
    }
    text("  ");
    number(info->blocks);
    text(" blocks of ");
    number(info->logical_size);
    text(" bytes");
    if (info->logical_size && info->blocks <= UINT64_MAX / info->logical_size) {
        text(" (");
        number(info->blocks * info->logical_size);
        text(" bytes)");
    }
    if (info->flags & GULTALL_DISK_BUSY) text("  in use");
    text("\n");
}

static inline void storage_partition(const gultall_disk_info *info) {
    text("  ");
    storage_path(info->name);
    text("  LBA ");
    number(info->first);
    text("-");
    number(info->first + info->blocks - 1);
    if (info->mount[0]) {
        text("  mounted at ");
        storage_label(info->mount, sizeof info->mount);
    }
    text("\n");
}

static inline void storage_human_size(uint64_t bytes) {
    static const char *const units[] = {" B", " KiB", " MiB", " GiB", " TiB", " PiB", " EiB"};
    uint64_t scale = 1;
    unsigned unit = 0;
    while (bytes / scale >= 1024) {
        scale *= 1024;
        ++unit;
    }
    // Round only the remainder. Even at EiB scale the numerator fits in u64.
    uint64_t tenths = ((bytes % scale) * 10 + scale / 2) / scale;
    uint64_t whole = bytes / scale + tenths / 10;
    if (whole == 1024) {
        whole = 1;
        ++unit;
    }
    number(whole);
    if (tenths % 10) {
        text(".");
        number(tenths % 10);
    }
    text(units[unit]);
}

#endif
