// The worker syscall range stays private even to a block CONTROL holder.
#include "../commands/common.h"

static int append_through_two_opens(const char *path) {
    int64_t first = open_path(path, GULTALL_FS_APPEND, GULTALL_FS_WRITE);
    if (first < 0) return error("fat append", path, first);
    int64_t second = open_path(path, GULTALL_FS_APPEND, GULTALL_FS_WRITE);
    if (second < 0) {
        gultall_handle_close(first);
        return error("fat append", path, second);
    }
    const char bytes[] = "ABC";
    const int64_t handles[] = {first, second, first};
    int64_t result = 1;
    for (unsigned i = 0; i < 3; i++) {
        const gultall_fs_io_desc request = {
            sizeof request, 1, 0, (uint64_t)handles[i], PTR(&bytes[i]), 1, 0,
        };
        result = gultall_fs_write(PTR(&request));
        if (result != 1) break;
    }
    gultall_handle_close(second);
    gultall_handle_close(first);
    return result == 1 ? 0 : error("fat append", path, result < 0 ? result : -5);
}

static int reject_non_gpt_format(const char *path) {
    int64_t disk = open_path(path, 0, GULTALL_FS_METADATA | GULTALL_FS_CONTROL);
    if (disk < 0) return error("format reject", path, disk);
    gultall_disk_info info;
    const gultall_disk_request query = {
        .size = sizeof query, .version = 1, .buffer = PTR(&info), .length = sizeof info,
    };
    if (gultall_disk_ioctl(disk, GULTALL_DISK_INFO, &query) != 1 ||
        !info.index || (info.flags & GULTALL_DISK_GPT)) {
        gultall_handle_close(disk);
        return error("format reject", "expected non-GPT partition", -22);
    }
    const uint64_t ops[] = {
        GULTALL_DISK_FORMAT_EXT4, GULTALL_DISK_FORMAT_FAT32, GULTALL_DISK_FORMAT_EXFAT,
    };
    const gultall_disk_request request = {
        .size = sizeof request, .version = 1, .revision = info.revision,
    };
    for (unsigned i = 0; i < 3; i++) {
        int64_t result = gultall_disk_ioctl(disk, ops[i], &request);
        if (result != -95) {
            gultall_handle_close(disk);
            return error("format reject", path, result);
        }
    }
    gultall_disk_info after;
    const gultall_disk_request verify = {
        .size = sizeof verify, .version = 1, .buffer = PTR(&after), .length = sizeof after,
    };
    int64_t result = gultall_disk_ioctl(disk, GULTALL_DISK_INFO, &verify);
    gultall_handle_close(disk);
    if (result != 1 || after.revision != info.revision)
        return error("format reject", "disk revision changed", -5);
    text("Non-GPT format ioctls rejected with EOPNOTSUPP.\n");
    return finish(0);
}

static int verify_removed_handles(const char *partition, const char *file) {
    int64_t dev = open_path("/dev", GULTALL_FS_DIRECTORY, GULTALL_FS_ENUMERATE | GULTALL_FS_METADATA);
    if (dev < 0) return error("removed", "/dev", dev);
    int64_t disk = open_path(partition, 0, GULTALL_FS_METADATA | GULTALL_FS_CONTROL);
    if (disk < 0) {
        gultall_handle_close(dev);
        return error("removed", partition, disk);
    }
    int64_t opened = open_path(file, 0, GULTALL_FS_READ);
    if (opened < 0) {
        gultall_handle_close(disk);
        gultall_handle_close(dev);
        return error("removed", file, opened);
    }
    gultall_disk_info info;
    const gultall_disk_request query = {
        .size = sizeof query, .version = 1, .buffer = PTR(&info), .length = sizeof info,
    };
    char byte = 0;
    const gultall_fs_io_desc read_req = {
        sizeof read_req, 1, 0, (uint64_t)opened, PTR(&byte), 1, 0,
    };
    uint64_t generation = 0;
    gultall_fs_directory_watch_desc watch = {
        sizeof watch, 4, 0, (uint64_t)dev, PTR(&generation), 0,
    };
    if (gultall_disk_ioctl(disk, GULTALL_DISK_INFO, &query) != 1 ||
        gultall_fs_read(PTR(&read_req)) != 1 ||
        gultall_fs_stat(PTR(&watch)) != 0) {
        gultall_handle_close(opened);
        gultall_handle_close(disk);
        gultall_handle_close(dev);
        return error("removed", "initial handle check failed", -5);
    }
    text("REMOVAL READY\n");
    if (!flush()) {
        gultall_handle_close(opened);
        gultall_handle_close(disk);
        gultall_handle_close(dev);
        return 1;
    }
    int64_t info_result = 1;
    while (info_result == 1) {
        watch.since = generation;
        if (gultall_fs_stat(PTR(&watch)) != 0) break;
        info_result = gultall_disk_ioctl(disk, GULTALL_DISK_INFO, &query);
    }
    char mount_path[64];
    const gultall_disk_request query_mount = {
        .size = sizeof query_mount, .version = 1,
        .buffer = PTR(mount_path), .length = sizeof mount_path,
    };
    int64_t mount_result = gultall_disk_ioctl(disk, GULTALL_DISK_QUERY_MOUNT_PATH, &query_mount);
    int64_t label_result = gultall_disk_ioctl(disk, GULTALL_DISK_QUERY_LABEL, &query_mount);
    int64_t file_result = gultall_fs_read(PTR(&read_req));
    gultall_handle_close(opened);
    gultall_handle_close(disk);
    gultall_handle_close(dev);
    if (info_result != -19) return error("removed info", partition, info_result);
    if (mount_result != -19) return error("removed query mount", partition, mount_result);
    if (label_result != -19) return error("removed query label", partition, label_result);
    if (file_result != -5) return error("removed file", file, file_result);
    text("Removed handle ENODEV and retained file EIO verified.\n");
    return finish(0);
}

static int verify_stable_inode(const char *dir_path, const char *target_name) {
    uint64_t seen[4] = {0, 0, 0, 0};
    for (unsigned round = 0; round < 2; round++) {
        int64_t dir = open_path(dir_path, GULTALL_FS_DIRECTORY, GULTALL_FS_ENUMERATE);
        if (dir < 0) return error("stable-inode dir", dir_path, dir);
        uint64_t cursor = 0;
        char name[256];
        for (;;) {
            gultall_fs_entry entry;
            gultall_fs_enumerate_desc d = {
                sizeof d, 1, 0, (uint64_t)dir, cursor, PTR(name), sizeof name - 1, PTR(&entry),
            };
            int64_t res = gultall_fs_enumerate(PTR(&d));
            if (res < 0) {
                gultall_handle_close(dir);
                return error("stable-inode enum", dir_path, res);
            }
            if (res == 0) break;
            cursor = entry.next_cookie;
            name[entry.name_bytes] = 0;
            if (user_equal(name, target_name)) {
                seen[round] = entry.inode;
                break;
            }
        }
        gultall_handle_close(dir);
    }
    char full[512];
    uint64_t dlen = user_strlen(dir_path);
    uint64_t nlen = user_strlen(target_name);
    if (dlen + 1 + nlen + 1 > sizeof full) return error("stable-inode path", dir_path, -36);
    for (uint64_t i = 0; i < dlen; i++) full[i] = dir_path[i];
    full[dlen] = '/';
    for (uint64_t i = 0; i <= nlen; i++) full[dlen + 1 + i] = target_name[i];
    for (unsigned round = 0; round < 2; round++) {
        int64_t handle = open_path(full, GULTALL_FS_NOFOLLOW, GULTALL_FS_METADATA);
        if (handle < 0) return error("stable-inode open", full, handle);
        gultall_fs_metadata meta;
        gultall_fs_metadata_desc s = {sizeof s, 1, 0, (uint64_t)handle, PTR(&meta)};
        int64_t res = gultall_fs_stat(PTR(&s));
        gultall_handle_close(handle);
        if (res < 0) return error("stable-inode stat", full, res);
        seen[2 + round] = meta.inode;
    }
    if (seen[0] < 2 || seen[0] != seen[1] || seen[0] != seen[2] || seen[0] != seen[3])
        return error("stable-inode mismatch", full, -116);
    text("FAT stable inode identity verified across forget and lookup.\n");
    return finish(0);
}

static int verify_query_label(const char *partition, const char *expected) {
    int64_t disk = open_path(partition, 0, GULTALL_FS_METADATA);
    if (disk < 0) return error("query-label open", partition, disk);
    uint64_t want_len = user_strlen(expected);
    if (want_len > 1) {
        char tiny[1];
        const gultall_disk_request small = {
            .size = sizeof small, .version = 1, .buffer = PTR(tiny), .length = 1,
        };
        int64_t range_err = gultall_disk_ioctl(disk, GULTALL_DISK_QUERY_LABEL, &small);
        if (range_err != -34) {
            gultall_handle_close(disk);
            return error("query-label range", partition, range_err);
        }
    }
    char label[64];
    const gultall_disk_request req = {
        .size = sizeof req, .version = 1, .buffer = PTR(label), .length = sizeof label,
    };
    int64_t got = gultall_disk_ioctl(disk, GULTALL_DISK_QUERY_LABEL, &req);
    gultall_handle_close(disk);
    if (got < 0) return error("query-label", partition, got);
    if ((uint64_t)got != want_len) return error("query-label length", partition, -5);
    for (uint64_t i = 0; i < want_len; i++) {
        if (label[i] != expected[i]) return error("query-label mismatch", partition, -5);
    }
    text("Volume label query verified.\n");
    return finish(0);
}

static int verify_remove_expected(const char *path) {
    int64_t f = open_path(path, GULTALL_FS_CREATE, GULTALL_FS_WRITE | GULTALL_FS_METADATA);
    if (f < 0) return error("remove-expected create", path, f);
    const char orig[] = "original-fat-bytes";
    gultall_fs_io_desc w = {sizeof w, 1, 0, (uint64_t)f, PTR(orig), sizeof orig - 1, 0};
    if (gultall_fs_write(PTR(&w)) != (int64_t)(sizeof orig - 1)) {
        gultall_handle_close(f);
        return error("remove-expected write", path, -5);
    }
    gultall_fs_metadata meta;
    gultall_fs_metadata_desc s = {sizeof s, 1, 0, (uint64_t)f, PTR(&meta)};
    int64_t st = gultall_fs_stat(PTR(&s));
    if (st < 0) {
        gultall_handle_close(f);
        return error("remove-expected stat", path, st);
    }
    // Pin with a metadata-only witness and close the write handle.
    int64_t witness = open_path(path, GULTALL_FS_NOFOLLOW, GULTALL_FS_METADATA);
    gultall_handle_close(f);
    if (witness < 0) return error("remove-expected witness", path, witness);

    // Exercise File Manager's guarded drop into the sibling fixture directory.
    char target[256];
    size_t prefix = 0;
    for (size_t i = 0; path[i]; i++) if (path[i] == '/') prefix = i + 1;
    const char suffix[] = "dir2/guarded.txt";
    if (prefix + sizeof suffix > sizeof target) return error("probe path", path, -22);
    for (size_t i = 0; i < prefix; i++) target[i] = path[i];
    for (size_t i = 0; i < sizeof suffix; i++) target[prefix + i] = suffix[i];
    gultall_fs_rename_expected_desc move = {
        sizeof move, 2, GULTALL_FS_RENAME_MATCH_SOURCE | GULTALL_FS_RENAME_NO_REPLACE,
        PTR(path), user_strlen(path), PTR(target), user_strlen(target), meta.instance, meta.inode, 0, 0,
    };
    gultall_fs_rename_expected_desc back = move;
    back.old_path = move.new_path;
    back.old_path_bytes = move.new_path_bytes;
    back.new_path = move.old_path;
    back.new_path_bytes = move.old_path_bytes;
    gultall_fs_rename_expected_desc collision = move;
    collision.new_path = move.old_path;
    collision.new_path_bytes = move.old_path_bytes;
    if (gultall_fs_rename(PTR(&collision)) != -17 ||
        gultall_fs_rename(PTR(&move)) != 0 ||
        gultall_fs_rename(PTR(&back)) != 0) {
        gultall_handle_close(witness);
        return error("guarded rename", path, -5);
    }

    // Wrong inode and wrong instance must both return ESTALE (-116).
    gultall_fs_remove_expected_desc bad_ino = {
        sizeof bad_ino, 2, 0, PTR(path), user_strlen(path), meta.instance, meta.inode + 1,
    };
    if (gultall_fs_remove(PTR(&bad_ino)) != -116) {
        gultall_handle_close(witness);
        return error("remove-expected bad inode", path, -5);
    }
    gultall_fs_remove_expected_desc bad_inst = {
        sizeof bad_inst, 2, 0, PTR(path), user_strlen(path), meta.instance + 1, meta.inode,
    };
    if (gultall_fs_remove(PTR(&bad_inst)) != -116) {
        gultall_handle_close(witness);
        return error("remove-expected bad instance", path, -5);
    }

    // Replace the file while keeping the original witness handle open so the
    // original node remains pinned in the FAT worker.
    gultall_fs_path_desc plain_rm = {sizeof plain_rm, 1, 0, PTR(path), user_strlen(path)};
    int64_t rm = gultall_fs_remove(PTR(&plain_rm));
    if (rm < 0) {
        gultall_handle_close(witness);
        return error("remove-expected unlink orig", path, rm);
    }
    int64_t repl = open_path(path, GULTALL_FS_CREATE, GULTALL_FS_WRITE | GULTALL_FS_METADATA);
    if (repl < 0) {
        gultall_handle_close(witness);
        return error("remove-expected create repl", path, repl);
    }
    const char repl_bytes[] = "replacement-fat-bytes";
    gultall_fs_io_desc rw = {
        sizeof rw, 1, 0, (uint64_t)repl, PTR(repl_bytes), sizeof repl_bytes - 1, 0,
    };
    if (gultall_fs_write(PTR(&rw)) != (int64_t)(sizeof repl_bytes - 1)) {
        gultall_handle_close(repl);
        gultall_handle_close(witness);
        return error("remove-expected write repl", path, -5);
    }
    gultall_fs_metadata repl_meta;
    gultall_fs_metadata_desc rs = {sizeof rs, 1, 0, (uint64_t)repl, PTR(&repl_meta)};
    st = gultall_fs_stat(PTR(&rs));
    gultall_handle_close(repl);
    if (st < 0) {
        gultall_handle_close(witness);
        return error("remove-expected stat repl", path, st);
    }
    if (repl_meta.inode == meta.inode) {
        gultall_handle_close(witness);
        return error("remove-expected reused inode while pinned", path, -5);
    }

    // Stale conditional remove with original identity must fail with ESTALE
    // and leave the replacement intact (even after repl handle was closed).
    gultall_fs_remove_expected_desc stale_rm = {
        sizeof stale_rm, 2, 0, PTR(path), user_strlen(path), meta.instance, meta.inode,
    };
    if (gultall_fs_rename(PTR(&move)) != -116) {
        gultall_handle_close(witness);
        return error("guarded rename stale replacement", path, -5);
    }
    int64_t stale_res = gultall_fs_remove(PTR(&stale_rm));
    gultall_handle_close(witness);
    if (stale_res != -116) return error("remove-expected stale replacement", path, stale_res);

    // Verify replacement bytes survived.
    int64_t check = open_path(
        path, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW, GULTALL_FS_READ | GULTALL_FS_METADATA);
    if (check < 0) return error("remove-expected check open", path, check);
    char buf[32];
    gultall_fs_io_desc rd = {sizeof rd, 1, 0, (uint64_t)check, PTR(buf), sizeof buf, 0};
    int64_t got = gultall_fs_read(PTR(&rd));
    gultall_fs_metadata cur_meta;
    gultall_fs_metadata_desc cs = {sizeof cs, 1, 0, (uint64_t)check, PTR(&cur_meta)};
    st = gultall_fs_stat(PTR(&cs));
    int64_t cur_witness = open_path(path, GULTALL_FS_NOFOLLOW, GULTALL_FS_METADATA);
    gultall_handle_close(check);
    if (st < 0 || cur_witness < 0 || got != (int64_t)(sizeof repl_bytes - 1)) {
        if (cur_witness >= 0) gultall_handle_close(cur_witness);
        return error("remove-expected check bytes", path, -5);
    }
    for (uint64_t i = 0; i < sizeof repl_bytes - 1; i++) {
        if (buf[i] != repl_bytes[i]) {
            gultall_handle_close(cur_witness);
            return error("remove-expected content mismatch", path, -5);
        }
    }

    // Matching conditional remove with pinned metadata witness succeeds.
    gultall_fs_remove_expected_desc ok_rm = {
        sizeof ok_rm, 2, 0, PTR(path), user_strlen(path), cur_meta.instance, cur_meta.inode,
    };
    int64_t ok_res = gultall_fs_remove(PTR(&ok_rm));
    gultall_handle_close(cur_witness);
    if (ok_res != 0) return error("remove-expected matching remove", path, ok_res);
    if (open_path(path, GULTALL_FS_NOFOLLOW, GULTALL_FS_METADATA) != -2)
        return error("remove-expected still exists", path, -5);

    // Version 3 (handle-based) coverage on the same FAT volume:
    // 1. Empty-path version 3 returns EOPNOTSUPP (-95) and leaves file intact.
    // 2. Stale metadata witness after replacement returns ESTALE (-116) and preserves bytes.
    // 3. Matching metadata-only witness succeeds and unlinks.
    // 4. Matching version 3 with an idle FS_READ handle succeeds (no active
    //    worker FUSE_OPEN) and detaches the node so later fs_read returns ENOENT (-2).
    int64_t v3f = open_path(path, GULTALL_FS_CREATE, GULTALL_FS_WRITE | GULTALL_FS_METADATA);
    if (v3f < 0) return error("remove-v3 create", path, v3f);
    const char v3_orig[] = "v3-original-fat-bytes";
    gultall_fs_io_desc v3w = {
        sizeof v3w, 1, 0, (uint64_t)v3f, PTR(v3_orig), sizeof v3_orig - 1, 0,
    };
    if (gultall_fs_write(PTR(&v3w)) != (int64_t)(sizeof v3_orig - 1)) {
        gultall_handle_close(v3f);
        return error("remove-v3 write", path, -5);
    }
    int64_t v3_meta_pin = open_path(path, GULTALL_FS_NOFOLLOW, GULTALL_FS_METADATA);
    gultall_handle_close(v3f);
    if (v3_meta_pin < 0) return error("remove-v3 meta pin", path, v3_meta_pin);

    // Pathless version 3 on FAT returns EOPNOTSUPP (-95) and leaves file intact.
    gultall_fs_remove_handle_desc v3_pathless = {
        sizeof v3_pathless, 3, 0, 0, 0, (uint64_t)v3_meta_pin,
    };
    int64_t pathless_res = gultall_fs_remove(PTR(&v3_pathless));
    if (pathless_res != -95) {
        gultall_handle_close(v3_meta_pin);
        return error("remove-v3 pathless", path, pathless_res);
    }

    // Replace the file while v3_meta_pin pins the original node.
    if (gultall_fs_remove(PTR(&plain_rm)) != 0) {
        gultall_handle_close(v3_meta_pin);
        return error("remove-v3 unlink orig", path, -5);
    }
    int64_t v3_repl = open_path(path, GULTALL_FS_CREATE, GULTALL_FS_WRITE | GULTALL_FS_METADATA);
    if (v3_repl < 0) {
        gultall_handle_close(v3_meta_pin);
        return error("remove-v3 create repl", path, v3_repl);
    }
    const char v3_repl_bytes[] = "v3-replacement-fat";
    gultall_fs_io_desc v3rw = {
        sizeof v3rw, 1, 0, (uint64_t)v3_repl, PTR(v3_repl_bytes), sizeof v3_repl_bytes - 1, 0,
    };
    if (gultall_fs_write(PTR(&v3rw)) != (int64_t)(sizeof v3_repl_bytes - 1)) {
        gultall_handle_close(v3_repl);
        gultall_handle_close(v3_meta_pin);
        return error("remove-v3 write repl", path, -5);
    }
    gultall_handle_close(v3_repl);

    // Stale version 3 remove with original metadata pin must return ESTALE (-116).
    gultall_fs_remove_handle_desc v3_stale = {
        sizeof v3_stale, 3, 0, PTR(path), user_strlen(path), (uint64_t)v3_meta_pin,
    };
    int64_t v3_stale_res = gultall_fs_remove(PTR(&v3_stale));
    gultall_handle_close(v3_meta_pin);
    if (v3_stale_res != -116) return error("remove-v3 stale replacement", path, v3_stale_res);

    // Verify replacement bytes survived and acquire a fresh metadata-only pin.
    int64_t v3_check = open_path(
        path, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW, GULTALL_FS_READ);
    if (v3_check < 0) return error("remove-v3 check open", path, v3_check);
    char v3_buf[32];
    gultall_fs_io_desc v3rd = {
        sizeof v3rd, 1, 0, (uint64_t)v3_check, PTR(v3_buf), sizeof v3_buf, 0,
    };
    int64_t v3_got = gultall_fs_read(PTR(&v3rd));
    int64_t v3_cur_pin = open_path(path, GULTALL_FS_NOFOLLOW, GULTALL_FS_METADATA);
    gultall_handle_close(v3_check);
    if (v3_cur_pin < 0 || v3_got != (int64_t)(sizeof v3_repl_bytes - 1)) {
        if (v3_cur_pin >= 0) gultall_handle_close(v3_cur_pin);
        return error("remove-v3 check bytes", path, -5);
    }
    for (uint64_t i = 0; i < sizeof v3_repl_bytes - 1; i++) {
        if (v3_buf[i] != v3_repl_bytes[i]) {
            gultall_handle_close(v3_cur_pin);
            return error("remove-v3 content mismatch", path, -5);
        }
    }

    // Matching version 3 remove with metadata-only pin succeeds.
    gultall_fs_remove_handle_desc v3_ok = {
        sizeof v3_ok, 3, 0, PTR(path), user_strlen(path), (uint64_t)v3_cur_pin,
    };
    int64_t v3_ok_res = gultall_fs_remove(PTR(&v3_ok));
    gultall_handle_close(v3_cur_pin);
    if (v3_ok_res != 0) return error("remove-v3 matching remove", path, v3_ok_res);
    if (open_path(path, GULTALL_FS_NOFOLLOW, GULTALL_FS_METADATA) != -2)
        return error("remove-v3 still exists", path, -5);

    // Matching version 3 with an idle FS_READ handle (no active FUSE_OPEN in
    // worker) succeeds and detaches the node so later fs_read returns ENOENT.
    int64_t v3_rcreate = open_path(path, GULTALL_FS_CREATE, GULTALL_FS_WRITE);
    if (v3_rcreate < 0) return error("remove-v3 idle-read create", path, v3_rcreate);
    gultall_fs_io_desc v3_rw = {
        sizeof v3_rw, 1, 0, (uint64_t)v3_rcreate, PTR(v3_orig), sizeof v3_orig - 1, 0,
    };
    if (gultall_fs_write(PTR(&v3_rw)) != (int64_t)(sizeof v3_orig - 1)) {
        gultall_handle_close(v3_rcreate);
        return error("remove-v3 idle-read write", path, -5);
    }
    gultall_handle_close(v3_rcreate);
    int64_t v3_read = open_path(
        path, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW, GULTALL_FS_READ);
    if (v3_read < 0) return error("remove-v3 idle-read open", path, v3_read);
    gultall_fs_remove_handle_desc v3_self = {
        sizeof v3_self, 3, 0, PTR(path), user_strlen(path), (uint64_t)v3_read,
    };
    int64_t self_res = gultall_fs_remove(PTR(&v3_self));
    gultall_fs_io_desc v3_after_rd = {
        sizeof v3_after_rd, 1, 0, (uint64_t)v3_read, PTR(v3_buf), sizeof v3_buf, 0,
    };
    int64_t after_rd = gultall_fs_read(PTR(&v3_after_rd));
    gultall_handle_close(v3_read);
    if (self_res != 0) return error("remove-v3 idle-read unlink", path, self_res);
    if (after_rd != -2) return error("remove-v3 detached read", path, after_rd);
    if (open_path(path, GULTALL_FS_NOFOLLOW, GULTALL_FS_METADATA) != -2)
        return error("remove-v3 idle-read still exists", path, -5);

    // Batched (> 32 KiB) write, atomic append, and readback verification.
    enum { BATCH_FIRST = 70000, BATCH_APPEND = 1000, BATCH_TOTAL = BATCH_FIRST + BATCH_APPEND };
    int64_t batch_mem = gultall_allocate(0, 2 * 73728, 3);
    if (batch_mem < 0) return error("batch alloc", path, batch_mem);
    uint8_t *tx = (uint8_t *)(uintptr_t)batch_mem;
    uint8_t *rx = tx + 73728;
    for (size_t i = 0; i < BATCH_TOTAL; i++) tx[i] = (uint8_t)((i * 131u + 17u) & 0xffu);

    // Also verify fs_stat v4 directory watch on the parent directory during create/unlink.
    char dir_path[256];
    size_t slash = 0;
    for (size_t i = 0; path[i] && i + 1 < sizeof dir_path; i++) {
        dir_path[i] = path[i];
        if (path[i] == '/') slash = i;
    }
    dir_path[slash == 0 ? 1 : slash] = 0;
    int64_t wdir = open_path(dir_path, GULTALL_FS_DIRECTORY, GULTALL_FS_ENUMERATE);
    if (wdir < 0) {
        gultall_release((uintptr_t)batch_mem, 2 * 73728);
        return error("watch dir open", dir_path, wdir);
    }
    uint64_t gen1 = 0, gen2 = 0;
    gultall_fs_directory_watch_desc sample = {
        sizeof sample, 4, 0, (uint64_t)wdir, PTR(&gen1), 0,
    };
    int64_t wst = gultall_fs_stat(PTR(&sample));
    if (wst != 0 || gen1 == 0) {
        gultall_handle_close(wdir);
        gultall_release((uintptr_t)batch_mem, 2 * 73728);
        return error("watch sample", dir_path, wst != 0 ? wst : -5);
    }

    int64_t bf = open_path(path, GULTALL_FS_CREATE, GULTALL_FS_WRITE);
    if (bf < 0) {
        gultall_handle_close(wdir);
        gultall_release((uintptr_t)batch_mem, 2 * 73728);
        return error("batch create", path, bf);
    }
    size_t written = 0;
    while (written < BATCH_FIRST) {
        gultall_fs_io_desc bw = {
            sizeof bw, 1, 0, (uint64_t)bf, PTR(tx + written), BATCH_FIRST - written, written,
        };
        int64_t n = gultall_fs_write(PTR(&bw));
        if (n <= 0) {
            gultall_handle_close(bf);
            gultall_handle_close(wdir);
            gultall_release((uintptr_t)batch_mem, 2 * 73728);
            return error("batch write", path, n < 0 ? n : -5);
        }
        written += (size_t)n;
    }
    gultall_handle_close(bf);

    int64_t ba = open_path(path, GULTALL_FS_APPEND, GULTALL_FS_WRITE);
    if (ba < 0) {
        gultall_handle_close(wdir);
        gultall_release((uintptr_t)batch_mem, 2 * 73728);
        return error("batch append open", path, ba);
    }
    gultall_fs_io_desc baw = {
        sizeof baw, 1, 0, (uint64_t)ba, PTR(tx + BATCH_FIRST), BATCH_APPEND, 0,
    };
    int64_t an = gultall_fs_write(PTR(&baw));
    gultall_handle_close(ba);
    if (an != BATCH_APPEND) {
        gultall_handle_close(wdir);
        gultall_release((uintptr_t)batch_mem, 2 * 73728);
        return error("batch append write", path, an < 0 ? an : -5);
    }

    int64_t br = open_path(path, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW, GULTALL_FS_READ);
    if (br < 0) {
        gultall_handle_close(wdir);
        gultall_release((uintptr_t)batch_mem, 2 * 73728);
        return error("batch read open", path, br);
    }
    size_t got_total = 0;
    while (got_total < BATCH_TOTAL) {
        gultall_fs_io_desc brd = {
            sizeof brd, 1, 0, (uint64_t)br, PTR(rx + got_total), BATCH_TOTAL - got_total, got_total,
        };
        int64_t n = gultall_fs_read(PTR(&brd));
        if (n <= 0) {
            gultall_handle_close(br);
            gultall_handle_close(wdir);
            gultall_release((uintptr_t)batch_mem, 2 * 73728);
            return error("batch read", path, n < 0 ? n : -5);
        }
        got_total += (size_t)n;
    }
    gultall_handle_close(br);
    for (size_t i = 0; i < BATCH_TOTAL; i++) {
        if (rx[i] != tx[i]) {
            gultall_handle_close(wdir);
            gultall_release((uintptr_t)batch_mem, 2 * 73728);
            return error("batch content mismatch", path, -5);
        }
    }
    gultall_release((uintptr_t)batch_mem, 2 * 73728);
    if (gultall_fs_remove(PTR(&plain_rm)) != 0) {
        gultall_handle_close(wdir);
        return error("batch cleanup", path, -5);
    }

    // Create + unlink must have advanced the confined volume's watch generation.
    gultall_fs_directory_watch_desc wait = {
        sizeof wait, 4, 0, (uint64_t)wdir, PTR(&gen2), gen1,
    };
    wst = gultall_fs_stat(PTR(&wait));
    if (wst != 0 || gen2 == gen1) {
        gultall_handle_close(wdir);
        return error("watch advance", dir_path, wst != 0 ? wst : -5);
    }
    gultall_fs_directory_watch_desc cancel = {
        sizeof cancel, 4, GULTALL_FS_DIRECTORY_WATCH_CANCEL, (uint64_t)wdir, 0, 0,
    };
    wst = gultall_fs_stat(PTR(&cancel));
    if (wst != 0) {
        gultall_handle_close(wdir);
        return error("watch cancel", dir_path, wst);
    }
    gultall_fs_directory_watch_desc after_cancel = {
        sizeof after_cancel, 4, 0, (uint64_t)wdir, PTR(&gen2), gen2,
    };
    wst = gultall_fs_stat(PTR(&after_cancel));
    gultall_handle_close(wdir);
    if (wst != -125) return error("watch after cancel", dir_path, wst);

    text("FAT conditional remove and replacement protection verified.\n");
    return finish(0);
}

int payload_main(const gultall_startup *startup) {
    const char *const *args = (const char *const *)startup->argv;
    if (startup->argc == 4 && user_equal(args[1], "removed"))
        return verify_removed_handles(args[2], args[3]);
    if (startup->argc == 4 && user_equal(args[1], "stable-inode"))
        return verify_stable_inode(args[2], args[3]);
    if (startup->argc == 4 && user_equal(args[1], "label"))
        return verify_query_label(args[2], args[3]);
    if (startup->argc == 3) {
        if (user_equal(args[1], "append")) return append_through_two_opens(args[2]);
        if (user_equal(args[1], "format-reject")) return reject_non_gpt_format(args[2]);
        if (user_equal(args[1], "remove-expected")) return verify_remove_expected(args[2]);
        const gultall_fs_rename_desc rename = {
            sizeof rename, 1, GULTALL_FS_RENAME_SOURCE_DIRECTORY,
            PTR(args[1]), user_strlen(args[1]), PTR(args[2]), user_strlen(args[2]),
        };
        int64_t result = gultall_fs_rename(PTR(&rename));
        return result < 0 ? error("fat directory replacement", args[2], result) : 0;
    }
    if (startup->argc != 2) return 2;
    int64_t disk = open_path(args[1], 0, GULTALL_FS_METADATA | GULTALL_FS_CONTROL);
    if (disk < 0) return error("fat isolation", args[1], disk);
    uint64_t record[3];
    const gultall_disk_request request = {
        .size = sizeof request, .version = 1, .buffer = PTR(record), .length = sizeof record,
    };
    for (uint64_t op = GULTALL_VOLUME_RECEIVE; op <= GULTALL_VOLUME_FLUSH; op++) {
        if (gultall_disk_ioctl(0, op, &request) != -13 ||
            gultall_disk_ioctl(disk, op, &request) != -13)
            return error("fat isolation", "ordinary process has worker authority", -5);
    }
    gultall_handle_close(disk);
    text("Ordinary process denied all volume worker operations.\n");
    return 0;
}
