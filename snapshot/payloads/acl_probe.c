// Focused native ABI checks, running in an ordinary signed-in session.
#include "commands/common.h"

static unsigned char result[GULTALL_ACL_MAX_BYTES];

static int64_t create(const char *path, const unsigned char policy[4], uint64_t rights) {
    gultall_fs_open_acl_desc d = {
        {sizeof d, 3, GULTALL_FS_CREATE, PTR(path), user_strlen(path), rights},
        0, PTR(policy), 4,
    };
    return gultall_fs_open_acl(&d);
}

static int64_t acl(const char *path, uint64_t operation, uint64_t flags,
                   void *buffer, uint64_t bytes) {
    gultall_fs_acl_desc d = {sizeof d, 1, flags, operation, PTR(path), user_strlen(path),
                          PTR(buffer), bytes};
    return gultall_fs_acl(&d);
}

static int fail(unsigned stage) {
    text("M33 ACL probe failed at ");
    number(stage);
    text("\n");
    return finish(1);
}

static bool filled(const void *buffer, unsigned size, unsigned char marker) {
    const unsigned char *bytes = buffer;
    for (unsigned i = 0; i < size; i++)
        if (bytes[i] != marker) return false;
    return true;
}

static void fill(void *buffer, unsigned size, unsigned char marker) {
    /* This freestanding payload links without libc. */
    volatile unsigned char *bytes = buffer;
    for (unsigned i = 0; i < size; i++) bytes[i] = marker;
}

static bool storage_modes(uint64_t handle, int64_t expected) {
    gultall_storage_info record;
    char mount_path[32];
    for (unsigned flags = 0; flags <= GULTALL_STORAGE_MOUNT; flags++) {
        fill(&record, sizeof record, 0xa5);
        fill(mount_path, sizeof mount_path, 0xa5);
        gultall_storage_desc d = {sizeof d, 1, flags, handle, PTR(&record),
                                flags ? PTR(mount_path) : 0, flags ? sizeof mount_path : 0};
        if (gultall_storage(PTR(&d)) != expected) return false;
        if (expected) {
            if (!filled(&record, sizeof record, 0xa5) ||
                !filled(mount_path, sizeof mount_path, 0xa5)) return false;
        } else if (record.backend != GULTALL_STORAGE_EXT4 ||
                   (flags && (!record.path_bytes || mount_path[0] != '/'))) {
            return false;
        }
    }
    return true;
}

static int storage_child(const gultall_startup *startup) {
    unsigned char ready;
    gultall_message_desc message = {sizeof message, 1, 0, gultall_grant(startup, 1), PTR(&ready), 1};
    if (startup->grant_count != 2 || gultall_message_receive(PTR(&message)) != 1)
        return 1;
    return storage_modes(gultall_grant(startup, 0), -13) ? 0 : 2;
}

static bool storage_revocation(const char *file) {
    static const char path[] = "/tests/acl_probe";
    unsigned char policy[4] = {8, 0, 0, 0};
    int64_t handle = create(file, policy, GULTALL_FS_METADATA);
    if (handle < 0 || !storage_modes(handle, 0)) return false;

    gultall_endpoint_desc endpoint = {sizeof endpoint, 1, 0, 1, 1};
    int64_t gate = gultall_endpoint_create(PTR(&endpoint));
    if (gate < 0) return false;
    const gultall_arg args[] = {{PTR(path), sizeof path - 1}, {PTR("1"), 1}};
    const gultall_attachment grants[] = {{handle, GULTALL_FS_METADATA}, {gate, 2}};
    gultall_spawn_environment_desc spawn = {sizeof spawn, 2, 0, PTR(path), sizeof path - 1,
                              PTR(args), 2, PTR(grants), 2, 0, 0};
    int64_t child = gultall_process_spawn(PTR(&spawn));
    if (child < 0) return false;

    /* Spawn has already installed the child's grant. Release its query only
     * after the ACL edit returns, so both handles predate the revocation. */
    policy[0] = 0;
    bool revoked = acl(file, GULTALL_ACL_SET_ACCESS, 0, policy, sizeof policy) == 0;
    bool denied = storage_modes(handle, -13);
    unsigned char release = 0;
    gultall_message_desc message = {sizeof message, 1, 0, gate, PTR(&release), 1};
    if (gultall_message_send(PTR(&message)) != 1) {
        gultall_endpoint_shutdown(gate);
        return false;
    }
    gultall_wait_result result;
    gultall_wait_desc wait = {sizeof wait, 1, 0, PTR(&child), 1, 0, PTR(&result), 0};
    bool child_denied = gultall_process_wait(PTR(&wait)) == 0 &&
                        result.kind == GULTALL_PROCESS_EXITED && result.status == 0;

    policy[0] = 8;
    bool restored = acl(file, GULTALL_ACL_SET_ACCESS, 0, policy, sizeof policy) == 0 &&
                    storage_modes(handle, 0);
    gultall_handle_close(child);
    gultall_handle_close(gate);
    gultall_handle_close(handle);
    return revoked && denied && child_denied && restored;
}

static bool acl_errors(const char *file, const char *missing) {
    gultall_fs_acl_desc d = {sizeof d, 1, 0, GULTALL_ACL_INSPECT, PTR(file), user_strlen(file),
                          PTR(result), sizeof result};
    d.size--;
    if (gultall_fs_acl(&d) != -22) return false;
    d.size = sizeof d;
    d.version++;
    if (gultall_fs_acl(&d) != -95) return false;
    d.version = 1;
    d.flags = 8;
    if (gultall_fs_acl(&d) != -95) return false;
    d.flags = 0;
    d.path_bytes = UINT64_MAX;
    if (gultall_fs_acl(&d) != -75) return false;
    d.path_bytes = user_strlen(file);
    d.bytes = UINT64_MAX;
    if (gultall_fs_acl(&d) != -75) return false;
    d.bytes = sizeof result;
    d.path = PTR(missing);
    d.path_bytes = user_strlen(missing);
    if (gultall_fs_acl(&d) != -2) return false;

    unsigned char policy[4] = {3, 0, 0, 0};
    if (acl(file, GULTALL_ACL_SET_DEFAULT_FILE, 0, policy, sizeof policy) != -20 ||
        acl(file, GULTALL_ACL_SET_DEFAULT_DIRECTORY, 0, policy, sizeof policy) != -20)
        return false;
    const char *not_directory = "/data/shared/acl-probe/file/child";
    return acl(not_directory, GULTALL_ACL_INSPECT, 0, result, sizeof result) == -20;
}

static bool timestamp_abi(const char *path) {
    unsigned char policy[4] = {15, 0, 0, 0};
    int64_t handle = create(path, policy, GULTALL_FS_METADATA);
    if (handle < 0) return false;
    gultall_fs_metadata legacy;
    gultall_fs_metadata_v2 advisory;
    gultall_fs_metadata_v3 times;
    gultall_fs_metadata_desc d = {sizeof d, 1, 0, handle, PTR(&legacy)};
    bool ok = gultall_fs_stat(PTR(&d)) == 0;
    d.version = 2;
    d.output = PTR(&advisory);
    ok = ok && gultall_fs_stat(PTR(&d)) == 0;
    d.version = 3;
    d.output = PTR(&times);
    ok = ok && gultall_fs_stat(PTR(&d)) == 0 &&
         times.base.base.inode == legacy.inode &&
         times.base.base.instance == legacy.instance &&
         times.base.flags == advisory.flags &&
         times.created > 0 && times.accessed == times.created &&
         times.modified == times.created;
    d.output = 0;
    ok = ok && gultall_fs_stat(PTR(&d)) == -14;
    d.version = 4;
    ok = ok && gultall_fs_stat(PTR(&d)) == -95;
    gultall_handle_close(handle);
    return ok;
}

static void sleep_ns(uint64_t ns) {
    gultall_wait_result result = {0};
    gultall_wait_desc wait = {
        sizeof wait, 1, GULTALL_WAIT_FINITE_DEADLINE, 0, 0,
        gultall_monotonic_time() + ns, PTR(&result), 0,
    };
    gultall_process_wait(PTR(&wait));
}

static bool ramfs_append_and_write_mtime(void) {
    const char *path = "/tmp/m39a-ramfs-mtime";
    path_call(34, path, 0);
    int64_t h = open_path(path, GULTALL_FS_CREATE | GULTALL_FS_APPEND,
                          GULTALL_FS_WRITE | GULTALL_FS_METADATA);
    if (h < 0) return false;
    gultall_fs_metadata_v3 t0, t1, t2;
    gultall_fs_metadata_desc stat = {sizeof stat, 3, 0, h, PTR(&t0)};
    bool ok = gultall_fs_stat(PTR(&stat)) == 0 && t0.created > 0 && t0.modified == t0.created;
    sleep_ns(2000000000ULL);
    unsigned char a[4] = {'a', 'p', 'p', '\n'};
    ok = ok && io(30, h, a, sizeof a, 0) == (int64_t)sizeof a;
    stat.output = PTR(&t1);
    ok = ok && gultall_fs_stat(PTR(&stat)) == 0 &&
         t1.base.base.bytes == sizeof a &&
         t1.created == t0.created &&
         t1.modified > t0.modified;
    gultall_handle_close(h);
    int64_t w = open_path(path, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW,
                          GULTALL_FS_WRITE | GULTALL_FS_METADATA);
    if (w < 0) return false;
    sleep_ns(2000000000ULL);
    unsigned char b[2] = {'x', 'y'};
    ok = ok && io(30, w, b, sizeof b, 0) == (int64_t)sizeof b;
    stat.handle = w;
    stat.output = PTR(&t2);
    ok = ok && gultall_fs_stat(PTR(&stat)) == 0 &&
         t2.created == t0.created &&
         t2.modified > t1.modified;
    gultall_handle_close(w);
    path_call(34, path, 0);
    return ok;
}

static bool read_single_byte(const char *path, unsigned char *out) {
    int64_t h = open_path(path, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW, GULTALL_FS_READ);
    if (h < 0) return false;
    bool ok = io(29, h, out, 1, 0) == 1;
    gultall_handle_close(h);
    return ok;
}

static bool conditional_remove_abi(const char *path) {
    path_call(34, path, 0);
    int64_t h = open_path(path, GULTALL_FS_CREATE,
                          GULTALL_FS_READ | GULTALL_FS_WRITE | GULTALL_FS_METADATA);
    if (h < 0) return false;
    unsigned char marker = 'A';
    gultall_fs_metadata meta;
    gultall_fs_metadata_desc stat = {sizeof stat, 1, 0, h, PTR(&meta)};
    bool ok = io(30, h, &marker, 1, 0) == 1 && gultall_fs_stat(PTR(&stat)) == 0;
    gultall_fs_remove_expected_desc rm = {
        sizeof rm, 2, 0, PTR(path), user_strlen(path), meta.instance, meta.inode ^ 1,
    };
    ok = ok && gultall_fs_remove(PTR(&rm)) == -116;
    rm.expected_instance = meta.instance ^ 1;
    rm.expected_inode = meta.inode;
    ok = ok && gultall_fs_remove(PTR(&rm)) == -116;
    rm.expected_instance = meta.instance;
    rm.size = 40;
    ok = ok && gultall_fs_remove(PTR(&rm)) == -22;
    rm.size = sizeof rm;
    rm.version = 4;
    ok = ok && gultall_fs_remove(PTR(&rm)) == -95;
    rm.version = 2;
    rm.flags = 2;
    ok = ok && gultall_fs_remove(PTR(&rm)) == -95;
    rm.flags = 0;

    /* Keep h open across unlink + replacement so ext4 cannot reuse meta.inode. */
    ok = ok && path_call(34, path, 0) == 0;
    int64_t h2 = open_path(path, GULTALL_FS_CREATE,
                           GULTALL_FS_READ | GULTALL_FS_WRITE | GULTALL_FS_METADATA);
    if (h2 < 0) {
        gultall_handle_close(h);
        return false;
    }
    unsigned char repl = 'B';
    gultall_fs_metadata meta2;
    stat.handle = h2;
    stat.output = PTR(&meta2);
    ok = ok && io(30, h2, &repl, 1, 0) == 1 && gultall_fs_stat(PTR(&stat)) == 0 &&
         meta2.inode != meta.inode;
    ok = ok && gultall_fs_remove(PTR(&rm)) == -116;
    unsigned char observed = 0;
    ok = ok && read_single_byte(path, &observed) && observed == 'B';
    gultall_handle_close(h);

    rm.expected_instance = meta2.instance;
    rm.expected_inode = meta2.inode;
    ok = ok && gultall_fs_remove(PTR(&rm)) == 0;
    ok = ok && gultall_fs_remove(PTR(&rm)) == -2;
    gultall_handle_close(h2);

    /* Version 3 handle-pinned removal: malformed descriptors and replacement safety. */
    gultall_endpoint_desc ep_desc = {sizeof ep_desc, 1, 0, 1, 1};
    int64_t ep = gultall_endpoint_create(PTR(&ep_desc));
    if (ep < 0) return false;
    h = open_path(path, GULTALL_FS_CREATE,
                  GULTALL_FS_READ | GULTALL_FS_WRITE | GULTALL_FS_METADATA);
    if (h < 0) {
        gultall_handle_close(ep);
        return false;
    }
    unsigned char mc = 'C';
    ok = ok && io(30, h, &mc, 1, 0) == 1;
    gultall_fs_remove_handle_desc rm3 = {
        sizeof rm3, 3, 0, PTR(path), user_strlen(path), (uint64_t)h,
    };
    rm3.size = 40;
    ok = ok && gultall_fs_remove(PTR(&rm3)) == -22;
    rm3.size = 56;
    ok = ok && gultall_fs_remove(PTR(&rm3)) == -22;
    rm3.size = sizeof rm3;
    rm3.version = 4;
    ok = ok && gultall_fs_remove(PTR(&rm3)) == -95;
    rm3.version = 3;
    rm3.flags = 2;
    ok = ok && gultall_fs_remove(PTR(&rm3)) == -95;
    rm3.flags = 0;
    rm3.handle = 999999;
    ok = ok && gultall_fs_remove(PTR(&rm3)) == -9;
    rm3.handle = (uint64_t)ep;
    ok = ok && gultall_fs_remove(PTR(&rm3)) == -9;
    gultall_handle_close(ep);

    /* Replace path while h stays open; v3 with h returns ESTALE and leaves 'D' intact. */
    ok = ok && path_call(34, path, 0) == 0;
    h2 = open_path(path, GULTALL_FS_CREATE,
                   GULTALL_FS_READ | GULTALL_FS_WRITE | GULTALL_FS_METADATA);
    if (h2 < 0) {
        gultall_handle_close(h);
        return false;
    }
    unsigned char md = 'D';
    ok = ok && io(30, h2, &md, 1, 0) == 1;
    rm3.handle = (uint64_t)h;
    ok = ok && gultall_fs_remove(PTR(&rm3)) == -116;
    ok = ok && read_single_byte(path, &observed) && observed == 'D';
    gultall_handle_close(h);
    rm3.handle = (uint64_t)h2;
    ok = ok && gultall_fs_remove(PTR(&rm3)) == 0;
    ok = ok && open_path(path, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW, GULTALL_FS_READ) == -2;
    gultall_handle_close(h2);

    /* R39A-07: on ext4, handle-pinned v3 removal succeeds even when fs_stat fails (EACCES). */
    if (path[1] == 'd') {
        unsigned char write_meta[4] = {10, 0, 0, 0};
        unsigned char write_only[4] = {2, 0, 0, 0};
        h = create(path, write_meta, GULTALL_FS_WRITE | GULTALL_FS_METADATA);
        if (h < 0) return false;
        ok = ok && acl(path, GULTALL_ACL_SET_ACCESS, 0, write_only, sizeof write_only) == 0;
        stat.handle = h;
        stat.output = PTR(&meta);
        ok = ok && gultall_fs_stat(PTR(&stat)) == -13;
        rm3.handle = (uint64_t)h;
        ok = ok && gultall_fs_remove(PTR(&rm3)) == 0;
        ok = ok && open_path(path, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW, GULTALL_FS_READ) == -2;
        gultall_handle_close(h);
    }
    return ok;
}

static bool conditional_rename_abi(bool require_foreign) {
    const char *src = "/data/shared/acl-probe/ren-src";
    const char *dst = "/data/shared/acl-probe/ren-dst";
    const char *fresh = "/data/shared/acl-probe/ren-fresh";
    path_call(34, src, 0);
    path_call(34, dst, 0);
    path_call(34, fresh, 0);

    unsigned char restricted[4] = {11, 0, 0, 0};
    unsigned char broader[4] = {11, 1, 0, 0};
    unsigned char tighter[4] = {9, 0, 0, 0};
    unsigned char tagged[24] = {
        11, 0, 1, 0,
        0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88,
        0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff, 0x01,
        1, 0, 0, 0,
    };

    /* NO_REPLACE | MATCH_SOURCE succeeds on absent destination and returns EEXIST when present. */
    int64_t sh = create(src, restricted, GULTALL_FS_WRITE | GULTALL_FS_METADATA);
    if (sh < 0) return false;
    gultall_fs_metadata smeta, dmeta, rmeta;
    gultall_fs_metadata_desc stat = {sizeof stat, 1, 0, sh, PTR(&smeta)};
    unsigned char b1 = '1';
    bool ok = io(30, sh, &b1, 1, 0) == 1 && gultall_fs_stat(PTR(&stat)) == 0;
    gultall_fs_rename_expected_desc r2 = {
        sizeof r2, 2, GULTALL_FS_RENAME_NO_REPLACE | GULTALL_FS_RENAME_MATCH_SOURCE,
        PTR(src), user_strlen(src), PTR(dst), user_strlen(dst),
        smeta.instance, smeta.inode, 0, 0,
    };
    ok = ok && gultall_fs_rename(PTR(&r2)) == 0;
    gultall_handle_close(sh);
    unsigned char got = 0;
    ok = ok && read_single_byte(dst, &got) && got == '1';

    /* Malformed v1/v2 descriptors. */
    gultall_fs_rename_desc r1 = {
        sizeof r1, 1, GULTALL_FS_RENAME_MATCH_SOURCE,
        PTR(src), user_strlen(src), PTR(dst), user_strlen(dst),
    };
    ok = ok && gultall_fs_rename(PTR(&r1)) == -22;
    r1.flags = GULTALL_FS_RENAME_MATCH_DEST;
    ok = ok && gultall_fs_rename(PTR(&r1)) == -22;
    r1.flags = GULTALL_FS_RENAME_PRESERVE_DEST_ACL;
    ok = ok && gultall_fs_rename(PTR(&r1)) == -22;
    r1.flags = 32;
    ok = ok && gultall_fs_rename(PTR(&r1)) == -95;

    r2.size = 72;
    ok = ok && gultall_fs_rename(PTR(&r2)) == -22;
    r2.size = sizeof r2;
    r2.version = 3;
    ok = ok && gultall_fs_rename(PTR(&r2)) == -95;
    r2.version = 2;
    r2.flags = GULTALL_FS_RENAME_NO_REPLACE | GULTALL_FS_RENAME_MATCH_DEST;
    ok = ok && gultall_fs_rename(PTR(&r2)) == -22;
    r2.flags = GULTALL_FS_RENAME_NO_REPLACE | GULTALL_FS_RENAME_PRESERVE_DEST_ACL;
    ok = ok && gultall_fs_rename(PTR(&r2)) == -22;
    r2.flags = 0;
    r2.expected_source_inode = 1;
    ok = ok && gultall_fs_rename(PTR(&r2)) == -22;
    r2.expected_source_inode = 0;
    r2.expected_dest_inode = 1;
    ok = ok && gultall_fs_rename(PTR(&r2)) == -22;
    r2.expected_dest_inode = 0;

    /* NO_REPLACE | MATCH_SOURCE returns EEXIST when destination exists, then pinned remove cleans up. */
    sh = create(src, restricted, GULTALL_FS_WRITE | GULTALL_FS_METADATA);
    if (sh < 0) return false;
    stat.handle = sh;
    stat.output = PTR(&smeta);
    unsigned char b2 = '2';
    ok = ok && io(30, sh, &b2, 1, 0) == 1 && gultall_fs_stat(PTR(&stat)) == 0;
    r2.flags = GULTALL_FS_RENAME_NO_REPLACE | GULTALL_FS_RENAME_MATCH_SOURCE;
    r2.expected_source_instance = smeta.instance;
    r2.expected_source_inode = smeta.inode;
    r2.expected_dest_instance = 0;
    r2.expected_dest_inode = 0;
    ok = ok && gultall_fs_rename(PTR(&r2)) == -17;
    ok = ok && read_single_byte(dst, &got) && got == '1';

    /* Private staging + PRESERVE_DEST_ACL preserves destination's differing tagged ACL atomically. */
    ok = ok && acl(dst, GULTALL_ACL_SET_ACCESS, GULTALL_ACL_NOFOLLOW,
                   tagged, sizeof tagged) == 0;
    ok = ok && acl(src, GULTALL_ACL_INSPECT, GULTALL_ACL_NOFOLLOW, result, sizeof result) == 24 &&
         result[20] == 11 && result[21] == 0 && result[22] == 0 && result[23] == 0;
    int64_t dh = open_path(dst, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW,
                           GULTALL_FS_READ | GULTALL_FS_METADATA);
    if (dh < 0) {
        gultall_handle_close(sh);
        return false;
    }
    stat.handle = dh;
    stat.output = PTR(&dmeta);
    ok = ok && gultall_fs_stat(PTR(&stat)) == 0;
    r2.flags = GULTALL_FS_RENAME_MATCH_SOURCE | GULTALL_FS_RENAME_MATCH_DEST |
               GULTALL_FS_RENAME_PRESERVE_DEST_ACL;
    r2.expected_source_instance = smeta.instance;
    r2.expected_source_inode = smeta.inode;
    r2.expected_dest_instance = dmeta.instance;
    r2.expected_dest_inode = dmeta.inode;
    ok = ok && gultall_fs_rename(PTR(&r2)) == 0;
    gultall_handle_close(sh);
    gultall_handle_close(dh);
    ok = ok && read_single_byte(dst, &got) && got == '2';
    ok = ok && acl(dst, GULTALL_ACL_INSPECT, GULTALL_ACL_NOFOLLOW, result, sizeof result) == 44 &&
         result[20] == 11 && result[21] == 0 && result[22] == 1 && result[23] == 0 &&
         result[24] == 0x11 && result[40] == 1 && result[41] == 0;

    /* Concurrent ACL tightening on dst between open and commit is preserved atomically. */
    dh = open_path(dst, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW,
                   GULTALL_FS_READ | GULTALL_FS_METADATA);
    if (dh < 0) return false;
    stat.handle = dh;
    stat.output = PTR(&dmeta);
    ok = ok && gultall_fs_stat(PTR(&stat)) == 0;
    sh = create(src, restricted, GULTALL_FS_WRITE | GULTALL_FS_METADATA);
    if (sh < 0) {
        gultall_handle_close(dh);
        return false;
    }
    stat.handle = sh;
    stat.output = PTR(&smeta);
    unsigned char b3 = '3';
    ok = ok && io(30, sh, &b3, 1, 0) == 1 && gultall_fs_stat(PTR(&stat)) == 0;
    ok = ok && acl(dst, GULTALL_ACL_SET_ACCESS, GULTALL_ACL_NOFOLLOW,
                   tighter, sizeof tighter) == 0;
    r2.expected_source_instance = smeta.instance;
    r2.expected_source_inode = smeta.inode;
    r2.expected_dest_instance = dmeta.instance;
    r2.expected_dest_inode = dmeta.inode;
    ok = ok && gultall_fs_rename(PTR(&r2)) == 0;
    gultall_handle_close(sh);
    gultall_handle_close(dh);
    ok = ok && read_single_byte(dst, &got) && got == '3';
    ok = ok && acl(dst, GULTALL_ACL_INSPECT, GULTALL_ACL_NOFOLLOW, result, sizeof result) == 24 &&
         result[20] == 9 && result[21] == 0;

    /* Concurrent destination replacement with broader ACL keeps staging private and returns ESTALE. */
    ok = ok && acl(dst, GULTALL_ACL_SET_ACCESS, GULTALL_ACL_NOFOLLOW,
                   restricted, sizeof restricted) == 0;
    dh = open_path(dst, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW,
                   GULTALL_FS_READ | GULTALL_FS_METADATA);
    if (dh < 0) return false;
    stat.handle = dh;
    stat.output = PTR(&dmeta);
    ok = ok && gultall_fs_stat(PTR(&stat)) == 0;
    sh = create(src, restricted, GULTALL_FS_WRITE | GULTALL_FS_METADATA);
    if (sh < 0) {
        gultall_handle_close(dh);
        return false;
    }
    stat.handle = sh;
    stat.output = PTR(&smeta);
    unsigned char b4 = '4';
    ok = ok && io(30, sh, &b4, 1, 0) == 1 && gultall_fs_stat(PTR(&stat)) == 0;
    ok = ok && path_call(34, dst, 0) == 0;
    int64_t nh = create(dst, broader, GULTALL_FS_WRITE);
    if (nh < 0) {
        gultall_handle_close(sh);
        gultall_handle_close(dh);
        path_call(34, src, 0);
        return false;
    }
    unsigned char b5 = '5';
    ok = ok && io(30, nh, &b5, 1, 0) == 1;
    gultall_handle_close(nh);
    ok = ok && acl(src, GULTALL_ACL_INSPECT, GULTALL_ACL_NOFOLLOW, result, sizeof result) == 24 &&
         result[20] == 11 && result[21] == 0;
    r2.expected_source_instance = smeta.instance;
    r2.expected_source_inode = smeta.inode;
    r2.expected_dest_instance = dmeta.instance;
    r2.expected_dest_inode = dmeta.inode;
    ok = ok && gultall_fs_rename(PTR(&r2)) == -116;
    ok = ok && read_single_byte(dst, &got) && got == '5';
    ok = ok && acl(dst, GULTALL_ACL_INSPECT, GULTALL_ACL_NOFOLLOW, result, sizeof result) == 24 &&
         result[20] == 11 && result[21] == 1;
    gultall_fs_remove_expected_desc rm = {
        sizeof rm, 2, 0, PTR(src), user_strlen(src), smeta.instance, smeta.inode,
    };
    ok = ok && gultall_fs_remove(PTR(&rm)) == 0;
    gultall_handle_close(sh);
    gultall_handle_close(dh);

    /* R39A-05: staging-entry replacement blocks both publication and rollback cleanup. */
    dh = open_path(dst, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW,
                   GULTALL_FS_READ | GULTALL_FS_METADATA);
    if (dh < 0) return false;
    stat.handle = dh;
    stat.output = PTR(&dmeta);
    ok = ok && gultall_fs_stat(PTR(&stat)) == 0;
    sh = create(src, restricted, GULTALL_FS_WRITE | GULTALL_FS_METADATA);
    if (sh < 0) {
        gultall_handle_close(dh);
        return false;
    }
    stat.handle = sh;
    stat.output = PTR(&smeta);
    unsigned char b6 = '6';
    ok = ok && io(30, sh, &b6, 1, 0) == 1 && gultall_fs_stat(PTR(&stat)) == 0;
    /* Replace staging pathname with an independent file carrying identical policy and different bytes. */
    ok = ok && path_call(34, src, 0) == 0;
    int64_t rh = create(src, restricted, GULTALL_FS_WRITE | GULTALL_FS_METADATA);
    if (rh < 0) {
        gultall_handle_close(sh);
        gultall_handle_close(dh);
        return false;
    }
    stat.handle = rh;
    stat.output = PTR(&rmeta);
    unsigned char bx = 'X';
    ok = ok && io(30, rh, &bx, 1, 0) == 1 && gultall_fs_stat(PTR(&stat)) == 0 &&
         rmeta.inode != smeta.inode;
    /* Conditional publication targeting smeta must fail ESTALE and never publish 'X'. */
    r2.flags = GULTALL_FS_RENAME_MATCH_SOURCE | GULTALL_FS_RENAME_MATCH_DEST |
               GULTALL_FS_RENAME_PRESERVE_DEST_ACL;
    r2.expected_source_instance = smeta.instance;
    r2.expected_source_inode = smeta.inode;
    r2.expected_dest_instance = dmeta.instance;
    r2.expected_dest_inode = dmeta.inode;
    ok = ok && gultall_fs_rename(PTR(&r2)) == -116;
    ok = ok && read_single_byte(dst, &got) && got == '5';
    /* Exclusive creation targeting smeta must also reject the replacement with ESTALE. */
    r2.flags = GULTALL_FS_RENAME_NO_REPLACE | GULTALL_FS_RENAME_MATCH_SOURCE;
    r2.new_path = PTR(fresh);
    r2.new_path_bytes = user_strlen(fresh);
    r2.expected_dest_instance = 0;
    r2.expected_dest_inode = 0;
    ok = ok && gultall_fs_rename(PTR(&r2)) == -116;
    ok = ok && open_path(fresh, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW, GULTALL_FS_READ) == -2;
    /* Pinned rollback cleanup targeting smeta must return ESTALE and leave replacement 'X' intact. */
    rm.expected_instance = smeta.instance;
    rm.expected_inode = smeta.inode;
    ok = ok && gultall_fs_remove(PTR(&rm)) == -116;
    ok = ok && read_single_byte(src, &got) && got == 'X';
    gultall_handle_close(sh);
    gultall_handle_close(dh);

    /* R39A-06: missing source with MATCH_SOURCE yields ENOENT (-2), not ESTALE. */
    const char *missing = "/data/shared/acl-probe/ren-missing";
    path_call(34, missing, 0);
    r2.flags = GULTALL_FS_RENAME_MATCH_SOURCE;
    r2.old_path = PTR(missing);
    r2.old_path_bytes = user_strlen(missing);
    r2.new_path = PTR(dst);
    r2.new_path_bytes = user_strlen(dst);
    r2.expected_source_instance = rmeta.instance;
    r2.expected_source_inode = rmeta.inode;
    r2.expected_dest_instance = 0;
    r2.expected_dest_inode = 0;
    ok = ok && gultall_fs_rename(PTR(&r2)) == -2;

    /* R39A-06: same-inode no-op succeeds before PRESERVE_DEST_ACL authorization. */
    r2.flags = GULTALL_FS_RENAME_MATCH_SOURCE | GULTALL_FS_RENAME_MATCH_DEST |
               GULTALL_FS_RENAME_PRESERVE_DEST_ACL;
    r2.old_path = PTR(src);
    r2.old_path_bytes = user_strlen(src);
    r2.new_path = PTR(src);
    r2.new_path_bytes = user_strlen(src);
    r2.expected_source_instance = rmeta.instance;
    r2.expected_source_inode = rmeta.inode;
    r2.expected_dest_instance = rmeta.instance;
    r2.expected_dest_inode = rmeta.inode;
    ok = ok && gultall_fs_rename(PTR(&r2)) == 0;

    /* R39A-06: distinct-owner destination with PRESERVE_DEST_ACL returns EACCES (-13). */
    const char *foreign = "/home/alice/m39a/notes with spaces.TXT";
    const char *mine = "/home/alice/m39a/.m39a-owner-probe";
    int64_t fh = open_path(foreign, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW,
                           GULTALL_FS_READ | GULTALL_FS_METADATA);
    if (fh < 0) {
        if (require_foreign) {
            gultall_handle_close(rh);
            return false;
        }
    } else {
        gultall_fs_metadata fmeta, mmeta;
        stat.handle = fh;
        stat.output = PTR(&fmeta);
        ok = ok && gultall_fs_stat(PTR(&stat)) == 0;
        path_call(34, mine, 0);
        int64_t mh = create(mine, restricted, GULTALL_FS_WRITE | GULTALL_FS_METADATA);
        if (mh < 0) {
            gultall_handle_close(fh);
            gultall_handle_close(rh);
            return false;
        }
        unsigned char bm = 'M';
        stat.handle = mh;
        stat.output = PTR(&mmeta);
        ok = ok && io(30, mh, &bm, 1, 0) == 1 && gultall_fs_stat(PTR(&stat)) == 0;
        r2.flags = GULTALL_FS_RENAME_MATCH_SOURCE | GULTALL_FS_RENAME_MATCH_DEST |
                   GULTALL_FS_RENAME_PRESERVE_DEST_ACL;
        r2.old_path = PTR(mine);
        r2.old_path_bytes = user_strlen(mine);
        r2.new_path = PTR(foreign);
        r2.new_path_bytes = user_strlen(foreign);
        r2.expected_source_instance = mmeta.instance;
        r2.expected_source_inode = mmeta.inode;
        r2.expected_dest_instance = fmeta.instance;
        r2.expected_dest_inode = fmeta.inode;
        ok = ok && gultall_fs_rename(PTR(&r2)) == -13;
        ok = ok && read_single_byte(foreign, &got) && got == 'F';
        ok = ok && read_single_byte(mine, &got) && got == 'M';
        gultall_fs_remove_handle_desc rm_mine = {
            sizeof rm_mine, 3, 0, PTR(mine), user_strlen(mine), (uint64_t)mh,
        };
        ok = ok && gultall_fs_remove(PTR(&rm_mine)) == 0;
        gultall_handle_close(mh);
        gultall_handle_close(fh);
    }

    /* Unlinked destination causes ESTALE for MATCH_DEST / PRESERVE_DEST_ACL. */
    ok = ok && path_call(34, dst, 0) == 0;
    r2.flags = GULTALL_FS_RENAME_MATCH_SOURCE | GULTALL_FS_RENAME_PRESERVE_DEST_ACL;
    r2.old_path = PTR(src);
    r2.old_path_bytes = user_strlen(src);
    r2.new_path = PTR(dst);
    r2.new_path_bytes = user_strlen(dst);
    r2.expected_source_instance = rmeta.instance;
    r2.expected_source_inode = rmeta.inode;
    r2.expected_dest_instance = 0;
    r2.expected_dest_inode = 0;
    ok = ok && gultall_fs_rename(PTR(&r2)) == -116;
    rm.expected_instance = rmeta.instance;
    rm.expected_inode = rmeta.inode;
    ok = ok && gultall_fs_remove(PTR(&rm)) == 0;
    gultall_handle_close(rh);
    return ok;
}

static bool virtiofs_abi(bool require_host) {
    const char *root = "/mnt/host";
    int64_t dir = open_path(root, GULTALL_FS_DIRECTORY, GULTALL_FS_METADATA);
    if (dir < 0) return !require_host;
    gultall_handle_close(dir);

    const char *src = "/mnt/host/src";
    const char *dst = "/mnt/host/dst";
    int64_t sh = open_path(src, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW,
                           GULTALL_FS_READ | GULTALL_FS_METADATA);
    if (sh < 0) return false;
    gultall_fs_metadata hmeta;
    gultall_fs_metadata_desc stat = {sizeof stat, 1, 0, sh, PTR(&hmeta)};
    bool ok = gultall_fs_stat(PTR(&stat)) == 0;

    /* R39A-06: any version-2 virtio-fs rename (even with flags=0 and zero expected fields)
     * must return EOPNOTSUPP (-95) without modifying the host namespace. */
    gultall_fs_rename_expected_desc r2 = {
        sizeof r2, 2, 0, PTR(src), user_strlen(src), PTR(dst), user_strlen(dst),
        0, 0, 0, 0,
    };
    ok = ok && gultall_fs_rename(PTR(&r2)) == -95;
    unsigned char got = 0;
    ok = ok && read_single_byte(src, &got) && got == 'h';
    ok = ok && open_path(dst, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW, GULTALL_FS_READ) == -2;

    r2.flags = GULTALL_FS_RENAME_MATCH_SOURCE;
    r2.expected_source_instance = hmeta.instance;
    r2.expected_source_inode = hmeta.inode;
    ok = ok && gultall_fs_rename(PTR(&r2)) == -95;

    /* Version-2 and version-3 conditional remove also return EOPNOTSUPP (-95) on virtio-fs. */
    gultall_fs_remove_expected_desc rm2 = {
        sizeof rm2, 2, 0, PTR(src), user_strlen(src), hmeta.instance, hmeta.inode,
    };
    ok = ok && gultall_fs_remove(PTR(&rm2)) == -95;
    gultall_fs_remove_handle_desc rm3 = {
        sizeof rm3, 3, 0, PTR(src), user_strlen(src), (uint64_t)sh,
    };
    ok = ok && gultall_fs_remove(PTR(&rm3)) == -95;
    gultall_fs_remove_handle_desc rm3_pinned = {
        sizeof rm3_pinned, 3, 0, 0, 0, (uint64_t)sh,
    };
    ok = ok && gultall_fs_remove(PTR(&rm3_pinned)) == -95;
    /* R39A-07: FS_STAGE rejects virtio-fs before publishing any entry. */
    const char *stage = "/mnt/host/stage-probe";
    ok = ok && open_path(stage, GULTALL_FS_CREATE | GULTALL_FS_STAGE,
                         GULTALL_FS_WRITE | GULTALL_FS_METADATA) == -95;
    ok = ok && open_path(stage, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW,
                         GULTALL_FS_READ) == -2;
    ok = ok && read_single_byte(src, &got) && got == 'h';
    gultall_handle_close(sh);
    return ok;
}

static bool staging_and_pinned_remove_abi(void) {
    /* FS_STAGE flag validation: requires FS_CREATE and rejects incompatible flags. */
    const char *dir = "/data/shared/acl-probe/stage-dir";
    const char *renamed = "/data/shared/acl-probe/stage-dir-renamed";
    const char *old_staged = "/data/shared/acl-probe/stage-dir/staged";
    const char *new_staged = "/data/shared/acl-probe/stage-dir-renamed/staged";
    const char *ramfs_stage = "/tmp/m39a-stage-ramfs";
    bool ok = path_call(28, dir, 0) == 0;
    ok = ok && open_path(old_staged, GULTALL_FS_STAGE, GULTALL_FS_WRITE) == -22;
    ok = ok && open_path(old_staged, GULTALL_FS_CREATE | GULTALL_FS_STAGE | GULTALL_FS_DIRECTORY,
                         GULTALL_FS_ENUMERATE) == -22;
    ok = ok && open_path(old_staged, GULTALL_FS_CREATE | GULTALL_FS_STAGE | GULTALL_FS_NOFOLLOW,
                         GULTALL_FS_WRITE) == -22;
    ok = ok && open_path(old_staged, GULTALL_FS_CREATE | GULTALL_FS_STAGE | GULTALL_FS_TEMPORARY,
                         GULTALL_FS_WRITE) == -22;
    ok = ok && open_path(old_staged, GULTALL_FS_CREATE | GULTALL_FS_STAGE | GULTALL_FS_REGULAR,
                         GULTALL_FS_WRITE) == -22;
    /* R39A-09: conflicting FS_PROTECTED_SERVICE flag/rights return EINVAL (-22)
     * before bootstrap privilege denial (EACCES, -13), leaving no entry behind,
     * while valid FS_PROTECTED_SERVICE from a non-bootstrap caller returns EACCES. */
    ok = ok && open_path(old_staged,
                         GULTALL_FS_CREATE | GULTALL_FS_STAGE | GULTALL_FS_PROTECTED_SERVICE,
                         GULTALL_FS_READ) == -22;
    ok = ok && open_path(old_staged, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW,
                         GULTALL_FS_READ) == -2;
    ok = ok && open_path(old_staged, GULTALL_FS_PROTECTED_SERVICE, GULTALL_FS_WRITE) == -22;
    ok = ok && open_path(old_staged, GULTALL_FS_PROTECTED_SERVICE, GULTALL_FS_READ) == -13;

    /* FS_STAGE rejects ramfs before creating any entry. */
    ok = ok && open_path(ramfs_stage, GULTALL_FS_CREATE | GULTALL_FS_STAGE,
                         GULTALL_FS_WRITE | GULTALL_FS_METADATA) == -95;
    ok = ok && open_path(ramfs_stage, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW,
                         GULTALL_FS_READ) == -2;

    /* R39A-08: owner rwx without FS_METADATA (7) denies metadata open on the
     * directory but still admits FS_CREATE | FS_STAGE under mutation/search. */
    unsigned char rwx_no_meta[4] = {7, 0, 0, 0};
    unsigned char rx_no_write[4] = {5, 0, 0, 0};
    ok = ok && acl(dir, GULTALL_ACL_SET_ACCESS, 0, rwx_no_meta, sizeof rwx_no_meta) == 0;
    ok = ok && open_path(dir, GULTALL_FS_DIRECTORY, GULTALL_FS_METADATA) == -13;
    int64_t sh = open_path(old_staged, GULTALL_FS_CREATE | GULTALL_FS_STAGE,
                           GULTALL_FS_WRITE | GULTALL_FS_METADATA);
    if (sh < 0) return false;
    unsigned char marker = 'S';
    ok = ok && io(30, sh, &marker, 1, 0) == 1;

    /* R39A-07: rename the containing ext4 directory while sh is still open. */
    gultall_fs_rename_desc mv = {
        sizeof mv, 1, GULTALL_FS_RENAME_SOURCE_DIRECTORY,
        PTR(dir), user_strlen(dir), PTR(renamed), user_strlen(renamed),
    };
    ok = ok && gultall_fs_rename(PTR(&mv)) == 0;
    ok = ok && open_path(old_staged, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW,
                         GULTALL_FS_READ) == -2;
    unsigned char got = 0;
    ok = ok && read_single_byte(new_staged, &got) && got == 'S';

    /* Malformed zero-path v3 (nonzero path with zero length) returns EINVAL. */
    gultall_fs_remove_handle_desc bad_rm = {
        sizeof bad_rm, 3, 0, PTR(old_staged), 0, (uint64_t)sh,
    };
    ok = ok && gultall_fs_remove(PTR(&bad_rm)) == -22;

    /* Anonymous FS_TEMPORARY handle cannot be unlinked via zero-path v3. */
    int64_t tmp = open_path("/tmp", GULTALL_FS_TEMPORARY, GULTALL_FS_WRITE);
    if (tmp < 0) return false;
    gultall_fs_remove_handle_desc tmp_rm = {
        sizeof tmp_rm, 3, 0, 0, 0, (uint64_t)tmp,
    };
    ok = ok && gultall_fs_remove(PTR(&tmp_rm)) == -22;
    gultall_handle_close(tmp);

    /* Revoking parent WRITE rejects zero-path v3 with EACCES and preserves entry. */
    ok = ok && acl(renamed, GULTALL_ACL_SET_ACCESS, 0, rx_no_write, sizeof rx_no_write) == 0;
    gultall_fs_remove_handle_desc pin_rm = {
        sizeof pin_rm, 3, 0, 0, 0, (uint64_t)sh,
    };
    ok = ok && gultall_fs_remove(PTR(&pin_rm)) == -13;
    ok = ok && read_single_byte(new_staged, &got) && got == 'S';

    /* Restoring rwx (still without FS_METADATA) admits zero-path v3 removal
     * directly from the renamed parent directory inode. */
    ok = ok && acl(renamed, GULTALL_ACL_SET_ACCESS, 0, rwx_no_meta, sizeof rwx_no_meta) == 0;
    ok = ok && gultall_fs_remove(PTR(&pin_rm)) == 0;
    ok = ok && open_path(new_staged, GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW,
                         GULTALL_FS_READ) == -2;
    ok = ok && gultall_fs_remove(PTR(&pin_rm)) == -2;

    /* Replacement file at the same name in the renamed directory is protected
     * against stale zero-path rollback (ESTALE). */
    int64_t repl = open_path(new_staged, GULTALL_FS_CREATE | GULTALL_FS_STAGE,
                             GULTALL_FS_WRITE | GULTALL_FS_METADATA);
    if (repl < 0) return false;
    marker = 'R';
    ok = ok && io(30, repl, &marker, 1, 0) == 1;
    ok = ok && gultall_fs_remove(PTR(&pin_rm)) == -116;
    ok = ok && read_single_byte(new_staged, &got) && got == 'R';

    /* Clean up replacement and renamed directory via zero-path v3 and rmdir. */
    gultall_fs_remove_handle_desc repl_rm = {
        sizeof repl_rm, 3, 0, 0, 0, (uint64_t)repl,
    };
    ok = ok && gultall_fs_remove(PTR(&repl_rm)) == 0;
    gultall_handle_close(repl);
    gultall_handle_close(sh);
    ok = ok && path_call(34, renamed, GULTALL_FS_REMOVE_DIRECTORY) == 0;
    return ok;
}

int payload_main(const gultall_startup *startup) {
    int64_t mode = gultall_argument(startup);
    if (mode == 1) return storage_child(startup);
    bool require_m39a = mode == 2;
    const char *directory = "/data/shared/acl-probe";
    const char *file = "/data/shared/acl-probe/file";
    const char *link = "/data/shared/acl-probe/link";
    const char *empty = "/data/shared/acl-probe/empty";
    const char *bad = "/data/shared/acl-probe/bad";
    unsigned char defaults[4] = {15, 0, 0, 0};
    unsigned char owner[4] = {3, 0, 0, 0};
    unsigned char invalid[4] = {0x80, 0, 0, 0};
    unsigned char denied[4] = {0};
    if (path_call(28, directory, 0) ||
        acl(directory, GULTALL_ACL_SET_DEFAULT_FILE, 0, defaults, sizeof defaults))
        return fail(1);
    if (create(bad, invalid, 0) != -22 || open_path(bad, 0, 0) != -2)
        return fail(2);
    if (create(bad, denied, GULTALL_FS_READ) != -13 || open_path(bad, 0, 0) != -2)
        return fail(3);
    int64_t handle = create(empty, denied, 0);
    if (handle < 0 || gultall_handle_close(handle)) return fail(4);

    handle = create(file, owner, GULTALL_FS_READ | GULTALL_FS_WRITE);
    if (handle < 0 || open_path(file, 0, GULTALL_FS_METADATA) != -13) return fail(5);
    if (acl(file, GULTALL_ACL_INSPECT, 0, result, 20) != -34 ||
        acl(file, GULTALL_ACL_INSPECT, 0, result, sizeof result) != 24 ||
        result[20] != 3 || result[21] != 0)
        return fail(6);
    gultall_fs_symlink_desc symlink = {
        sizeof symlink, 1, 0, PTR(file), user_strlen(file), PTR(link), user_strlen(link),
    };
    if (gultall_fs_symlink(PTR(&symlink)) ||
        acl(link, GULTALL_ACL_SET_ACCESS, GULTALL_ACL_NOFOLLOW, denied, sizeof denied))
        return fail(7);
    if (acl(link, GULTALL_ACL_INSPECT, GULTALL_ACL_NOFOLLOW, result, sizeof result) != 24 ||
        result[20] != 0 ||
        acl(link, GULTALL_ACL_INSPECT, 0, result, sizeof result) != 24 || result[20] != 3)
        return fail(8);
    const uint64_t nofollow_regular = GULTALL_FS_REGULAR | GULTALL_FS_NOFOLLOW;
    int64_t regular = open_path(file, nofollow_regular, GULTALL_FS_READ);
    if (regular < 0 || gultall_handle_close(regular) ||
        open_path(link, nofollow_regular, GULTALL_FS_READ) != -22 ||
        open_path(directory, nofollow_regular, 0) != -21)
        return fail(14);
    unsigned char byte = 'p';
    if (io(30, handle, &byte, 1, 0) != 1 ||
        acl(file, GULTALL_ACL_SET_ACCESS, 0, denied, sizeof denied) ||
        io(29, handle, &byte, 1, 0) != -13 ||
        io(30, handle, &byte, 1, 0) != -13 ||
        io(29, handle, &byte, 0, 0) != -13)
        return fail(9);
    if (acl(file, GULTALL_ACL_SET_ACCESS, 0, owner, sizeof owner)) return fail(10);
    byte = 0;
    if (io(29, handle, &byte, 1, 0) != 1 || byte != 'p') return fail(11);
    gultall_handle_close(handle);
    if (!acl_errors(file, bad)) return fail(12);
    if (!storage_revocation("/data/shared/acl-probe/storage")) return fail(13);
    if (!timestamp_abi("/data/shared/acl-probe/timestamps")) return fail(15);
    if (!ramfs_append_and_write_mtime()) return fail(16);
    if (!conditional_remove_abi("/data/shared/acl-probe/cond-rm")) return fail(17);
    if (!conditional_remove_abi("/tmp/m39a-cond-rm")) return fail(18);
    if (!conditional_rename_abi(require_m39a)) return fail(19);
    if (!virtiofs_abi(require_m39a)) return fail(20);
    if (!staging_and_pinned_remove_abi()) return fail(21);
    text("M33 ACL probe passed\n");
    return finish(0);
}
