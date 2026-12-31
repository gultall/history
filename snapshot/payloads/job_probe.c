/* Opt-in guest contract checks against the native jobs and hosted console ABI. */
#include "commands/common.h"

#define REQUIRE(x) do { if (!(x)) return error("job probe", "line", __LINE__); } while (0)
#define NS_MS 1000000ULL

static const char probe_path[] = "/tests/job_probe";

static int64_t launch(uint64_t root, uint64_t flags, const char *path, const char *operand) {
    gultall_arg args[] = {{PTR(path), user_strlen(path)}, {PTR(operand), operand ? user_strlen(operand) : 0}};
    gultall_spawn_console_desc desc = {
        {128, 3, flags, PTR(path), user_strlen(path), PTR(args), operand ? 2 : 1, 0, 0, 0, 0},
        root, root ? 63 : 0, root ? UINT64_MAX : 0, 0, 0
    };
    return gultall_process_spawn(PTR(&desc));
}

static int64_t wait_ms(uint64_t child, uint64_t ms, gultall_wait_result *result) {
    gultall_wait_desc desc = {
        64, 1, GULTALL_WAIT_FINITE_DEADLINE, PTR(&child), 1,
        gultall_monotonic_time() + ms * NS_MS, PTR(result), 0
    };
    return gultall_process_wait(PTR(&desc));
}

static int64_t pause_ms(uint64_t ms) {
    gultall_wait_result unused;
    gultall_wait_desc desc = {
        64, 1, GULTALL_WAIT_FINITE_DEADLINE, 0, 0,
        gultall_monotonic_time() + ms * NS_MS, PTR(&unused), 0
    };
    return gultall_process_wait(PTR(&desc));
}

static int64_t host_key(uint64_t host, uint32_t key, uint32_t value) {
    return gultall_console_session(GULTALL_CONSOLE_HOST_KEY, host, gultall_console_key(key, value), 0);
}

static bool interrupt(uint64_t host) {
    return host_key(host, 29, 1) == 0 && host_key(host, 46, 1) == 0
        && host_key(host, 46, 0) == 0 && host_key(host, 29, 0) == 0;
}

static bool suspend_job(uint64_t host) {
    return host_key(host, 29, 1) == 0 && host_key(host, 44, 1) == 0
        && host_key(host, 44, 0) == 0 && host_key(host, 29, 0) == 0;
}

static int64_t drain(uint64_t host, uint8_t *bytes) {
    return gultall_console_session(GULTALL_CONSOLE_HOST_DRAIN, host, PTR(bytes), 0);
}

static bool close_child(uint64_t child) {
    int64_t controller = gultall_console_session(6, child, 0, 0);
    return controller > 0 && gultall_handle_close(controller) == 0
        && gultall_handle_close(child) == 0;
}

static bool interrupted(const gultall_wait_result *result) {
    return result->kind == GULTALL_PROCESS_TERMINATED &&
        result->detail == GULTALL_PROCESS_JOB_INTERRUPT && result->status == 130;
}

static int reader(uint64_t input) {
    gultall_seat_entry entry;
    gultall_seat_state state = {80, 1, PTR(&entry), 1, 0, 0, 0, 0, 0, 0};
    gultall_input_event events[2];
    gultall_fs_io_desc read = {56, 1, 0, input, PTR(events), sizeof events, 0};
    REQUIRE(gultall_fs_read(PTR(&read)) == -13 && gultall_seat_sync(input, &state) == -13);
    REQUIRE(gultall_console_write(PTR("b"), 1) == 1);
    const uint64_t deadline = gultall_monotonic_time() + 2000 * NS_MS;
    while (gultall_console_session(5, input, 0, 0) == 2 && gultall_monotonic_time() < deadline)
        REQUIRE(pause_ms(5) == -110);
    REQUIRE(gultall_seat_sync(input, &state) == 0);
    REQUIRE(gultall_console_write(PTR("s"), 1) == 1);
    for (;;) {
        REQUIRE(gultall_fs_read(PTR(&read)) == sizeof events);
        if (events[0].code == 30 && events[0].value == 1) return 37;
    }
}

static bool key_pressed(uint64_t input, uint64_t code, const char *ready) {
    gultall_seat_entry entries[8];
    gultall_seat_state state = {80, 1, PTR(entries), 8, 0, 0, 0, 0, 0, 0};
    gultall_input_event events[2];
    gultall_fs_io_desc read = {56, 1, 0, input, PTR(events), sizeof events, 0};
    for (;;) {
        if (gultall_seat_sync(input, &state) != 0) return false;
        if (ready && (!text(ready) || !flush())) return false;
        ready = NULL;
        int64_t size;
        while ((size = gultall_fs_read(PTR(&read))) == sizeof events) {
            if (events[0].code == code && events[0].value == 1) return true;
        }
        if (size != -75) return false;
    }
}

static bool input_denied(uint64_t input) {
    gultall_seat_entry entry;
    gultall_seat_state state = {80, 1, PTR(&entry), 1, 0, 0, 0, 0, 0, 0};
    gultall_input_event events[2];
    gultall_fs_io_desc read = {56, 1, 0, input, PTR(events), sizeof events, 0};
    return gultall_seat_sync(input, &state) == -13 && gultall_fs_read(PTR(&read)) == -13;
}

static int replacement_borrower(uint64_t old) {
    int64_t old_id = gultall_console_session(19, old, 0, 0);
    REQUIRE(old_id > 0 && gultall_console_session(4, old, 0, 0) == 0);
    const uint64_t deadline = gultall_monotonic_time() + 2000 * NS_MS;
    int64_t fresh;
    while ((fresh = gultall_console_session(11, old, 0, 0)) == -11) {
        REQUIRE(gultall_monotonic_time() < deadline && pause_ms(5) == -110);
    }
    REQUIRE(fresh > 0);
    int64_t fresh_id = gultall_console_session(19, fresh, 0, 0);
    REQUIRE(fresh_id > 0 && fresh_id != old_id);
    REQUIRE(gultall_console_session(5, fresh, 0, 0) == 1);
    REQUIRE(gultall_console_session(5, old, 0, 0) == 3 && input_denied(old));
    REQUIRE(text("RELOAN accepted\n") && flush());

    // Let the driver suspend us before proceeding. Background resume keeps
    // both endpoints unable to read. The lender leaves time for this check by
    // waiting for a real keyboard event on its own endpoint.
    while (gultall_console_session(5, fresh, 0, 0) == 1)
        REQUIRE(pause_ms(5) == -110);
    REQUIRE(gultall_console_session(5, fresh, 0, 0) == 2 && input_denied(fresh));
    REQUIRE(gultall_console_session(5, old, 0, 0) == 3 && input_denied(old));
    REQUIRE(gultall_console_session(11, old, 0, 0) == -11);
    REQUIRE(text("RELOAN background\n") && flush());
    while (gultall_console_session(5, fresh, 0, 0) == 2)
        REQUIRE(pause_ms(5) == -110);
    REQUIRE(gultall_console_session(5, fresh, 0, 0) == 1);
    REQUIRE(gultall_console_session(5, old, 0, 0) == 3 && input_denied(old));
    REQUIRE(key_pressed(fresh, 33, "RELOAN foreground\n"));
    REQUIRE(key_pressed(fresh, 34, "RELOAN second stop ready\n"));
    REQUIRE(gultall_console_session(5, old, 0, 0) == 3 && input_denied(old));
    REQUIRE(gultall_console_session(4, fresh, 0, 0) == 0);
    REQUIRE(text("RELOAN released again\n") && flush());
    const uint64_t regrant_deadline = gultall_monotonic_time() + 2000 * NS_MS;
    int64_t renewed;
    while ((renewed = gultall_console_session(11, old, 0, 0)) == -11) {
        REQUIRE(gultall_monotonic_time() < regrant_deadline && pause_ms(5) == -110);
    }
    REQUIRE(renewed > 0 && renewed != fresh && (uint64_t)renewed != old);
    int64_t renewed_id = gultall_console_session(19, renewed, 0, 0);
    REQUIRE(renewed_id > 0 && renewed_id != fresh_id && renewed_id != old_id);
    REQUIRE(gultall_console_session(5, fresh, 0, 0) == 3 && input_denied(fresh));
    REQUIRE(gultall_console_session(5, old, 0, 0) == 3 && input_denied(old));
    REQUIRE(key_pressed(renewed, 35, "RELOAN renewed input\n"));
    REQUIRE(gultall_handle_close(old) == 0 && gultall_handle_close(fresh) == 0
            && gultall_handle_close(renewed) == 0);
    return 37;
}

static int replacement_loan(uint64_t root) {
    int64_t child = launch(root, GULTALL_SPAWN_JOB, probe_path, "replacement-borrower");
    REQUIRE(child > 0);
    int64_t original = gultall_console_session(6, child, 0, 0);
    REQUIRE(original > 0);
    const uint64_t deadline = gultall_monotonic_time() + 2000 * NS_MS;
    while (gultall_console_session(5, root, 0, 0) == 2)
        REQUIRE(gultall_monotonic_time() < deadline && pause_ms(5) == -110);
    REQUIRE(gultall_console_session(10, original, root, 63) == 0);
    int64_t replacement;
    while ((replacement = gultall_console_session(12, original, 0, 0)) == -11)
        REQUIRE(gultall_monotonic_time() < deadline && pause_ms(5) == -110);
    REQUIRE(replacement > 0 && replacement != original);
    REQUIRE(text("RELOAN lender waiting\n") && flush());

    int64_t result = gultall_console_job_wait_stop(original);
    if (result != 0) return error("job reloan", "launch controller handback", result);
    REQUIRE(gultall_console_job_wait_stop(replacement) == 0);
    REQUIRE(gultall_console_session(5, root, 0, 0) == 1);
    // Reclaim with the launch controller still addresses the released loan.
    REQUIRE(gultall_console_session(7, original, root, 0) == 0);
    result = gultall_console_session(10, original, root, 63);
    if (result != -16) return error("job reloan", "OFFER while stopped expected EBUSY; got", result);
    REQUIRE(gultall_console_session(12, original, 0, 0) == replacement);
    REQUIRE(gultall_console_job_background(replacement) == 0);
    REQUIRE(gultall_console_job_background(original) == -16);
    REQUIRE(gultall_console_session(10, original, root, 63) == -16);
    REQUIRE(gultall_console_session(12, original, 0, 0) == replacement);
    REQUIRE(key_pressed(root, 48, "RELOAN lender input\n"));
    REQUIRE(gultall_console_job_foreground(original) == 0);

    REQUIRE(gultall_console_job_wait_stop(replacement) == 0);
    REQUIRE(gultall_console_session(5, root, 0, 0) == 1);
    REQUIRE(gultall_console_job_foreground(replacement) == 0);
    REQUIRE(text("RELOAN resumed again\n") && flush());
    const uint64_t regrant_deadline = gultall_monotonic_time() + 2000 * NS_MS;
    while (gultall_console_session(5, root, 0, 0) == 2)
        REQUIRE(gultall_monotonic_time() < regrant_deadline && pause_ms(5) == -110);
    REQUIRE(gultall_console_session(10, original, root, 63) == 0);
    int64_t renewed;
    while ((renewed = gultall_console_session(12, original, 0, 0)) == -11)
        REQUIRE(gultall_monotonic_time() < regrant_deadline && pause_ms(5) == -110);
    REQUIRE(renewed > 0 && renewed != original && renewed != replacement);
    REQUIRE(gultall_console_job_wait_stop(original) == 1);
    gultall_wait_result exit = {0};
    REQUIRE(wait_ms(child, 2000, &exit) == 0 && exit.kind == GULTALL_PROCESS_EXITED && exit.status == 37);
    REQUIRE(gultall_console_session(5, root, 0, 0) == 1);
    REQUIRE(gultall_handle_close(renewed) == 0 && gultall_handle_close(replacement) == 0 && close_child(child));
    REQUIRE(text("RELOAN NATIVE JOB PROBE PASS\n") && flush());
    return 0;
}

static int hosted_jobs(void) {
    uint8_t bytes[GULTALL_CONSOLE_HOST_OUTPUT_BYTES];
    const uint64_t geometry = gultall_console_geometry(40, 10);
    const uint64_t background = GULTALL_SPAWN_JOB | GULTALL_SPAWN_BACKGROUND;
    int64_t host = gultall_console_session(GULTALL_CONSOLE_HOST_CREATE, 0, geometry,
                                        GULTALL_CONSOLE_FEATURE_ANSI);
    int64_t other = gultall_console_session(GULTALL_CONSOLE_HOST_CREATE, 0, geometry, 0);
    REQUIRE(host > 0 && other > 0);
    int64_t root = gultall_console_session(2, host, 0, 63);
    int64_t other_root = gultall_console_session(2, other, 0, 63);
    REQUIRE(root > 0 && other_root > 0);
    REQUIRE(drain(host, bytes) == GULTALL_CONSOLE_HOST_DRAIN_RESET);

    REQUIRE(launch(root, GULTALL_SPAWN_BACKGROUND, "/bin/false", NULL) == -22);
    REQUIRE(launch(0, GULTALL_SPAWN_JOB, "/bin/false", NULL) == -22);
    REQUIRE(launch(root, GULTALL_SPAWN_JOB | 4, "/bin/false", NULL) == -22);
    int64_t sibling = launch(root, background, "/bin/sleep", "30");
    int64_t separate = launch(other_root, GULTALL_SPAWN_JOB, "/bin/sleep", "30");
    REQUIRE(sibling > 0 && separate > 0 && gultall_console_session(5, root, 0, 0) == 1);
    REQUIRE(drain(host, bytes) == -11 && interrupt(host));

    // One real cat output record fits. Its second write waits for the host;
    // only after observing cancellation do we release any output capacity.
    for (unsigned i = 0; i < 15; ++i) {
        gultall_fs_io_desc write = {56, 1, 0, root, PTR("x"), 1, 0};
        REQUIRE(gultall_fs_write(PTR(&write)) == 1);
    }
    int64_t child = launch(root, GULTALL_SPAWN_JOB, "/bin/cat", "/bin/cat");
    REQUIRE(child > 0 && gultall_console_session(5, root, 0, 0) == 2);
    gultall_wait_result result = {0};
    REQUIRE(wait_ms(child, 100, &result) == -110);
    REQUIRE(interrupt(host) && wait_ms(child, 2000, &result) == 0 && interrupted(&result));
    REQUIRE(gultall_console_session(5, root, 0, 0) == 1 && close_child(child));
    for (unsigned i = 0; i < 15; ++i)
        REQUIRE(drain(host, bytes) == 1 && bytes[0] == 'x');
    REQUIRE(drain(host, bytes) == GULTALL_CONSOLE_HOST_DRAIN_RESET);
    REQUIRE(drain(host, bytes) == 256 && bytes[0] == 0x7f && bytes[1] == 'E');
    REQUIRE(drain(host, bytes) == GULTALL_CONSOLE_HOST_DRAIN_RESET && drain(host, bytes) == -11);
    REQUIRE(wait_ms(sibling, 0, &result) == -110 && wait_ms(separate, 0, &result) == -110);

    child = launch(root, background, probe_path, "reader");
    REQUIRE(child > 0);
    int64_t controller = gultall_console_session(6, child, 0, 0);
    REQUIRE(controller > 0 && gultall_console_session(5, root, 0, 0) == 1);
    REQUIRE(gultall_console_job_foreground(root) == -9);
    REQUIRE(gultall_console_session(32, controller, 1, 0) == -22);
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_WAIT_OUTPUT, host, 0, 0) == 0);
    REQUIRE(drain(host, bytes) == 1 && bytes[0] == 'b');
    REQUIRE(gultall_console_job_foreground(controller) == 0);
    REQUIRE(gultall_console_job_foreground(controller) == -13);
    REQUIRE(drain(host, bytes) == GULTALL_CONSOLE_HOST_DRAIN_RESET);
    REQUIRE(gultall_console_session(GULTALL_CONSOLE_HOST_WAIT_OUTPUT, host, 0, 0) == 0);
    REQUIRE(drain(host, bytes) == 1 && bytes[0] == 's');
    REQUIRE(host_key(host, 30, 1) == 0 && host_key(host, 30, 0) == 0);
    int64_t observed = wait_ms(child, 2000, &result);
    if (observed != 0 || result.kind != GULTALL_PROCESS_EXITED || result.status != 37) {
        int64_t size;
        while ((size = drain(host, bytes)) >= 0)
            if (size > 0 && size <= (int64_t)sizeof bytes) REQUIRE(put(bytes, size));
        REQUIRE(text("reader wait errno/status: ") && number(observed < 0 ? -observed : result.status)
                && text("\n") && flush());
        return 1;
    }
    REQUIRE(gultall_console_job_foreground(controller) == 1 && close_child(child));
    REQUIRE(interrupt(host) && gultall_console_session(5, root, 0, 0) == 1);

    // Both outcomes are valid at the race. A subsequent interrupt must
    // preserve the published result and the returned lender.
    for (unsigned i = 0; i < 18; ++i) {
        child = launch(root, GULTALL_SPAWN_JOB, "/bin/false", NULL);
        REQUIRE(child > 0);
        if (i % 3 == 0)
            REQUIRE(wait_ms(child, 2000, &result) == 0 && result.status == 1);
        REQUIRE(interrupt(host) && wait_ms(child, 2000, &result) == 0);
        REQUIRE(interrupted(&result) || (result.kind == GULTALL_PROCESS_EXITED && result.status == 1));
        uint64_t kind = result.kind, status = result.status;
        REQUIRE(interrupt(host) && wait_ms(child, 0, &result) == 0);
        REQUIRE(result.kind == kind && result.status == status && close_child(child));
        REQUIRE(gultall_console_session(5, root, 0, 0) == 1);
    }

    child = launch(root, GULTALL_SPAWN_JOB, "/bin/sleep", "30");
    REQUIRE(child > 0);
    controller = gultall_console_session(6, child, 0, 0);
    REQUIRE(controller > 0);
    REQUIRE(gultall_console_job_background(root) == -9);
    REQUIRE(gultall_console_job_background(controller) < 0);
    REQUIRE(suspend_job(host) && gultall_console_job_wait_stop(controller) == 0);
    REQUIRE(gultall_console_session(5, root, 0, 0) == 1);
    REQUIRE(wait_ms(child, 100, &result) == -110);
    REQUIRE(gultall_console_job_background(controller) == 0);
    REQUIRE(gultall_console_job_background(controller) == -16);
    REQUIRE(gultall_console_job_foreground(controller) == 0);
    REQUIRE(suspend_job(host) && gultall_console_job_wait_stop(controller) == 0);
    REQUIRE(gultall_console_job_foreground(controller) == 0);
    REQUIRE(interrupt(host) && gultall_console_job_wait_stop(controller) == 1);
    REQUIRE(wait_ms(child, 2000, &result) == 0 && interrupted(&result) && close_child(child));

    child = launch(root, GULTALL_SPAWN_JOB, "/bin/sleep", "30");
    REQUIRE(child > 0);
    controller = gultall_console_session(6, child, 0, 0);
    REQUIRE(controller > 0 && suspend_job(host) && gultall_console_job_wait_stop(controller) == 0);
    REQUIRE(wait_ms(child, 0, &result) == -110);
    REQUIRE(gultall_console_session(9, host, 0, 0) == 0);
    REQUIRE(wait_ms(child, 2000, &result) == 0 && result.kind == GULTALL_PROCESS_TERMINATED &&
            result.status == 0 && result.detail == 2 && close_child(child));
    REQUIRE(wait_ms(sibling, 2000, &result) == 0 && result.kind == GULTALL_PROCESS_TERMINATED &&
            result.status == 0 && result.detail == 2 && close_child(sibling));
    REQUIRE(wait_ms(separate, 0, &result) == -110);
    REQUIRE(gultall_handle_close(other) == 0);
    REQUIRE(wait_ms(separate, 2000, &result) == 0 && result.kind == GULTALL_PROCESS_TERMINATED &&
            result.status == 0 && result.detail == 2 && close_child(separate));
    REQUIRE(gultall_handle_close(host) == 0);
    REQUIRE(gultall_handle_close(root) == 0 && gultall_handle_close(other_root) == 0);
    return 0;
}

/* Host the real shell with the same ABI as Terminal. Its FIFO is drained
 * in normal operation and deliberately left full during the cat command. */
static bool saw_output_pair(uint64_t host, const char *first, const char *second) {
    uint8_t bytes[GULTALL_CONSOLE_HOST_OUTPUT_BYTES];
    const uint64_t deadline = gultall_monotonic_time() + 2000 * NS_MS;
    const char *expected[] = {first, second};
    const size_t lengths[] = {user_strlen(first), second ? user_strlen(second) : 0};
    size_t matched[] = {0, 0};
    while (gultall_monotonic_time() < deadline) {
        int64_t size = drain(host, bytes);
        if (size == -11) {
            if (pause_ms(2) != -110) return false;
        } else if (size < 0) {
            return false;
        } else if (size <= (int64_t)sizeof bytes) {
            for (int64_t at = 0; at < size; ++at) {
                for (unsigned i = 0; i < 2; ++i) {
                    if (matched[i] == lengths[i]) continue;
                    if (bytes[at] == (uint8_t)expected[i][matched[i]]) {
                        ++matched[i];
                    } else {
                        matched[i] = bytes[at] == (uint8_t)expected[i][0] ? 1 : 0;
                    }
                }
                if (matched[0] == lengths[0] && matched[1] == lengths[1]) return true;
            }
        }
    }
    return false;
}

static bool saw_output(uint64_t host, const char *expected) {
    return saw_output_pair(host, expected, NULL);
}

static bool type_line(uint64_t host, const char *line) {
    static const uint8_t letters[] = {
        30, 48, 46, 32, 18, 33, 34, 35, 23, 36, 37, 38, 50,
        49, 24, 25, 16, 19, 31, 20, 22, 47, 17, 45, 21, 44
    };
    for (const char *ch = line; *ch; ++ch) {
        bool shift = *ch == '$' || *ch == '?' || *ch == '&';
        uint32_t key = *ch >= 'a' && *ch <= 'z' ? letters[*ch - 'a'] :
            (*ch == '/' || *ch == '?') ? 53 : *ch == ' ' ? 57 :
            *ch == '$' ? 5 : *ch == '&' ? 8 : *ch == '_' ? 12 : 0;
        shift |= *ch == '_';
        if (key == 0 || (shift && host_key(host, 42, 1) != 0) ||
            host_key(host, key, 1) != 0 || host_key(host, key, 0) != 0 ||
            (shift && host_key(host, 42, 0) != 0))
            return false;
        char expected[] = {*ch, 0};
        if (!saw_output(host, expected)) return false;
    }
    return host_key(host, 28, 1) == 0 && host_key(host, 28, 0) == 0;
}

static int shell_backpressure(void) {
    int64_t host = gultall_console_session(GULTALL_CONSOLE_HOST_CREATE, 0,
        gultall_console_geometry(80, 20), GULTALL_CONSOLE_FEATURE_ANSI);
    REQUIRE(host > 0);
    int64_t root = gultall_console_session(2, host, 0, 63);
    REQUIRE(root > 0);
    int64_t shell = launch(root, 0, "/bin/shell", NULL);
    REQUIRE(shell > 0 && saw_output(host, ":/ $ "));
    REQUIRE(type_line(host, "/bin/cat /bin/cat"));
    REQUIRE(saw_output(host, "\x7f" "ELF"));
    REQUIRE(pause_ms(100) == -110);
    REQUIRE(interrupt(host) && saw_output(host, ":/ $ "));
    REQUIRE(type_line(host, "/bin/echo $?"));
    REQUIRE(saw_output(host, "\n130\n") && saw_output(host, ":/ $ "));

    // The host remains open after the lender exits. A started background
    // job must be cancelled by lender recovery before its timed write.
    REQUIRE(type_line(host, "/tests/job_probe orphan &"));
    REQUIRE(saw_output_pair(host, "ORPHAN STARTED", ":/ $ "));
    REQUIRE(type_line(host, "exit"));
    gultall_wait_result result = {0};
    REQUIRE(wait_ms(shell, 2000, &result) == 0 &&
            result.kind == GULTALL_PROCESS_EXITED && result.status == 0);
    REQUIRE(!saw_output(host, "ORPHAN LEAKED"));
    REQUIRE(close_child(shell) && gultall_handle_close(host) == 0 && gultall_handle_close(root) == 0);
    return 0;
}

int payload_main(const gultall_startup *startup) {
    const char *const *argv = (const char *const *)startup->argv;
    if (startup->argc == 2 && user_equal(argv[1], "reloan"))
        return replacement_loan(gultall_console_input(startup));
    if (startup->argc == 2 && user_equal(argv[1], "replacement-borrower"))
        return replacement_borrower(gultall_console_input(startup));
    if (startup->argc == 2 && user_equal(argv[1], "reader"))
        return reader(gultall_console_input(startup));
    if (startup->argc == 2 && user_equal(argv[1], "orphan")) {
        REQUIRE(text("ORPHAN STARTED\n") && flush());
        REQUIRE(pause_ms(1000) == -110);
        REQUIRE(text("ORPHAN LEAKED\n") && flush());
        return 1;
    }
    REQUIRE(startup->argc == 1);
    REQUIRE(hosted_jobs() == 0);
    REQUIRE(shell_backpressure() == 0);
    REQUIRE(text("M31C NATIVE JOB PROBE PASS\n") && flush());
    return 0;
}
