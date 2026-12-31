#define PAYLOAD_NORMAL
#include "fs_support.h"

#ifdef CHILD
int payload_main(const gultall_startup *startup __attribute__((unused))) {
    return 23;
}
#else
#define T(op, arg) gultall_raw(0x163, op, arg, 0)

static void verify(int condition, unsigned line) {
    if (!condition) {
        char text[] = "M23 probe failed at line 0000\n";
        for (unsigned i = 28; i >= 25; --i) {
            text[i] = '0' + line % 10;
            line /= 10;
        }
        gultall_console_write(PTR(text), sizeof(text) - 1);
        gultall_exit_status(1);
    }
}
#define CHECK(x) verify((x), __LINE__)

static int equal(const char *a, const char *b, uint64_t count) {
    for (uint64_t i = 0; i < count; ++i)
        if (a[i] != b[i]) return 0;
    return 1;
}

static int64_t read_at(int64_t h, void *bytes, uint64_t length, uint64_t offset) {
    gultall_fs_io_desc io = {56, 1, 0, h, PTR(bytes), length, offset};
    return gultall_fs_read(PTR(&io));
}

static gultall_fs_metadata metadata(int64_t h) {
    gultall_fs_metadata out;
    gultall_fs_metadata_desc stat = {40, 1, 0, h, PTR(&out)};
    CHECK(gultall_fs_stat(PTR(&stat)) == 0);
    return out;
}

static int64_t next(int64_t h, uint64_t cookie, char *name, uint64_t capacity,
                    gultall_fs_entry *entry) {
    gultall_fs_enumerate_desc list = {64, 1, 0, h, cookie, PTR(name), capacity, PTR(entry)};
    return gultall_fs_enumerate(PTR(&list));
}

static void close_file(int64_t h) {
    CHECK(gultall_handle_close(h) == 0);
}

static void check_alias(int64_t a, int64_t b) {
    CHECK(a > 0 && b > 0);
    gultall_fs_metadata m = metadata(a), n = metadata(b);
    CHECK(m.inode == n.inode && m.instance == n.instance && m.kind == GULTALL_FS_FILE_KIND);
    char value[16] = {0};
    CHECK(read_at(a, value, sizeof(value), 0) == 11 && equal(value, "linked file", 11));
    CHECK(read_at(b, value, sizeof(value), 0) == 11 && equal(value, "linked file", 11));
    for (int i = 0; i < 2; ++i) {
        int64_t d = i == 0 ? OPEN("/mount/disk/left", 2, 4) : OPEN("/mount/disk/right", 2, 4);
        CHECK(d > 0);
        char name[32];
        gultall_fs_entry e;
        CHECK(next(d, 2, name, sizeof(name), &e) == 1 && e.inode == m.inode);
        CHECK(e.name_bytes == 5 && equal(name, "alias", 5));
        close_file(d);
    }
    close_file(a);
    close_file(b);
}

static void basic(int reversed) {
    int64_t root = OPEN("/mount/disk", 2, 12);
    CHECK(root > 0 && metadata(root).inode == 2);
    int64_t ram = OPEN("/mount", 2, 12);
    CHECK(ram > 0 && metadata(ram).instance != metadata(root).instance);
    char out[32];
    gultall_fs_entry e;
    CHECK(next(ram, 2, out, sizeof(out), &e) == 1);
    CHECK(e.inode == metadata(root).inode && e.name_bytes == 4 && equal(out, "disk", 4));
    CHECK(PATH(35, "/mount/disk", 0) == 0 && PATH(35, "..", 0) == 0);
    gultall_fs_buffer_desc cwd = {40, 1, 0, PTR(out), sizeof(out)};
    CHECK(gultall_fs_getcwd(PTR(&cwd)) == 6 && equal(out, "/mount", 6));
    CHECK(PATH(35, "/", 0) == 0);
    close_file(root);
    close_file(ram);

    CHECK(OPEN("/mount/disk/data", 0, GULTALL_FS_WRITE) == -30);
    CHECK(OPEN("/mount/disk/data", 0, GULTALL_FS_TRUNCATE) == -30);
    CHECK(OPEN("/mount/disk/new", 1, GULTALL_FS_WRITE) == -30);
    CHECK(PATH(28, "/mount/disk/newdir", 0) == -30);
    CHECK(PATH(34, "/mount/disk/data", 0) == -30);
    CHECK(PATH(34, "/mount/disk", 1) == -16);

    int64_t first = reversed ? OPEN("/mount/disk/right/alias", 0, 9) :
                               OPEN("/mount/disk/left/alias", 0, 9);
    int64_t second = reversed ? OPEN("/mount/disk/left/alias", 0, 9) :
                                OPEN("/mount/disk/right/alias", 0, 9);
    check_alias(first, second);
    int64_t link = OPEN("/mount/disk/kinds/b-symlink", 0, 1);
    CHECK(link > 0);
    close_file(link);
    link = OPEN("/mount/disk/kinds/long", 0, 1);
    CHECK(link > 0);
    close_file(link);
    CHECK(OPEN("/mount/disk/kinds/b-fifo", 0, 1) == -95);
    CHECK(OPEN("/mount/disk/kinds/b-missing", 0, 1) == -2);
    link = OPEN("/mount/disk/chain/01", 0, 1);
    CHECK(link > 0);
    close_file(link);
    CHECK(OPEN("/mount/disk/chain/00", 0, 1) == -40);
    static const char readonly[] = "/mount/disk/kinds/new";
    gultall_fs_symlink_desc symlink = {56, 1, 0, (uint64_t)"a-first", 7,
                                    (uint64_t)readonly, sizeof readonly - 1};
    CHECK(gultall_fs_symlink((uint64_t)&symlink) == -30);
    int64_t kinds = OPEN("/mount/disk/kinds", 2, 4);
    CHECK(kinds > 0);
    CHECK(next(kinds, 2, out, sizeof(out), &e) == 1 && out[0] == 'a');
    CHECK(next(kinds, e.next_cookie, out, sizeof(out), &e) == 1 && out[0] == 'b' &&
          e.kind == GULTALL_FS_SYMLINK_KIND);
    CHECK(next(kinds, e.next_cookie, out, sizeof(out), &e) == 1 && out[0] == 'c');
    CHECK(next(kinds, e.next_cookie, out, sizeof(out), &e) == 1 && out[0] == 'l' &&
          e.kind == GULTALL_FS_SYMLINK_KIND);
    CHECK(next(kinds, e.next_cookie, out, sizeof(out), &e) == 0);
    close_file(kinds);
    REPORT("M23 namespace aliases kinds read-only PASS\n");
}

static void sparse(unsigned block) {
    int64_t h = OPEN("/mount/disk/fragment", 0, 9);
    CHECK(h > 0);
    uint64_t eof = metadata(h).bytes;
    const unsigned samples[] = {1, 2, 3, 4, 338, 339, 1498, 1499, 2998};
    unsigned char bytes[8];
    for (unsigned i = 0; i < sizeof(samples) / sizeof(samples[0]); ++i) {
        unsigned ordinal = samples[i];
        CHECK(read_at(h, bytes, sizeof(bytes), (uint64_t)ordinal * block - 4) == sizeof(bytes));
        unsigned char left = (ordinal & 1) ? 1 + (ordinal - 1) % 251 : 0;
        unsigned char right = (ordinal & 1) ? 0 : 1 + ordinal % 251;
        for (unsigned j = 0; j < 4; ++j) CHECK(bytes[j] == left && bytes[j + 4] == right);
    }
    CHECK(read_at(h, bytes, sizeof(bytes), eof - 3) == 3);
    CHECK(read_at(h, bytes, sizeof(bytes), eof) == 0);
    close_file(h);
    REPORT("M23 sparse unwritten extent tree and EOF PASS\n");
}

static void read_windows(unsigned block) {
    int64_t data = OPEN("/mount/disk/data", 0, GULTALL_FS_READ);
    int64_t sparse = OPEN("/mount/disk/fragment", 0, GULTALL_FS_READ);
    int64_t output = gultall_allocate(0, 4096, 3);
    CHECK(data > 0 && sparse > 0 && output > 0);
    unsigned char *bytes = (void *)output;

    CHECK(T(5, 0) == 0);
    CHECK(read_at(data, bytes, 4096, 0) == 4096);
    uint64_t reads = T(6, 3);
    CHECK(T(7, 0) == 0);
    /* Read-only inline extents need at most a group descriptor, block bitmap,
     * and data fetch per native block. Do not refetch them for each copyout. */
    CHECK(reads > 0 && reads <= 3 * (4096 / block));
    for (unsigned i = 0; i < 4096; ++i) CHECK(bytes[i] == 'A');

    CHECK(read_at(sparse, bytes, 1024, block - 129) == 1024);
    for (unsigned i = 0; i < 1024; ++i) CHECK(bytes[i] == (i < 129 ? 1 : 0));

    bytes[513] = 0x5a;
    CHECK(read_at(data, bytes, 1024, 16384 - 513) == 513);
    CHECK(bytes[512] == 'A' && bytes[513] == 0x5a);

    bytes[0] = 0x5a;
    CHECK(T(10, 1) == 0 && read_at(data, bytes, 1024, 0) == -12);
    CHECK(T(10, 0) == 0 && bytes[0] == 0x5a);
    CHECK(read_at(data, bytes, 1024, 0) == 1024 && bytes[0] == 'A');

    CHECK(gultall_release(output, 4096) == 0);
    close_file(sparse);
    close_file(data);
    REPORT("M26 native-block read staging and exact EOF PASS\n");
}

static void wait_held(void) {
    uint64_t start = gultall_monotonic_time();
    while (T(2, 0) == 0) {
        CHECK(gultall_monotonic_time() - start < 400000000);
        pause_cpu();
    }
}

THREAD_ENTRY(peer) {
    wait_held();
    int64_t unrelated = gultall_allocate(0, 4096, 3);
    CHECK(unrelated > 0);
    WORD(unrelated) = 23;
    CHECK(gultall_release(unrelated, 4096) == 0);
    if (argument != 0) CHECK(gultall_release(argument, 4096) == 0);
    CHECK(T(3, 0) == 0);
    return 0;
}

static void join_peer(uint64_t h) {
    CHECK(gultall_thread_join(h) == 0);
    close_file(h);
}

static void interlock(unsigned block) {
    int64_t h = OPEN("/mount/disk/data", 0, 1);
    CHECK(h > 0);
    int64_t p = gultall_allocate(0, 4096, 3);
    CHECK(p > 0 && gultall_allocate(0, 4096, 3) == p + 4096);
    uint64_t worker = spawn(peer_entry, 0);
    CHECK(T(0, 1) == 0 && read_at(h, (void *)p, 4, 0) == 4);
    join_peer(worker);
    worker = spawn(peer_entry, p + 4096);
    CHECK(T(0, 1) == 0 && read_at(h, (void *)(p + 4096), 4, 0) == -14);
    join_peer(worker);
    CHECK(gultall_allocate(0, 4096, 3) == p + 4096);
    worker = spawn(peer_entry, p + 4096);
    CHECK(T(0, 4) == 0 && read_at(h, (void *)(p + 3584), 1024, block - 512) == 512);
    join_peer(worker);
    CHECK(BYTE(p + 3584) == 'A' && BYTE(p + 4095) == 'A');
    CHECK(T(1, 3) == 0 && read_at(h, (void *)p, 1, 0) == -5);
    BYTE(p) = BYTE(p + 512) = 0x5a;
    CHECK(T(1, 4) == 0 && read_at(h, (void *)p, 1024, block - 512) == 512);
    CHECK(BYTE(p) == 'A' && BYTE(p + 511) == 'A' && BYTE(p + 512) == 0x5a);
    BYTE(p) = 0x5a;
    CHECK(T(1, 4) == 0 && read_at(h, (void *)p, 1024, block - 129) == -5);
    CHECK(BYTE(p) == 0x5a);
    CHECK(gultall_release(p, 4096) == 0);
    close_file(h);

    int64_t d = OPEN("/mount/disk/enumcold", 2, 4);
    CHECK(d > 0);
    int64_t name_page = gultall_allocate(0, 4096, 3);
    int64_t record_page = gultall_allocate(0, 4096, 3);
    CHECK(name_page > 0 && record_page > 0);
    uint64_t sentinel = 0x5a5a5a5a5a5a5a5aULL;
    WORD(name_page) = sentinel;
    worker = spawn(peer_entry, record_page);
    CHECK(T(0, 1) == 0 && next(d, 2, (char *)name_page, 16, (void *)record_page) == -14);
    join_peer(worker);
    CHECK(WORD(name_page) == sentinel);
    CHECK(gultall_allocate(0, 4096, 3) == record_page);
    CHECK(next(d, 2, (char *)name_page, 2, (void *)record_page) == -34);
    CHECK(WORD(name_page) == sentinel && WORD(record_page) == 0);
    CHECK(next(d, 2, (char *)name_page, 16, (void *)record_page) == 1);
    gultall_fs_entry *item = (void *)record_page;
    CHECK(item->name_bytes == 4 && item->kind == 1 && equal((void *)name_page, "only", 4));
    int64_t f = OPEN("/mount/disk/enumcold/only", 0, 8);
    CHECK(f > 0 && metadata(f).inode == item->inode);
    close_file(f);
    uint64_t cookie = item->next_cookie;
    WORD(name_page) = sentinel;
    WORD(record_page) = sentinel;
    CHECK(next(d, cookie, (char *)name_page, 16, item) == 0);
    CHECK(WORD(name_page) == sentinel && WORD(record_page) == sentinel);
    CHECK(gultall_release(record_page, 4096) == 0);
    CHECK(next(d, cookie, (char *)name_page, 16, item) == -14 && WORD(name_page) == sentinel);
    CHECK(gultall_allocate(0, 4096, 3) == record_page);
    WORD(record_page) = sentinel;
    CHECK(gultall_release(name_page, 4096) == 0);
    CHECK(next(d, cookie, (char *)name_page, 16, item) == -14 && WORD(record_page) == sentinel);
    CHECK(gultall_release(record_page, 4096) == 0);
    close_file(d);
    REPORT("M23 delayed VM progress read faults enumeration atomic outputs PASS\n");
}

static void wait_status(int64_t handle, uint64_t status) {
    CHECK(handle > 0);
    gultall_wait_result result;
    gultall_wait_desc wait = {64, 1, 0, PTR(&handle), 1, 0, PTR(&result), 0};
    CHECK(gultall_process_wait(PTR(&wait)) == 0 && result.kind == 1 && result.status == status);
    close_file(handle);
}

static void snapshot(void) {
    static const char path[] = "/mount/disk/child";
    gultall_spawn_environment_desc d = {sizeof d, 2, 0, PTR(path), sizeof(path) - 1, 0, 0, 0, 0, 0, 0};
    CHECK(T(5, 0) == 0);
    wait_status(gultall_process_spawn(PTR(&d)), 23);
    CHECK(T(7, 0) == 0 && T(6, 5) == 1);
    CHECK(T(5, 0) == 0 && T(1, 4) == 0);
    CHECK(gultall_process_spawn(PTR(&d)) == -5);
    CHECK(T(7, 0) == 0 && T(6, 5) == 0);
    REPORT("M23 disk ELF and late snapshot I/O failure PASS\n");
}

THREAD_ENTRY(cancel_peer) {
    (void)argument;
    wait_held();
    gultall_exit_status(24);
}

static void canceled_reader(void) {
    int64_t h = OPEN("/mount/disk/data", 0, 1);
    CHECK(h > 0);
    spawn(cancel_peer_entry, 0);
    CHECK(T(0, 1) == 0);
    char byte;
    read_at(h, &byte, 1, 0);
    gultall_exit_status(1);
}

static void cancellation(void) {
    static const char path[] = "/tests/m23_probe";
    static const char mode[] = "k";
    gultall_arg argv[] = {{PTR(path), sizeof(path) - 1}, {PTR(mode), sizeof(mode) - 1}};
    gultall_spawn_environment_desc d = {sizeof d, 2, 0, PTR(path), sizeof(path) - 1, PTR(argv), 2, 0, 0, 0, 0};
    wait_status(gultall_process_spawn(PTR(&d)), 24);
    int64_t h = OPEN("/mount/disk/data", 0, 1);
    CHECK(h > 0);
    char byte;
    CHECK(T(1, 3) == 0 && read_at(h, &byte, 1, 0) == -5);
    CHECK(read_at(h, &byte, 1, 0) == 1 && byte == 'A');
    close_file(h);
    REPORT("M23 blocked reader cancellation and surviving disk PASS\n");
}

static void rollback(void) {
    int64_t ram = OPEN("/mount", 2, 4);
    CHECK(ram > 0);
    CHECK(T(4, 0) == 0 && OPEN("/mount/retry", 1, 1) == -12);
    CHECK(OPEN("/mount/retry", 0, 1) == -2);
    int64_t disk = OPEN("/mount/disk/retry", 2, 4);
    CHECK(disk > 0);
    gultall_fs_entry e;
    char name[16];
    CHECK(next(ram, 2, name, sizeof(name), &e) == 1 && e.name_bytes == 4);
    CHECK(next(ram, e.next_cookie, name, sizeof(name), &e) == 0);
    CHECK(T(4, 0) == 0 && next(disk, 2, name, sizeof(name), &e) == -12);
    CHECK(next(disk, 2, name, sizeof(name), &e) == 1 && e.name_bytes == 4 && equal(name, "only", 4));
    CHECK(next(disk, e.next_cookie, name, sizeof(name), &e) == 0);
    int64_t file = OPEN("/mount/disk/retry/only", 0, 8);
    CHECK(file > 0);
    close_file(file);
    close_file(ram);
    close_file(disk);
    REPORT("M23 second index link rollback ramfs and ext4 PASS\n");
}

static void name_for(char *name, unsigned value) {
    name[0] = 'n';
    for (unsigned i = 7; i > 0; --i) {
        name[i] = '0' + value % 10;
        value /= 10;
    }
}

static unsigned count(unsigned key) {
    int64_t result = T(6, key);
    CHECK(result >= 0);
    return (unsigned)result;
}

static void sample(const char *backend, unsigned n, const unsigned *fields, unsigned items) {
    char line[256];
    unsigned at = 0;
    for (const char *s = backend; *s; ++s) line[at++] = *s;
    for (unsigned i = 0; i <= items; ++i) {
        unsigned value = i == 0 ? n : fields[i - 1];
        char digits[10];
        unsigned used = 0;
        do {
            digits[used++] = '0' + value % 10;
            value /= 10;
        } while (value != 0);
        line[at++] = ' ';
        while (used != 0) line[at++] = digits[--used];
    }
    line[at++] = '\n';
    CHECK(gultall_console_write(PTR(line), at) == at);
}

static void scaling(int ext4, unsigned n) {
    char name[8];
    int64_t d;
    if (ext4) {
        char path[] = "/mount/disk/scalen0000000";
        name_for(path + sizeof(path) - 9, n);
        d = open_file(path, sizeof(path) - 1, 2, 4);
        CHECK(path_call(35, path, sizeof(path) - 1, 0) == 0);
    } else {
        CHECK(PATH(28, "/scale", 0) == 0 && PATH(35, "/scale", 0) == 0);
        for (unsigned i = 0; i < n; ++i) {
            name_for(name, i * 2);
            int64_t f = open_file(name, 8, 1, 1);
            CHECK(f > 0);
            close_file(f);
        }
        d = OPEN(".", 2, 4);
    }
    CHECK(d > 0);
    gultall_fs_entry e;
    CHECK(T(5, 0) == 0 && next(d, 2, name, sizeof(name), &e) == 1);
    CHECK(T(7, 0) == 0);
    if (ext4) {
        unsigned cold[] = {count(4), count(3), count(0), count(2)};
        CHECK(cold[0] == n + 2 && cold[1] > 0 && cold[3] > 0);
        sample("M23 cold ext4 decoded blocks name insert", n, cold, 4);
    }

    unsigned max_hit = 0, max_miss = 0, max_next = 0, total = 0;
    unsigned bound = 2;
    for (unsigned range = n; range > 1; range >>= 1) bound += 2;
    for (unsigned i = 0; i < n * 2; ++i) {
        name_for(name, i);
        CHECK(T(5, 0) == 0);
        int64_t f = open_file(name, 8, 0, 1);
        CHECK(T(7, 0) == 0);
        unsigned cost = count(0);
        CHECK(cost > 0 && cost <= bound && count(3) == 0);
        if (i % 2 == 0) {
            CHECK(f > 0);
            close_file(f);
            if (cost > max_hit) max_hit = cost;
        } else {
            CHECK(f == -2);
            if (cost > max_miss) max_miss = cost;
        }
    }
    uint64_t cookie = 2;
    for (unsigned i = 0; i <= n; ++i) {
        char expected[8];
        name_for(expected, i * 2);
        CHECK(T(5, 0) == 0);
        int64_t rc = next(d, cookie, name, sizeof(name), &e);
        CHECK(T(7, 0) == 0);
        unsigned cost = count(1);
        CHECK(cost > 0 && cost <= bound && count(3) == 0);
        if (cost > max_next) max_next = cost;
        total += cost;
        CHECK(rc == (i != n));
        if (rc > 0) {
            CHECK(e.name_bytes == 8 && equal(name, expected, 8));
            cookie = e.next_cookie;
        }
    }
    unsigned warm[] = {max_hit, max_miss, max_next, total};
    sample(ext4 ? "M23 warm ext4 hit miss successor total" :
                  "M23 warm ramfs hit miss successor total", n, warm, 4);
    close_file(d);
    CHECK(PATH(35, "/", 0) == 0);
    if (!ext4) {
        for (unsigned i = 0; i < n; ++i) {
            char path[] = "/scale/n0000000";
            name_for(path + 7, i * 2);
            CHECK(path_call(34, path, sizeof(path) - 1, 0) == 0);
        }
        CHECK(PATH(34, "/scale", 1) == 0);
    }
}

static void corrupt(char mode) {
    if (mode == 'e') {
        int64_t h = OPEN("/mount/disk/fragment", 0, 1);
        CHECK(h > 0);
        char bytes[8];
        CHECK(read_at(h, bytes, sizeof(bytes), 0) == -5);
        close_file(h);
    } else {
        int64_t d = OPEN("/mount/disk/badlate", 2, 4);
        CHECK(d > 0);
        gultall_fs_entry e = {1, 2, 3, 4};
        const char sentinel[16] = "unchanged";
        char name[16] = "unchanged";
        for (int i = 0; i < 2; ++i) {
            CHECK(next(d, 2, name, sizeof(name), &e) == -5);
            CHECK(equal(name, sentinel, sizeof(name)));
            CHECK(e.inode == 1 && e.kind == 2 && e.name_bytes == 3 && e.next_cookie == 4);
            CHECK(OPEN("/mount/disk/badlate/z0000000", 0, 1) == -5);
        }
        if (mode == 'a') CHECK(OPEN("/mount/disk/badlate/z0000499", 0, 1) == -5);
        close_file(d);
    }
    int64_t sibling = OPEN("/mount/disk/data", 0, 1);
    CHECK(sibling > 0);
    char byte;
    CHECK(read_at(sibling, &byte, 1, 0) == 1 && byte == 'A');
    close_file(sibling);
    REPORT("M23 descendant corruption and readable sibling PASS\n");
    if (mode == 'a') REPORT("M23 EA_INODE rejected with directory rollback PASS\n");
}

static unsigned journal_writers_ready;

static int64_t rename_at(const char *old_path, uint64_t old_len, const char *new_path, uint64_t new_len) {
    gultall_fs_rename_desc rename = {56, 1, 0, PTR(old_path), old_len, PTR(new_path), new_len};
    return gultall_fs_rename(PTR(&rename));
}
#define RENAME(old, new) rename_at(old, sizeof(old) - 1, new, sizeof(new) - 1)

static void journal_links(void) {
    static const char allocated[] = "/mount/disk/right/extent-link";
    static const char link[] = "/mount/disk/right/link";
    static const char moved[] = "/mount/disk/left/moved-link";
    static const char target[] =
        "././././././././././././././././././././././././././././after";
    static const char invalid[] = {'a', 0, 'b'};
    gultall_fs_symlink_desc d = {56, 1, 0, PTR(invalid), sizeof invalid, PTR(allocated), sizeof allocated - 1};
    CHECK(gultall_fs_symlink(PTR(&d)) == -22);
    d.target = 1;
    CHECK(gultall_fs_symlink(PTR(&d)) == -14);
    d.target = PTR(target);
    d.target_bytes = 4096;
    CHECK(gultall_fs_symlink(PTR(&d)) == -36);
    d.target_bytes = sizeof target - 1;
    CHECK(T(4, 0) == 0);
    CHECK(gultall_fs_symlink(PTR(&d)) == -12);
    CHECK(OPEN(allocated, 0, GULTALL_FS_READ) == -2);
    CHECK(gultall_fs_symlink(PTR(&d)) == 0);
    d.target = PTR("after");
    d.target_bytes = 5;
    d.path = PTR(link);
    d.path_bytes = sizeof link - 1;
    CHECK(gultall_fs_symlink(PTR(&d)) == 0);
    int64_t h = OPEN(link, 0, GULTALL_FS_READ);
    CHECK(h > 0);
    CHECK(RENAME(link, moved) == 0);
    CHECK(OPEN(moved, 0, GULTALL_FS_READ) == -2);
    CHECK(RENAME(moved, allocated) == 0);
    CHECK(PATH(34, allocated, 0) == 0);
    char byte;
    CHECK(read_at(h, &byte, 1, 0) == 1 && byte == 'J');
    close_file(h);
    h = OPEN("/mount/disk/right/after", 0, GULTALL_FS_READ);
    CHECK(h > 0);
    close_file(h);
    REPORT("M28a descriptor faults, link allocation rollback and rename PASS\n");
}

static void journal_directory_rename(void) {
    static const char source[] = "/mount/disk/left/directory-test";
    static const char target[] = "/mount/disk/right/directory-test";
    static const char file[] = "/mount/disk/right/after";
    gultall_fs_rename_desc rename = {
        sizeof rename, 1, GULTALL_FS_RENAME_SOURCE_DIRECTORY,
        PTR(file), sizeof file - 1, PTR(file), sizeof file - 1
    };
    CHECK(gultall_fs_rename(PTR(&rename)) == -20);
    rename.flags = GULTALL_FS_RENAME_SOURCE_DIRECTORY << 1;
    CHECK(gultall_fs_rename(PTR(&rename)) == -95);
    CHECK(PATH(28, source, 0) == 0);
    rename.flags = GULTALL_FS_RENAME_SOURCE_DIRECTORY;
    rename.old_path = PTR(source);
    rename.old_path_bytes = sizeof source - 1;
    rename.new_path = PTR(target);
    rename.new_path_bytes = sizeof target - 1;
    CHECK(gultall_fs_rename(PTR(&rename)) == 0);
    CHECK(OPEN(source, GULTALL_FS_DIRECTORY, GULTALL_FS_METADATA) == -2);
    CHECK(PATH(34, target, 1) == 0);
    REPORT("M31b native source-directory rename and flags PASS\n");
}

THREAD_ENTRY(journal_writer) {
    uint64_t offset = argument;
    int64_t h = offset == 0 ? OPEN("/mount/disk/right/after", 0, GULTALL_FS_WRITE) :
                              OPEN("/mount/disk/alias", 0, GULTALL_FS_WRITE);
    CHECK(h > 0);
    __atomic_add_fetch(&journal_writers_ready, 1, __ATOMIC_RELEASE);
    uint64_t start = gultall_monotonic_time();
    while (__atomic_load_n(&journal_writers_ready, __ATOMIC_ACQUIRE) < 2) {
        CHECK(gultall_monotonic_time() - start < 2000000000);
        pause_cpu();
    }
    char letter = offset == 0 ? 'J' : 'K';
    gultall_fs_io_desc write = {56, 1, 0, h, PTR(&letter), 1, offset};
    CHECK(gultall_fs_write(PTR(&write)) == 1);
    close_file(h);
    return 0;
}

static void write_windows(const char *path, uint64_t path_bytes) {
    static char input[8192], output[8192];
    const uint64_t commits = 6; /* Work::WriteCommit */
    int64_t file = open_file(path, path_bytes, GULTALL_FS_CREATE | GULTALL_FS_SYNC,
                             GULTALL_FS_READ | GULTALL_FS_WRITE | GULTALL_FS_METADATA);
    CHECK(file > 0);
    for (unsigned i = 0; i < sizeof input; ++i) input[i] = (char)(i % 251);
    gultall_fs_io_desc io = {56, 1, 0, file, PTR(input), sizeof input, 0};

    CHECK(T(5, 0) == 0 && gultall_fs_write(PTR(&io)) == sizeof input);
    CHECK(T(6, commits) == 1 && T(7, 0) == 0);
    CHECK(read_at(file, output, sizeof output, 0) == sizeof output);
    CHECK(equal(input, output, sizeof output));

    io.offset = 4096 - 129;
    io.bytes = 4096;
    CHECK(T(5, 0) == 0 && gultall_fs_write(PTR(&io)) == 4096);
    CHECK(T(6, commits) == 1 && T(7, 0) == 0);
    CHECK(read_at(file, output, sizeof output, 0) == sizeof output);
    CHECK(equal(input, output, io.offset));
    CHECK(equal(input, output + io.offset, io.bytes));
    unsigned end = io.offset + io.bytes;
    CHECK(equal(input + end, output + end, sizeof output - end));

    int64_t page = gultall_allocate(0, 4096, 3);
    CHECK(page > 0 && gultall_reserve(4096) == page + 4096);
    char *tail = (void *)(page + 4096 - 768);
    for (unsigned i = 0; i < 768; ++i) tail[i] = 'Z';
    io.offset = 0;
    io.buffer = PTR(tail);
    CHECK(T(5, 0) == 0 && gultall_fs_write(PTR(&io)) == 512);
    CHECK(T(6, commits) == 1 && T(7, 0) == 0);
    CHECK(read_at(file, output, 768, 0) == 768);
    CHECK(equal(output, tail, 512) && equal(output + 512, input + 512, 256));
    io.buffer = page + 4096;
    CHECK(gultall_fs_write(PTR(&io)) == -14 && metadata(file).bytes == sizeof input);
    CHECK(gultall_release(page + 4096, 4096) == 0 && gultall_release(page, 4096) == 0);

    io.buffer = PTR(input);
    CHECK(T(5, 0) == 0 && T(12, 0) == 0 && gultall_fs_write(PTR(&io)) == 4096);
    CHECK(T(6, commits) == 8 && T(7, 0) == 0);
    CHECK(read_at(file, output, 4096, 0) == 4096 && equal(output, input, 4096));

    int64_t append = open_file(path, path_bytes, GULTALL_FS_APPEND | GULTALL_FS_SYNC, GULTALL_FS_WRITE);
    CHECK(append > 0);
    io.handle = append;
    CHECK(T(5, 0) == 0 && gultall_fs_write(PTR(&io)) == 4096);
    CHECK(T(6, commits) == 1 && T(7, 0) == 0);
    CHECK(metadata(file).bytes == sizeof input + 4096);
    CHECK(read_at(file, output, 4096, sizeof input) == 4096 && equal(output, input, 4096));
    close_file(append);
    close_file(file);
    CHECK(path_call(34, path, path_bytes, 0) == 0);
    REPORT("FS006 native write windows, input faults, fallback and append PASS\n");
}

static void writeback(void) {
    static char input[65536], readback[65536];
    static const char path[] = "ext4-writeback";
    int64_t writer = OPEN("ext4-writeback", GULTALL_FS_CREATE, GULTALL_FS_WRITE);
    int64_t reader = OPEN("ext4-writeback", 0, GULTALL_FS_READ | GULTALL_FS_METADATA);
    CHECK(writer > 0 && reader > 0);
    CHECK(gultall_fsync((uint64_t)reader) == 0);
    for (unsigned i = 0; i < sizeof input; ++i) input[i] = (char)(i % 251);
    gultall_fs_io_desc io = {56, 1, 0, writer, PTR(input), 256, 0};
    for (unsigned offset = 0; offset < sizeof input; offset += 256) {
        io.offset = offset;
        io.buffer = PTR(input + offset);
        CHECK(gultall_fs_write(PTR(&io)) == 256);
    }
    CHECK(metadata(reader).bytes == sizeof input);
    CHECK(read_at(reader, readback, sizeof readback, 0) == sizeof readback);
    CHECK(equal(input, readback, sizeof input));
    CHECK(gultall_fsync((uint64_t)writer) == 0);
    close_file(writer);

    writer = open_file(path, sizeof path - 1, GULTALL_FS_SYNC, GULTALL_FS_WRITE);
    CHECK(writer > 0);
    input[4096] = 'S';
    io.handle = writer;
    io.offset = 4096;
    io.buffer = PTR(input + 4096);
    io.bytes = 1;
    CHECK(gultall_fs_write(PTR(&io)) == 1);
    close_file(writer);
    CHECK(read_at(reader, readback, sizeof readback, 0) == sizeof readback);
    CHECK(equal(input, readback, sizeof input));
    close_file(reader);

    writer = OPEN("ext4-background", GULTALL_FS_CREATE, GULTALL_FS_WRITE);
    CHECK(writer > 0);
    io.handle = writer;
    io.offset = 0;
    io.buffer = PTR(input);
    io.bytes = sizeof input;
    CHECK(gultall_fs_write(PTR(&io)) == sizeof input);
    close_file(writer);
    CHECK(T(14, 0) == 0);
    REPORT("ext4 buffered visibility and sync handles PASS\n");
}

static void writeback_retry(unsigned background) {
    static const char foreground_path[] = "ext4-retry";
    static const char background_path[] = "ext4-worker-retry";
    const char *path = background ? background_path : foreground_path;
    uint64_t bytes = background ? sizeof background_path - 1 : sizeof foreground_path - 1;
    int64_t writer = open_file(path, bytes, GULTALL_FS_CREATE, GULTALL_FS_WRITE);
    int64_t reader = open_file(path, bytes, 0, GULTALL_FS_READ | GULTALL_FS_METADATA);
    char input[] = "retry accepted data";
    char output[sizeof input];
    CHECK(writer > 0 && reader > 0 && gultall_fsync((uint64_t)writer) == 0);
    gultall_fs_io_desc io = {56, 1, 0, writer, PTR(input), sizeof input, 0};
    if (background) CHECK(T(17, 0) == 0);
    CHECK(gultall_fs_write(PTR(&io)) == sizeof input);
    if (background) {
        // Leave the worker responsible for both attempts. No foreground fsync
        // or shell command should drain the batch before offline inspection.
        (void)gultall_raw(64, 60000000000, 0, 0);
        CHECK(0);
    }
    CHECK(T(11, 0) == 0 && gultall_fsync((uint64_t)writer) == -12);
    CHECK(metadata(reader).bytes == sizeof input);
    CHECK(read_at(reader, output, sizeof output, 0) == sizeof output);
    CHECK(equal(input, output, sizeof input));
    CHECK(gultall_fsync((uint64_t)writer) == 0);
    close_file(reader);
    close_file(writer);
    CHECK(T(18, 0) == 0);
}

static void sync_open_combinations(void) {
    static const char path[] = "ext4-sync-flags";
    uint64_t sync = GULTALL_FS_SYNC;
    uint64_t create = GULTALL_FS_CREATE_OR_OPEN;
    uint64_t hosted = GULTALL_FS_HOSTED_CURSOR;
    uint64_t write = GULTALL_FS_WRITE;
    const uint64_t allowed[] = {create | sync, create | sync | GULTALL_FS_APPEND,
                                create | sync | hosted, sync | hosted};
    for (unsigned i = 0; i < sizeof allowed / sizeof allowed[0]; ++i) {
        int64_t file = OPEN("ext4-sync-flags", allowed[i], write);
        CHECK(file > 0);
        char value = 'S';
        uint64_t flags = (allowed[i] & hosted) ? GULTALL_FS_IO_CURSOR : 0;
        gultall_fs_io_desc io = {56, 1, flags, file, PTR(&value), 1, 0};
        CHECK(T(5, 0) == 0 && gultall_fs_write(PTR(&io)) == 1);
        CHECK(T(6, 7) > 0 && T(7, 0) == 0);
        close_file(file);
    }
    CHECK(OPEN("ext4-sync-flags", create | sync, GULTALL_FS_READ) == -22);
    CHECK(OPEN("ext4-sync-flags", hosted | sync, GULTALL_FS_READ) == -22);
    CHECK(OPEN("ext4-sync-flags", create | sync | GULTALL_FS_DIRECTORY, write) == -22);
    CHECK(OPEN("ext4-sync-flags", hosted | sync | GULTALL_FS_DIRECTORY, write) == -22);
    CHECK(OPEN("ext4-sync-flags", create | sync, write | GULTALL_FS_CONTROL) == -22);
    CHECK(OPEN("ext4-sync-flags", create | sync | GULTALL_FS_CREATE, write) == -22);
    gultall_fs_open_hosted_desc v6 = {
        {56, 6, hosted | sync, PTR(path), sizeof path - 1, write}, 0
    };
    CHECK(gultall_fs_open(PTR(&v6)) == -22);
    v6.base.flags |= create;
    CHECK(gultall_fs_open(PTR(&v6)) == -22);
    CHECK(T(18, 1) == 0);
}

static void writeback_error(void) {
    static char input[4096];
    for (unsigned i = 0; i < sizeof input; ++i) input[i] = (char)(i % 251);
    int64_t writer = OPEN("ext4-delayed-error", GULTALL_FS_CREATE, GULTALL_FS_WRITE);
    CHECK(writer > 0 && gultall_fsync((uint64_t)writer) == 0);
    gultall_fs_io_desc io = {56, 1, 0, writer, PTR(input), sizeof input, 0};
    CHECK(T(19, 1) == 0 && gultall_fs_write(PTR(&io)) == sizeof input);
    CHECK(gultall_fsync((uint64_t)writer) == 0);
    CHECK(T(13, 0) == 0 && T(19, 0) == 0);
    int64_t result = 0;
    for (unsigned retry = 0; retry < 100 && result == 0; ++retry) {
        (void)gultall_raw(64, 10000000, 0, 0);
        result = gultall_fsync((uint64_t)writer);
    }
    CHECK(result == -5);
    CHECK(gultall_fs_write(PTR(&io)) == -5);
    close_file(writer);
    CHECK(T(14, 1) == 0);
    REPORT("ext4 delayed writeback error PASS\n");
}

static void rolling_write(unsigned synchronous_open) {
    static char block[4096];
    CHECK(T(19, 1) == 0);
    uint64_t flags = GULTALL_FS_CREATE | (synchronous_open ? GULTALL_FS_SYNC : 0);
    int64_t writer = OPEN("m42e-recovered", flags, GULTALL_FS_WRITE);
    CHECK(writer > 0);
    gultall_fs_io_desc io = {56, 1, 0, writer, PTR(block), sizeof block, 0};
    for (unsigned pass = 0; pass < 2; ++pass) {
        for (unsigned i = 0; i < sizeof block; ++i) block[i] = (char)((i + 17 * pass) % 251);
        CHECK(gultall_fs_write(PTR(&io)) == sizeof block);
        if (!synchronous_open) CHECK(gultall_fsync((uint64_t)writer) == 0);
    }
    close_file(writer);
    CHECK(T(20, synchronous_open) == 0);
}

static char *append_str(char *dst, const char *s) {
    while (*s) *dst++ = *s++;
    return dst;
}

static char *append_u64(char *dst, uint64_t value) {
    char digits[24];
    unsigned len = 0;
    do {
        digits[len++] = (char)('0' + (value % 10));
        value /= 10;
    } while (value);
    while (len) *dst++ = digits[--len];
    return dst;
}

static void emit_event_line(const char *tag, unsigned op, uint64_t dt,
                            uint64_t dw, uint64_t df, uint64_t dc, uint64_t dr) {
    char line[160];
    char *p = append_str(line, tag);
    *p++ = ','; p = append_u64(p, op);
    *p++ = ','; p = append_u64(p, dt);
    *p++ = ','; p = append_u64(p, dw);
    *p++ = ','; p = append_u64(p, df);
    *p++ = ','; p = append_u64(p, dc);
    *p++ = ','; p = append_u64(p, dr);
    *p++ = '\n';
    CHECK(gultall_stdout_write(line, (uint64_t)(p - line)) == (int64_t)(p - line));
}

static void log_pressure(void) {
    static char block[4096], verify_buf[4096];
    CHECK(T(19, 1) == 0);
    CHECK(T(23, 0) == 0);
    int64_t file = OPEN("m42e-pressure", GULTALL_FS_CREATE | GULTALL_FS_SYNC,
                        GULTALL_FS_READ | GULTALL_FS_WRITE);
    CHECK(file > 0);
    uint64_t prev_c = (uint64_t)T(23, 1), prev_r = (uint64_t)T(23, 2);
    uint64_t prev_w = (uint64_t)T(23, 3), prev_f = (uint64_t)T(23, 4);
    unsigned ops = 0;
    for (unsigned op = 0; op < 260; ++op) {
        for (unsigned i = 0; i < sizeof block; ++i) block[i] = (char)((i + op * 13) % 251);
        gultall_fs_io_desc io = {56, 1, 0, file, PTR(block), sizeof block, (uint64_t)op * sizeof block};
        uint64_t start = gultall_monotonic_time();
        CHECK(gultall_fs_write(PTR(&io)) == sizeof block);
        uint64_t dt = gultall_monotonic_time() - start;
        uint64_t cur_c = (uint64_t)T(23, 1), cur_r = (uint64_t)T(23, 2);
        uint64_t cur_w = (uint64_t)T(23, 3), cur_f = (uint64_t)T(23, 4);
        emit_event_line("pressure", op, dt, cur_w - prev_w, cur_f - prev_f,
                        cur_c - prev_c, cur_r - prev_r);
        prev_c = cur_c; prev_r = cur_r; prev_w = cur_w; prev_f = cur_f;
        ops = op + 1;
        if (cur_c >= 2 && cur_r >= 1 && ops >= 80) break;
    }
    CHECK(prev_c > 0 && prev_r > 0);
    CHECK(T(19, 0) == 0);
    for (unsigned op = 0; op < ops; ++op) {
        for (unsigned i = 0; i < sizeof block; ++i) block[i] = (char)((i + op * 13) % 251);
        CHECK(read_at(file, verify_buf, sizeof verify_buf, (uint64_t)op * sizeof block) == sizeof verify_buf);
        CHECK(equal(block, verify_buf, sizeof block));
    }
    close_file(file);
    CHECK(PATH(34, "m42e-pressure", 0) == 0);
    CHECK(T(24, 0) == 0);
}

static void journal_fault(unsigned kind) {
    static char block[4096];
    if (kind == 3) {
        CHECK(T(19, 1) == 0);
        int64_t file = OPEN("m42e-retire", GULTALL_FS_CREATE | GULTALL_FS_SYNC,
                            GULTALL_FS_WRITE);
        CHECK(file > 0);
        gultall_fs_io_desc io = {56, 1, 0, file, PTR(block), sizeof block, 0};
        for (unsigned i = 0; i < sizeof block; ++i) block[i] = (char)(i % 251);
        CHECK(gultall_fs_write(PTR(&io)) == sizeof block);
        for (unsigned i = 0; i < sizeof block; ++i) block[i] = (char)((i + 29) % 251);
        CHECK(gultall_fs_write(PTR(&io)) == sizeof block);
        close_file(file);
        CHECK(T(22, 3) == 0);
        CHECK(T(19, 0) == 0);
        (void)gultall_raw(64, 10000000000ULL, 0, 0);
        CHECK(0);
    }
    int64_t file = OPEN("m42e-fault", GULTALL_FS_CREATE | GULTALL_FS_SYNC,
                        GULTALL_FS_WRITE);
    CHECK(file > 0);
    gultall_fs_io_desc io = {56, 1, 0, file, PTR(block), sizeof block, 0};
    for (unsigned i = 0; i < sizeof block; ++i) block[i] = (char)(i % 251);
    CHECK(gultall_fs_write(PTR(&io)) == sizeof block);
    CHECK(T(22, kind) == 0);
    for (unsigned i = 0; i < sizeof block; ++i) block[i] = (char)((i + 37) % 251);
    CHECK(gultall_fs_write(PTR(&io)) == -5);
    CHECK(gultall_fs_write(PTR(&io)) == -5);
    close_file(file);
    CHECK(T(24, kind) == 0);
}

static void batch_attrib(unsigned unbatched) {
    static char block[4096], verify_buf[4096];
    CHECK(T(21, unbatched) == 0);
    CHECK(T(23, 0) == 0);
    int64_t file = OPEN("m42e-attrib", GULTALL_FS_CREATE | GULTALL_FS_SYNC,
                        GULTALL_FS_READ | GULTALL_FS_WRITE);
    CHECK(file > 0);
    uint64_t prev_c = (uint64_t)T(23, 1), prev_r = (uint64_t)T(23, 2);
    uint64_t prev_w = (uint64_t)T(23, 3), prev_f = (uint64_t)T(23, 4);
    const char *growth_tag = unbatched ? "unbatched,growth" : "batched,growth";
    for (unsigned op = 0; op < 64; ++op) {
        for (unsigned i = 0; i < sizeof block; ++i) block[i] = (char)((i + op * 7) % 251);
        gultall_fs_io_desc io = {56, 1, 0, file, PTR(block), sizeof block, (uint64_t)op * sizeof block};
        uint64_t start = gultall_monotonic_time();
        CHECK(gultall_fs_write(PTR(&io)) == sizeof block);
        uint64_t dt = gultall_monotonic_time() - start;
        uint64_t cur_c = (uint64_t)T(23, 1), cur_r = (uint64_t)T(23, 2);
        uint64_t cur_w = (uint64_t)T(23, 3), cur_f = (uint64_t)T(23, 4);
        emit_event_line(growth_tag, op, dt, cur_w - prev_w, cur_f - prev_f,
                        cur_c - prev_c, cur_r - prev_r);
        prev_c = cur_c; prev_r = cur_r; prev_w = cur_w; prev_f = cur_f;
    }
    const char *over_tag = unbatched ? "unbatched,overwrite" : "batched,overwrite";
    for (unsigned op = 0; op < 64; ++op) {
        unsigned idx = (op * 37 + 11) & 63;
        for (unsigned i = 0; i < sizeof block; ++i) block[i] = (char)((i + idx * 19 + 5) % 251);
        gultall_fs_io_desc io = {56, 1, 0, file, PTR(block), sizeof block, (uint64_t)idx * sizeof block};
        uint64_t start = gultall_monotonic_time();
        CHECK(gultall_fs_write(PTR(&io)) == sizeof block);
        uint64_t dt = gultall_monotonic_time() - start;
        uint64_t cur_c = (uint64_t)T(23, 1), cur_r = (uint64_t)T(23, 2);
        uint64_t cur_w = (uint64_t)T(23, 3), cur_f = (uint64_t)T(23, 4);
        emit_event_line(over_tag, op, dt, cur_w - prev_w, cur_f - prev_f,
                        cur_c - prev_c, cur_r - prev_r);
        prev_c = cur_c; prev_r = cur_r; prev_w = cur_w; prev_f = cur_f;
    }
    for (unsigned idx = 0; idx < 64; ++idx) {
        for (unsigned i = 0; i < sizeof block; ++i) block[i] = (char)((i + idx * 19 + 5) % 251);
        CHECK(read_at(file, verify_buf, sizeof verify_buf, (uint64_t)idx * sizeof block) == sizeof verify_buf);
        CHECK(equal(block, verify_buf, sizeof block));
    }
    close_file(file);
    CHECK(PATH(34, "m42e-attrib", 0) == 0);
    CHECK(T(21, 0) == 0);
    CHECK(T(24, 3) == 0);
}

static void durable_write(const char *kind, const char *cut) {
    unsigned overwrite = kind[0] == '1';
    CHECK((kind[0] == '0' || overwrite) && kind[1] == 0);
    static char input[4096];
    int64_t file = OPEN("ext4-durable-cut", GULTALL_FS_CREATE | GULTALL_FS_SYNC,
                       GULTALL_FS_WRITE);
    CHECK(file > 0);
    gultall_fs_io_desc io = {56, 1, 0, file, PTR(input), sizeof input, 0};
    if (overwrite) {
        for (unsigned i = 0; i < sizeof input; ++i) input[i] = 'O';
        CHECK(gultall_fs_write(PTR(&io)) == sizeof input);
    }
    for (unsigned i = 0; i < sizeof input; ++i) input[i] = (char)(i % 251);
    if (cut) {
        CHECK(cut[0] >= '0' && cut[0] <= '5' && cut[1] == 0);
        // Let the background worker finish checkpointing the create/setup
        // transaction so the superblock cut triggers on the write under test.
        (void)gultall_raw(64, 150000000, 0, 0);
        CHECK(T(15, cut[0] - '0') == 0);
        CHECK(gultall_fs_write(PTR(&io)) == sizeof input);
        close_file(file);
        return;
    }
    CHECK(T(5, 0) == 0 && gultall_fs_write(PTR(&io)) == sizeof input);
    int64_t flushes = T(6, 7);
    CHECK(flushes >= 2 && flushes <= 3 && T(7, 0) == 0);
    close_file(file);
    CHECK(PATH(34, "ext4-durable-cut", 0) == 0);
    CHECK(T(16, 0) == 0);
}

static void disk_full(int64_t file) {
    CHECK(file > 0);
    static char block[4096];
    gultall_fs_io_desc io = {56, 1, 0, file, PTR(block), 1, 4096};
    CHECK(gultall_fs_write(PTR(&io)) == -28);
    io.bytes = sizeof block;
    CHECK(gultall_fs_write(PTR(&io)) == -28);
    CHECK(read_at(file, block, 1, 0) == 0);
    close_file(file);
    REPORT("M24 disk-full write rolled back PASS\n");
}

static void journal_write(void) {
    int64_t writable = OPEN("/mount/disk/right/after", 0, GULTALL_FS_WRITE);
    int64_t alias = OPEN("/mount/disk/alias", 0, GULTALL_FS_READ);
    CHECK(writable > 0 && alias > 0);
    char input[] = "modify";
    char output[21] = {0};
    gultall_fs_io_desc write = {56, 1, 0, writable, PTR(input), 6, 8};
    CHECK(read_at(alias, output, sizeof(output), 0) == 21);
    CHECK(equal(output, "journal replay check\n", 21));
    CHECK(gultall_fs_write(PTR(&write)) == 6);
    CHECK(read_at(alias, output, sizeof(output), 0) == 21);
    CHECK(equal(output, "journal modify check\n", 21));
    uint64_t first = spawn(journal_writer_entry, 0);
    uint64_t second = spawn(journal_writer_entry, 1);
    join_peer(first);
    join_peer(second);
    CHECK(read_at(alias, output, sizeof(output), 0) == 21);
    CHECK(equal(output, "JKurnal modify check\n", 21));
    close_file(alias);
    close_file(writable);
    writable = OPEN("/mount/disk/growth", 0, GULTALL_FS_WRITE | GULTALL_FS_TRUNCATE);
    alias = OPEN("/mount/disk/growthalias", 0, GULTALL_FS_READ | GULTALL_FS_METADATA);
    CHECK(writable > 0 && alias > 0 && metadata(alias).bytes == 5);
    char value = 'G';
    write = (gultall_fs_io_desc){56, 1, 0, writable, PTR(&value), 1, 100};
    CHECK(gultall_fs_write(PTR(&write)) == 1 && metadata(alias).bytes == 101);
    CHECK(read_at(alias, output, sizeof(output), 5) == 21);
    for (unsigned i = 0; i < sizeof(output); ++i) CHECK(output[i] == 0);
    write.offset = 3 * 4096 + 4;
    CHECK(gultall_fs_write(PTR(&write)) == 1);
    for (unsigned block = 7; block <= 21; block += 2) {
        write.offset = block * 4096;
        CHECK(gultall_fs_write(PTR(&write)) == 1);
        CHECK(read_at(alias, output, 1, write.offset) == 1 && output[0] == value);
    }
    CHECK(metadata(alias).bytes == 21 * 4096 + 1);
    CHECK(read_at(alias, output, 2, 20 * 4096) == 2 && output[0] == 0 && output[1] == 0);
    gultall_fs_truncate_desc resize = {40, 1, 0, writable, 5};
    CHECK(T(9, 1) == 0);
    CHECK(gultall_fs_truncate(PTR(&resize)) == 0 && metadata(alias).bytes == 5);
    CHECK(T(9, 0) == 0);
    CHECK(read_at(alias, output, sizeof(output), 5) == 0);
    resize.bytes = 21 * 4096 + 1;
    CHECK(gultall_fs_truncate(PTR(&resize)) == 0 && metadata(alias).bytes == resize.bytes);
    CHECK(read_at(alias, output, sizeof(output), 5) == 21);
    for (unsigned i = 0; i < sizeof(output); ++i) CHECK(output[i] == 0);
    CHECK(read_at(alias, output, 1, 21 * 4096) == 1 && output[0] == 0);
    close_file(alias);
    close_file(writable);
    CHECK(T(10, 12) == 0);
    int64_t failed_create = PATH(28, "/mount/disk/created", 0);
    CHECK(T(10, 0) == 0);
    CHECK(failed_create == -12);
    CHECK(OPEN("/mount/disk/created", GULTALL_FS_DIRECTORY, GULTALL_FS_ENUMERATE) == -2);
    CHECK(PATH(28, "/mount/disk/created", 0) == 0);
    CHECK(PATH(28, "/mount/disk/created", 0) == -17);
    writable = OPEN("/mount/disk/created/file", GULTALL_FS_CREATE, GULTALL_FS_WRITE);
    CHECK(writable > 0);
    CHECK(OPEN("/mount/disk/created/file", GULTALL_FS_CREATE, GULTALL_FS_WRITE) == -17);
    char created[] = "guest created\n";
    write = (gultall_fs_io_desc){56, 1, 0, writable, PTR(created), sizeof(created) - 1, 0};
    CHECK(gultall_fs_write(PTR(&write)) == (int64_t)sizeof(created) - 1);
    close_file(writable);
    for (unsigned i = 0; i < 20; ++i) {
        const volatile char prefix[] = "/mount/disk/created/";
        char path[251];
        for (unsigned j = 0; j < 20; ++j) path[j] = prefix[j];
        for (unsigned j = 20; j < 250; ++j) path[j] = 'v';
        path[20] = 'a' + i;
        path[250] = 0;
        int64_t entry = OPEN(path, GULTALL_FS_CREATE, GULTALL_FS_WRITE);
        CHECK(entry > 0);
        close_file(entry);
    }
    int64_t file = OPEN("/mount/disk/created/file", 0, GULTALL_FS_READ);
    CHECK(file > 0);
    CHECK(read_at(file, output, sizeof(output), 0) == (int64_t)sizeof(created) - 1);
    CHECK(equal(output, created, sizeof(created) - 1));
    CHECK(RENAME("/mount/disk/created/file", "/also-file") == -18);
    CHECK(RENAME("/mount/disk/created/file", "/mount/disk/right/moved") == 0);
    CHECK(OPEN("/mount/disk/created/file", 0, GULTALL_FS_READ) == -2);
    int64_t replaced = OPEN("/mount/disk/created/replacement", GULTALL_FS_CREATE,
                            GULTALL_FS_READ | GULTALL_FS_WRITE);
    CHECK(replaced > 0);
    char former = 'X';
    write = (gultall_fs_io_desc){56, 1, 0, replaced, PTR(&former), 1, 0};
    CHECK(gultall_fs_write(PTR(&write)) == 1);
    CHECK(RENAME("/mount/disk/right/moved", "/mount/disk/created/replacement") == 0);
    CHECK(read_at(replaced, output, sizeof(output), 0) == 1 && output[0] == former);
    CHECK(read_at(file, output, sizeof(output), 0) == (int64_t)sizeof(created) - 1);
    CHECK(equal(output, created, sizeof(created) - 1));
    close_file(replaced);
    close_file(file);
    CHECK(PATH(28, "/mount/disk/left/nested", 0) == 0);
    CHECK(RENAME("/mount/disk/left", "/mount/disk/left/nested/loop") == -22);
    CHECK(PATH(35, "/mount/disk/left/nested", 0) == 0);
    CHECK(RENAME("/mount/disk/left/nested", "/mount/disk/right/moveddir") == 0);
    CHECK(RENAME("old", "/mount/disk/right/moveddir/new") == -2);
    CHECK(RENAME("/mount/disk/right/moveddir/old", "new") == -2);
    gultall_fs_buffer_desc cwd = {40, 1, 0, PTR(output), sizeof(output)};
    CHECK(gultall_fs_getcwd(PTR(&cwd)) == -2);
    CHECK(PATH(35, "/mount/disk/right/moveddir/..", 0) == 0);
    CHECK(gultall_fs_getcwd(PTR(&cwd)) == 17 && equal(output, "/mount/disk/right", 17));
    CHECK(PATH(35, "/", 0) == 0);
    CHECK(PATH(28, "/mount/disk/left/destdir", 0) == 0);
    int64_t old_directory = OPEN("/mount/disk/left/destdir", GULTALL_FS_DIRECTORY,
                                 GULTALL_FS_ENUMERATE | GULTALL_FS_METADATA);
    CHECK(old_directory > 0);
    uint64_t old_directory_inode = metadata(old_directory).inode;
    CHECK(RENAME("/mount/disk/right/moveddir", "/mount/disk/left/destdir") == 0);
    int64_t new_directory = OPEN("/mount/disk/left/destdir", GULTALL_FS_DIRECTORY, GULTALL_FS_METADATA);
    CHECK(new_directory > 0 && metadata(new_directory).inode != old_directory_inode);
    CHECK(metadata(old_directory).inode == old_directory_inode);
    close_file(new_directory);
    close_file(old_directory);
    CHECK(PATH(34, "/mount/disk/created", GULTALL_FS_REMOVE_DIRECTORY) == -39);
    file = OPEN("/mount/disk/created/trash", GULTALL_FS_CREATE, GULTALL_FS_READ | GULTALL_FS_WRITE);
    CHECK(file > 0);
    write = (gultall_fs_io_desc){56, 1, 0, file, PTR(created), sizeof(created) - 1, 0};
    CHECK(gultall_fs_write(PTR(&write)) == (int64_t)sizeof(created) - 1);
    CHECK(PATH(34, "/mount/disk/created/trash", 0) == 0);
    CHECK(OPEN("/mount/disk/created/trash", 0, GULTALL_FS_READ) == -2);
    CHECK(read_at(file, output, sizeof(output), 0) == (int64_t)sizeof(created) - 1);
    CHECK(equal(output, created, sizeof(created) - 1));
    write.offset = 4096;
    CHECK(gultall_fs_write(PTR(&write)) == (int64_t)sizeof(created) - 1);
    close_file(file);
    CHECK(PATH(28, "/mount/disk/created/empty", 0) == 0);
    int64_t directory = OPEN("/mount/disk/created/empty", GULTALL_FS_DIRECTORY, GULTALL_FS_ENUMERATE);
    CHECK(directory > 0);
    CHECK(PATH(34, "/mount/disk/created/empty", GULTALL_FS_REMOVE_DIRECTORY) == 0);
    gultall_fs_entry dot;
    CHECK(next(directory, 0, output, sizeof(output), &dot) == 1 && dot.name_bytes == 1);
    close_file(directory);
    journal_links();
    journal_directory_rename();
    REPORT("M24 native fs_write, concurrent alias updates and readback PASS\n");
}

int payload_main(const gultall_startup *startup) {
    const char *const *argv = (void *)startup->argv;
    CHECK(startup->argc >= 2);
    char mode = argv[1][0];
    if (mode == 'W') {
        static const char path[] = "/home/fs006-windows";
        write_windows(path, sizeof path - 1);
        return 0;
    }
    if (mode == 'F') {
        disk_full(OPEN("/home/fs006-full", 0, GULTALL_FS_READ | GULTALL_FS_WRITE));
        return 0;
    }
    if (mode == 'B') {
        static const char path[] = "ext4-windows";
        write_windows(path, sizeof path - 1);
        writeback();
        return 0;
    }
    if (mode == 'E') {
        writeback_error();
        return 0;
    }
    if (mode == 'R') {
        CHECK(startup->argc == 3 && (argv[2][0] == '0' || argv[2][0] == '1'));
        writeback_retry(argv[2][0] == '1');
        return 0;
    }
    if (mode == 'L') {
        CHECK(startup->argc == 3 && (argv[2][0] == '0' || argv[2][0] == '1') && argv[2][1] == 0);
        rolling_write(argv[2][0] == '1');
        return 0;
    }
    if (mode == 'P') {
        log_pressure();
        return 0;
    }
    if (mode == 'J') {
        CHECK(startup->argc == 3 && argv[2][0] >= '1' && argv[2][0] <= '3' && argv[2][1] == 0);
        journal_fault((unsigned)(argv[2][0] - '0'));
        return 0;
    }
    if (mode == 'A') {
        CHECK(startup->argc == 3 && (argv[2][0] == '0' || argv[2][0] == '1') && argv[2][1] == 0);
        batch_attrib(argv[2][0] == '1');
        return 0;
    }
    if (mode == 'Y') {
        sync_open_combinations();
        return 0;
    }
    if (mode == 'D') {
        CHECK(startup->argc == 3 || startup->argc == 4);
        durable_write(argv[2], startup->argc == 4 ? argv[3] : 0);
        return 0;
    }
    if (mode == 'I') {
        static char prefix[4096];
        for (unsigned i = 0; i < sizeof prefix; ++i) prefix[i] = (char)(i % 251);
        CHECK(gultall_stdout_write(prefix, sizeof prefix) == sizeof prefix);
        CHECK(T(14, 2) == 0);
        (void)gultall_raw(64, 60000000000, 0, 0);
        return 1;
    }
    if (mode == 'S') {
        CHECK(startup->argc == 3 && (argv[2][0] == '0' || argv[2][0] == '1'));
        static char bytes[8192];
        for (unsigned i = 0; i < sizeof bytes; ++i) bytes[i] = (char)(i % 251);
        CHECK(T(5, 0) == 0 && gultall_stdout_write(bytes, sizeof bytes) == sizeof bytes);
        CHECK(T(6, 6) <= argv[2][0] - '0' && T(7, 0) == 0);
        return 0;
    }
    if (mode == 'w') {
        int64_t scenario = T(8, 0);
        if (scenario == 22) {
            CHECK(RENAME("/mount/disk/right/after", "/mount/disk/right/durable") == 0);
            return 0;
        }
        if (scenario == 23) {
            int64_t held = OPEN("/mount/disk/right/after", 0, GULTALL_FS_READ);
            CHECK(held > 0);
            CHECK(PATH(34, "/mount/disk/alias", 0) == 0);
            CHECK(PATH(34, "/mount/disk/right/after", 0) == 0);
            char data;
            CHECK(read_at(held, &data, 1, 0) == 1 && data == 'j');
            REPORT("M24 unlinked inode remains open; awaiting power cut\n");
            for (;;) pause_cpu();
        }
        if (scenario == 24) {
            disk_full(OPEN("/mount/disk/fullprobe", GULTALL_FS_CREATE, GULTALL_FS_READ | GULTALL_FS_WRITE));
            return 0;
        }
        if (scenario == 25) {
            int64_t file = OPEN("/mount/disk/right/after", 0, GULTALL_FS_METADATA);
            CHECK(file > 0);
            CHECK(RENAME("/mount/disk/right/after", "/mount/disk/right/recovered") == -5);
            CHECK(OPEN("/mount/disk/right", GULTALL_FS_DIRECTORY, GULTALL_FS_ENUMERATE) == -5);
            gultall_fs_metadata metadata;
            gultall_fs_metadata_desc stat = {40, 1, 0, file, PTR(&metadata)};
            CHECK(gultall_fs_stat(PTR(&stat)) == -5);
            close_file(file);
            REPORT("M24 failed checkpoint blocks cached namespace PASS\n");
            return 0;
        }
        if (scenario == 26) {
            int64_t file = OPEN("/mount/disk/right/after", 0, GULTALL_FS_READ | GULTALL_FS_WRITE | GULTALL_FS_METADATA);
            CHECK(file > 0);
            char byte = 'X', output;
            gultall_fs_io_desc io = {56, 1, 0, file, PTR(&byte), 1, 0};
            gultall_fs_metadata metadata;
            gultall_fs_metadata_desc stat = {40, 1, 0, file, PTR(&metadata)};
            CHECK(T(10, 1) == 0);
            int64_t result = gultall_fs_stat(PTR(&stat));
            CHECK(T(10, 0) == 0 && result == -12);
            CHECK(T(11, 0) == 0);
            CHECK(gultall_fs_write(PTR(&io)) == -12);
            CHECK(read_at(file, &output, 1, 0) == 1 && output == 'j');
            CHECK(gultall_fs_stat(PTR(&stat)) == 0 && metadata.bytes == 21);
            CHECK(gultall_fs_write(PTR(&io)) == 1);
            CHECK(read_at(file, &output, 1, 0) == 1 && output == 'X');
            close_file(file);
            REPORT("M24 pre-submission ENOMEM keeps volume usable PASS\n");
            return 0;
        }
        if (scenario == 27 || scenario == 28) {
            CHECK(RENAME("/mount/disk/right/after", "/mount/disk/right/marker") == 0);
            return 0;
        }
        if (scenario == 29) {
            CHECK(OPEN("/mount/disk", GULTALL_FS_DIRECTORY, GULTALL_FS_ENUMERATE) == -2);
            REPORT("M24 512-byte write unit rejected PASS\n");
            return 0;
        }
        journal_write();
        return 0;
    }
    if (mode == 'k') canceled_reader();
    if (mode == 'x') {
        CHECK(OPEN("/mount/disk", 2, 4) == -2);
        REPORT("M23 optional mount absent PASS\n");
    } else if (mode == 'a' || mode == 'd' || mode == 'e') {
        corrupt(mode);
    } else {
        CHECK(startup->argc == 3);
        unsigned block = (unsigned)(argv[2][0] - '0') * 1024;
        basic(mode == 'r');
        sparse(block);
        read_windows(block);
        if (mode == 'f') {
            interlock(block);
            snapshot();
            cancellation();
            rollback();
            for (unsigned n = 64; n <= 512; n *= 2) {
                scaling(0, n);
                scaling(1, n);
            }
        }
    }
    REPORT("M23 probe complete PASS\n");
    return 0;
}
#endif
