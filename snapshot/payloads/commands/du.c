#include "storage_ui.h"

typedef struct {
    uint64_t handle, cookie, bytes, path_bytes;
} directory_frame;

typedef struct {
    user_buffer slots;
    uint64_t used;
} inode_set;

static uint64_t slot_for(uint64_t *slots, uint64_t capacity, uint64_t inode) {
    uint64_t mixed = inode ^ (inode >> 33);
    mixed *= UINT64_C(0xff51afd7ed558ccd);
    mixed ^= mixed >> 33;
    uint64_t slot = mixed & (capacity - 1);
    while (slots[slot] && slots[slot] != inode) slot = (slot + 1) & (capacity - 1);
    return slot;
}

/* The walk stays on a single mount, so inode identity suffices. */
static int remember(inode_set *set, uint64_t inode) {
    uint64_t capacity = set->slots.capacity / sizeof(uint64_t);
    if (set->used >= capacity / 2) {
        user_buffer next = {0};
        if (set->slots.capacity > UINT64_MAX / 2 ||
            !user_grow(&next, capacity ? set->slots.capacity * 2 : 4096)) return -12;
        memset(next.data, 0, next.capacity);
        uint64_t *slots = (void *)next.data;
        uint64_t *old = (void *)set->slots.data;
        for (uint64_t i = 0; i < capacity; ++i)
            if (old[i]) slots[slot_for(slots, next.capacity / sizeof *slots, old[i])] = old[i];
        user_free(&set->slots);
        set->slots = next;
        capacity = next.capacity / sizeof *slots;
    }
    uint64_t *slots = (void *)set->slots.data;
    uint64_t slot = slot_for(slots, capacity, inode);
    if (slots[slot]) return 0;
    slots[slot] = inode;
    ++set->used;
    return 1;
}

static int64_t allocation(uint64_t handle, gultall_storage_info *info) {
    gultall_storage_desc d = {sizeof d, 1, 0, handle, PTR(info), 0, 0};
    return gultall_storage(PTR(&d));
}

static void report(uint64_t bytes, const user_buffer *path, bool boundary, bool human) {
    if (boundary) text("mount boundary");
    else if (human) storage_human_size(bytes);
    else number(bytes);
    text("\t");
    storage_counted_path(path->data, path->length);
    text("\n");
}

static int64_t add_bytes(uint64_t *total, uint64_t bytes) {
    if (bytes > UINT64_MAX - *total) return -75;
    *total += bytes;
    return 0;
}

static int measure(const char *operand, bool human) {
    user_buffer path = {0}, stack = {0};
    inode_set seen = {0};
    uint64_t mount = 0;
    uint64_t expected_inode = 0;
    int64_t result = 0, handle = -1;
    if (!user_append(&path, operand, user_strlen(operand) + 1)) {
        result = -12;
        goto done;
    }
    --path.length;

    for (;;) {
        gultall_fs_metadata meta;
        gultall_storage_info info;
        const char *name = (const void *)path.data;
        handle = open_path(name, GULTALL_FS_NOFOLLOW, GULTALL_FS_METADATA);
        if (handle == -21)
            handle = open_path(name, GULTALL_FS_DIRECTORY | GULTALL_FS_NOFOLLOW,
                               GULTALL_FS_METADATA | GULTALL_FS_ENUMERATE);
        result = handle;
        if (handle < 0) break;
        result = metadata(handle, &meta);
        if (result < 0) break;
        result = allocation(handle, &info);
        if (result < 0) break;
        if (!mount) mount = info.mount_id;
        if (mount != info.mount_id) {
            report(0, &path, true, human);
        } else {
            if (expected_inode && expected_inode != meta.inode) { result = -116; break; }
            if (info.allocated_bytes == UINT64_MAX) { result = -95; break; }
            result = remember(&seen, meta.inode);
            if (result < 0) break;
            uint64_t bytes = result ? info.allocated_bytes : 0;
            if (meta.kind == GULTALL_FS_DIRECTORY_KIND) {
                if (!result) { result = -5; break; }
                directory_frame frame = {handle, 0, bytes, path.length};
                if (!user_append(&stack, &frame, sizeof frame)) { result = -12; break; }
                handle = -1;
            } else if (!stack.length) {
                report(bytes, &path, false, human);
            } else {
                directory_frame *parent = (void *)(stack.data + stack.length - sizeof *parent);
                result = add_bytes(&parent->bytes, bytes);
                if (result < 0) break;
            }
        }
        if (handle >= 0) gultall_handle_close(handle);
        handle = -1;

        while (stack.length) {
            directory_frame *frame = (void *)(stack.data + stack.length - sizeof *frame);
            char child[256];
            gultall_fs_entry entry;
            gultall_fs_enumerate_desc d = {
                sizeof d, 1, 0, frame->handle, frame->cookie, PTR(child), sizeof child, PTR(&entry)
            };
            result = gultall_fs_enumerate(PTR(&d));
            if (result < 0) goto done;
            path.length = frame->path_bytes;
            path.data[path.length] = 0;
            if (result > 0) {
                frame->cookie = entry.next_cookie;
                if ((entry.name_bytes == 1 && child[0] == '.') ||
                    (entry.name_bytes == 2 && child[0] == '.' && child[1] == '.')) continue;
                if ((path.data[path.length - 1] != '/' && !user_append(&path, "/", 1)) ||
                    !user_append(&path, child, entry.name_bytes) ||
                    !user_append(&path, "", 1)) {
                    result = -12;
                    goto done;
                }
                --path.length;
                expected_inode = entry.inode;
                break;
            }
            report(frame->bytes, &path, false, human);
            uint64_t bytes = frame->bytes;
            gultall_handle_close(frame->handle);
            stack.length -= sizeof *frame;
            if (stack.length) {
                directory_frame *parent = (void *)(stack.data + stack.length - sizeof *parent);
                result = add_bytes(&parent->bytes, bytes);
                if (result < 0) goto done;
            }
        }
        if (!stack.length) break;
    }

done:
    if (handle >= 0) gultall_handle_close(handle);
    while (stack.length) {
        stack.length -= sizeof(directory_frame);
        directory_frame *frame = (void *)(stack.data + stack.length);
        gultall_handle_close(frame->handle);
    }
    user_free(&stack);
    user_free(&seen.slots);
    user_free(&path);
    return result < 0 ? error("du", operand, result) : 0;
}

int payload_main(const gultall_startup *startup) {
    (void)startup;
    const char *const *paths = (const void *)native_command_result.operands.data;
    uint64_t count = native_command_result.operands.length / sizeof *paths;
    int status = 0;
    bool human = command_get(&native_command_result, "human")->count != 0;
    if (!count) status = measure(".", human);
    for (uint64_t i = 0; i < count; ++i) status |= measure(paths[i], human);
    return finish(status);
}
