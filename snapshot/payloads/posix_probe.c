#include "lib/posix/gultall_posix.h"
#include "lib/gultall.h"

#define CHECK(expression) do { if (!(expression)) return __LINE__; } while (0)

int payload_main(const gultall_startup *startup) {
    (void)startup;
    gultall_posix_file input = {0}, output = {0}, diagnostic = {0};
    gultall_posix_stat st;
    gultall_posix_child child = {0};
    gultall_posix_completion completion;
    char bytes[16];
    const char *args[] = {"cat", "-", "missing"};

    CHECK(gultall_posix_getcwd(bytes, 3) == -34);
    CHECK(gultall_posix_getcwd(bytes, sizeof bytes) == 4 && bytes[4] == 0);
    CHECK(gultall_posix_stat_path(".", &st) == 0 && st.kind == GULTALL_POSIX_DIR);
    CHECK(gultall_posix_stat_path("missing", &st) == -2);
    CHECK(gultall_posix_open(".", GULTALL_POSIX_RDONLY, &input) == -21);
    CHECK(gultall_posix_open("input", GULTALL_POSIX_RDONLY, &input) == 0);
    CHECK(gultall_posix_read(&input, bytes, 1) == 1 && bytes[0] == 'a');
    CHECK(gultall_posix_open("output", GULTALL_POSIX_WRONLY, &output) == 0);
    CHECK(gultall_posix_open("diagnostic", GULTALL_POSIX_WRONLY, &diagnostic) == 0);
    CHECK(gultall_posix_write(&output, "", 0) == 0);
    CHECK(gultall_posix_spawn("missing", args, 3, NULL, 0, NULL, NULL, NULL, &child) == -2);
    CHECK(gultall_posix_wait(&child, &completion) == -9);
    CHECK(gultall_posix_spawn("/bin/cat", args, 3, NULL, 0, &input, &input, NULL, &child) < 0);
    CHECK(gultall_posix_spawn("/bin/cat", args, 3, NULL, 0, &input, &output, &diagnostic, &child) == 0);
    CHECK(gultall_posix_close(&input) == 0);
    CHECK(gultall_posix_close(&output) == 0);
    CHECK(gultall_posix_close(&diagnostic) == 0);
    CHECK(gultall_posix_wait(&child, &completion) == 0);
    CHECK(completion.kind == GULTALL_POSIX_EXITED && completion.status == 1);
    CHECK(gultall_posix_wait(&child, &completion) == 0 && completion.status == 1);
    CHECK(gultall_posix_child_close(&child) == 0);
    CHECK(gultall_posix_child_close(&child) == -9);
    static const char marker[] = "M31F C POSIX PASS\n";
    CHECK(gultall_posix_stream_write(GULTALL_POSIX_STDOUT, marker, sizeof marker - 1) == sizeof marker - 1);
    return 0;
}
