#include "../lib/gultall_format.h"
#define PTR(p) ((uintptr_t)(p))
#define LEN(s) (sizeof(s)-1)
#define ADD(s,p) gultall_format_update(GULTALL_FORMAT_ADD,s,LEN(s),p,LEN(p))
#define REMOVE(s) gultall_format_update(GULTALL_FORMAT_REMOVE,s,LEN(s),NULL,0)
#define CHECK(expr) do { if (!(expr)) { \
    static const char msg[] = "format_probe failed: " #expr "\n"; \
    gultall_stderr_write(msg, LEN(msg)); return __LINE__; } } while (0)

static const char launcher[] = "/bin/format_probe";
static const char sample[] = "/home/Administrator/format-test";

static int equal(const char *a, const char *b) {
    while (*a && *a == *b) { ++a; ++b; }
    return *a == *b;
}

static int handler(const gultall_startup *s, const char **argv) {
    CHECK(equal(argv[0], launcher) && equal(argv[1], sample));
    CHECK(equal(argv[2], "") && equal(argv[3], "two words"));
    CHECK(gultall_expect_grants(s, 1, 1, 6));
    CHECK(gultall_mutex_lock(gultall_grant(s, 0)) == 0);
    CHECK(gultall_mutex_unlock(gultall_grant(s, 0)) == 0);
    char data[32];
    CHECK(gultall_stdin_read(data, 1) == 1 && data[0] == 'i');
    CHECK(gultall_format_read(0, data, sizeof data) == 12);
    data[12] = 0;
    CHECK(equal(data, "M48a sample\n"));
    CHECK(gultall_format_read(11, data, 2) == 1 && data[0] == '\n');
    CHECK(gultall_format_read(12, data, 1) == 0);
    CHECK(gultall_format_read(0, NULL, 1) == -14);
    CHECK(gultall_stdout_write("o", 1) == 1 && gultall_stderr_write("e", 1) == 1);
    return 48;
}

static int64_t transfer(uint64_t handle, char *byte, int write) {
    gultall_fs_io_desc io = {56, 1, 0, handle, PTR(byte), 1, 0};
    return write ? gultall_fs_write(PTR(&io)) : gultall_fs_read(PTR(&io));
}

int payload_main(const gultall_startup *s) {
    const char **argv = (void *)s->argv;
    if (s->argc == 4) return handler(s, argv);
    CHECK(gultall_format_read(0, NULL, 0) == -2);
    if (s->argc == 2 && equal(argv[1], "denied")) {
        CHECK(ADD("M48a", launcher) == -13 && REMOVE("M48a") == -13);
        static const char denied[] = "format_probe: denied PASS\n";
        return gultall_stdout_write(denied, LEN(denied)) != LEN(denied);
    }
    CHECK(ADD("", launcher) == -22 && ADD("M48a", "relative") == -22);
    CHECK(ADD("#!", launcher) == -22 && ADD("\177ELF", launcher) == -22);
    CHECK(ADD("123456789012345678901234567890123", launcher) == -22);
    CHECK(ADD("M48a", "/bin/invalid\0suffix") == -22);
    gultall_mutex_desc mutex = {32, 1, 0, 0};
    int64_t lock = gultall_mutex_create(PTR(&mutex));
    CHECK(lock > 0);
    gultall_attachment grant = {lock, 6};
    gultall_pipe_ends in, out, err;
    CHECK(!gultall_pipe_create(&in) && !gultall_pipe_create(&out) && !gultall_pipe_create(&err));
    gultall_arg args[] = {{PTR("discard"), 7}, {0, 0}, {PTR("two words"), 9}};
    gultall_spawn_streams_desc d = {
        .base.base = {sizeof d, 4, 0, PTR(sample), LEN(sample), PTR(args), 3, PTR(&grant), 1, 0, 0},
        .stdin_handle = in.read, .stdout_handle = out.write, .stderr_handle = err.write,
    };
    CHECK(gultall_process_spawn(PTR(&d)) == -8);
    CHECK(ADD("M48", "/bin/missing-m48") == 0);
    CHECK(gultall_process_spawn(PTR(&d)) == -2);
    CHECK(ADD("M48a", sample) == 0);
    CHECK(gultall_process_spawn(PTR(&d)) == -8);
    CHECK(REMOVE("M48a") == 0 && ADD("M48a", launcher) == 0);
    CHECK(ADD("M48a", sample) == -17);
    int64_t child = gultall_process_spawn(PTR(&d));
    CHECK(child > 0);
    CHECK(REMOVE("M48a") == 0 && gultall_process_spawn(PTR(&d)) == -2);
    CHECK(REMOVE("M48") == 0 && REMOVE("M48") == -2);
    CHECK(gultall_process_spawn(PTR(&d)) == -8);
    CHECK(!gultall_handle_close(in.read) && !gultall_handle_close(out.write) && !gultall_handle_close(err.write));
    // Release the handler only after the registered name and original
    // pathname have disappeared. It must read the admitted image.
    static const char moved[] = "/home/Administrator/format-moved";
    gultall_fs_rename_desc rename = {56, 1, 0, PTR(sample), LEN(sample), PTR(moved), LEN(moved)};
    CHECK(gultall_fs_rename(PTR(&rename)) == 0);
    char byte = 'i';
    CHECK(transfer(in.write, &byte, 1) == 1 && !gultall_handle_close(in.write));
    gultall_wait_result status;
    gultall_wait_desc wait = {64, 1, 0, PTR(&child), 1, 0, PTR(&status), 0};
    CHECK(!gultall_process_wait(PTR(&wait)) && status.kind == GULTALL_PROCESS_EXITED && status.status == 48);
    CHECK(transfer(out.read, &byte, 0) == 1 && byte == 'o');
    CHECK(transfer(err.read, &byte, 0) == 1 && byte == 'e');
    CHECK(!gultall_handle_close(out.read) && !gultall_handle_close(err.read));
    CHECK(!gultall_handle_close(child) && !gultall_handle_close(lock));
    static const char pass[] = "format_probe: PASS\n";
    return gultall_stdout_write(pass, LEN(pass)) != LEN(pass);
}
