#include "common.h"

#ifdef GULTALL_M37A_RUNAS_NATIVE_TEST
static bool discard_launch_reply;
static bool restart_launch_broker;
static bool discard_pending_state;
static bool indeterminate_pending_state;
static bool concurrent_duplicates;
static const char *expired_request_id;
#endif

static int64_t receive_response(uint64_t reply, void *response, uint64_t bytes) {
    const uint64_t end = gultall_monotonic_time() + 120000000000ull;
    gultall_message_result metadata;
    gultall_receive_ex_desc receive = {
        sizeof receive, 1, GULTALL_RECEIVE_NONBLOCK, reply, PTR(response), bytes,
        0, 0, PTR(&metadata),
    };
    for (;;) {
        int64_t received = gultall_message_receive_ex(PTR(&receive));
        if (received >= 0) return (uint64_t)received == bytes ? 0 : -5;
        if (received != -11) return received;
        uint64_t now = gultall_monotonic_time();
        if (now >= end) return -110;
        uint64_t next = now + 20000000;
        gultall_wait_result ignored = {0};
        gultall_wait_desc wait = {
            sizeof wait, 1, GULTALL_WAIT_FINITE_DEADLINE, 0, 0, next < end ? next : end,
            PTR(&ignored), 0,
        };
        int64_t waited = gultall_process_wait(PTR(&wait));
        if (waited != -110) return waited < 0 ? waited : -5;
    }
}

static int64_t start_request(unsigned char operation, int64_t carrier, uint64_t bytes) {
    gultall_login_desc lookup = {
        .size = sizeof lookup, .version = 1, .operation = GULTALL_LOGIN_LOOKUP_DIRECTORY,
    };
    int64_t directory = gultall_login_control(&lookup);
    if (directory < 0) return directory;
    static const char name[] = "runas";
    gultall_open_desc open = {
        sizeof open, 1, 0, (uint64_t)directory, PTR(name), sizeof name - 1,
        GULTALL_ENDPOINT, GULTALL_SEND,
    };
    int64_t service = gultall_object_open(PTR(&open));
    gultall_handle_close(directory);
    if (service < 0) return service;

    int64_t result = -5;
    gultall_endpoint_desc create = {sizeof create, 1, 0, 1, bytes};
    int64_t reply = gultall_endpoint_create(PTR(&create));
    if (reply < 0) {
        result = reply;
    } else {
        gultall_attachment grants[] = {
            {(uint64_t)reply, GULTALL_SEND | GULTALL_SHUTDOWN},
            {(uint64_t)carrier, GULTALL_RECEIVE},
        };
        gultall_send_ex_desc send = {sizeof send, 1, 0, (uint64_t)service,
                                        PTR(&operation), sizeof operation, PTR(grants),
                                        carrier < 0 ? 1 : 2};
        result = gultall_message_send_ex(PTR(&send));
#ifdef GULTALL_M37A_RUNAS_NATIVE_TEST
        if (result >= 0 && operation == 9 && discard_launch_reply) {
            discard_launch_reply = false;
            gultall_endpoint_shutdown(reply);
            result = -32;
        }
#endif
        if (result >= 0) result = reply;
        else gultall_handle_close(reply);
    }
    gultall_handle_close(service);
    return result;
}

static int64_t finish_request(int64_t reply, void *response, uint64_t bytes) {
    if (reply < 0) return reply;
    int64_t result = receive_response(reply, response, bytes);
    gultall_handle_close(reply);
    return result;
}

static int64_t request(unsigned char operation, int64_t carrier, void *response, uint64_t bytes) {
    return finish_request(start_request(operation, carrier, bytes), response, bytes);
}

typedef struct { int64_t status; uint64_t completion, process; } launch_response;
typedef struct { int64_t status; unsigned char id[32]; } issued_response;
enum { SUBMIT = 9, ISSUE = 10, QUERY = 11, ACK = 12 };

static int64_t start_command_request(unsigned char operation, const void *packet, uint64_t bytes) {
    gultall_endpoint_desc create = {sizeof create, 1, 0, 1, bytes};
    int64_t carrier = gultall_endpoint_create(PTR(&create));
    if (carrier < 0) return carrier;
    gultall_send_ex_desc send = {
        sizeof send, 1, 0, (uint64_t)carrier, PTR(packet), bytes, 0, 0,
    };
    int64_t result = gultall_message_send_ex(PTR(&send));
    if (result >= 0) result = start_request(operation, carrier, sizeof(launch_response));
    gultall_handle_close(carrier);
    return result;
}

static int64_t command_request(unsigned char operation, const void *packet, uint64_t bytes,
                               launch_response *reply) {
    return finish_request(start_command_request(operation, packet, bytes), reply, sizeof *reply);
}

static int64_t pause_until(uint64_t next) {
    gultall_wait_result ignored = {0};
    gultall_wait_desc pause = {
        sizeof pause, 1, GULTALL_WAIT_FINITE_DEADLINE, 0, 0, next, PTR(&ignored), 0,
    };
    int64_t waited = gultall_process_wait(PTR(&pause));
    return waited == -110 ? 0 : waited < 0 ? waited : -5;
}

static int64_t recover_request(const unsigned char id[32], launch_response *reply) {
    const uint64_t end = gultall_monotonic_time() + 4000000000ull;
    for (;;) {
        int64_t result = command_request(QUERY, id, 32, reply);
        if (result != -11 && result != -2 && result != -32) return result;
        uint64_t now = gultall_monotonic_time();
        if (now >= end) return result;
        result = pause_until(now + 20000000);
        if (result < 0) return result;
    }
}

static int64_t wait_child(const launch_response *response) {
    if (!response->completion || !response->process) return -5;
    gultall_wait_result done = {0};
    gultall_wait_desc wait = {
        sizeof wait, 1, 0, PTR(&response->completion), 1, 0, PTR(&done), 0,
    };
    int64_t result = gultall_process_wait(PTR(&wait));
    gultall_handle_close(response->completion);
    if (result < 0) return result;
    if (done.process_id != response->process) return -5;
    if (done.kind == GULTALL_PROCESS_EXITED ||
        (done.kind == GULTALL_PROCESS_TERMINATED && done.detail == GULTALL_PROCESS_JOB_INTERRUPT))
        return (uint8_t)done.status;
    if (done.kind == GULTALL_PROCESS_FAULTED) return 139;
    if (done.kind == GULTALL_PROCESS_OUT_OF_MEMORY) return 137;
    return 143;
}

static void report_id(const unsigned char id[32]) {
    static const char digits[] = "0123456789abcdef";
    char hex[66];
    for (unsigned index = 0; index < 32; index++) {
        hex[2 * index] = digits[id[index] >> 4];
        hex[2 * index + 1] = digits[id[index] & 15];
    }
    hex[64] = '\n';
    hex[65] = 0;
    user_log log = {.used = 0, .diagnostic = true};
    (void)(diagnostic_text(&log, "runas: request ") && diagnostic_text(&log, hex) &&
           user_log_flush(&log));
}

static int broker_unavailable(void) {
    user_log log = {.used = 0, .diagnostic = true};
    (void)(diagnostic_text(&log, "runas: service unavailable in this session.\n") &&
           user_log_flush(&log));
    return 1;
}

#ifdef GULTALL_M37A_RUNAS_NATIVE_TEST
static int replay_expired(const user_buffer *packet) {
    launch_response reply = {0};
    int64_t result = recover_request(packet->data, &reply);
    if (result < 0 || reply.status != -61)
        return error("runas", "expired request query", result < 0 ? result : reply.status);
    result = command_request(SUBMIT, packet->data, packet->length, &reply);
    if (result < 0 || reply.status != -2)
        return error("runas", "expired request submission", result < 0 ? result : reply.status);
    return 0;
}

static bool parse_request_id(const char *hex, unsigned char id[32]) {
    if (user_strlen(hex) != 64) return false;
    for (unsigned index = 0; index < 64; ++index) {
        unsigned char byte = hex[index];
        unsigned digit;
        if (byte >= '0' && byte <= '9') digit = byte - '0';
        else if (byte >= 'a' && byte <= 'f') digit = byte - 'a' + 10;
        else return false;
        id[index / 2] = (id[index / 2] << 4) | digit;
    }
    return true;
}

static int64_t start_duplicate(const user_buffer *packet) {
    const uint64_t end = gultall_monotonic_time() + 2000000000;
    for (;;) {
        int64_t result = start_command_request(SUBMIT, packet->data, packet->length);
        if (result != -11 || gultall_monotonic_time() >= end) return result;
        result = pause_until(gultall_monotonic_time() + 20000000);
        if (result < 0) return result;
    }
}
#endif

/* The desktop client supplies SEND and SHUTDOWN on its private receipt. The
 * admission result precedes the wait for the child and carries no authority. */
static void report_admission(uint64_t *receipt, int64_t result) {
    if (!*receipt) return;
    gultall_send_ex_desc send = {
        sizeof send, 1, 0, *receipt, PTR(&result), sizeof result, 0, 0,
    };
    if (gultall_message_send_ex(PTR(&send)) < 0)
        gultall_endpoint_shutdown(*receipt);
    gultall_handle_close(*receipt);
    *receipt = 0;
}

static int run_command(const char *const *operands, uint64_t count, uint64_t *receipt) {
    issued_response issued = {0};
    int64_t result;
#ifdef GULTALL_M37A_RUNAS_NATIVE_TEST
    if (expired_request_id) {
        if (!parse_request_id(expired_request_id, issued.id)) return usage("invalid fixture request ID");
    } else
#endif
    {
        result = request(ISSUE, -1, &issued, sizeof issued);
        if (result == -2) {
            report_admission(receipt, result);
            return broker_unavailable();
        }
        if (result >= 0) result = issued.status;
        if (result < 0) {
            report_admission(receipt, result);
            return error("runas", "could not obtain request ID", result);
        }
    }

    user_buffer packet = {0};
    result = -12;
    if (!user_append(&packet, issued.id, sizeof issued.id)) goto done;
    for (uint64_t index = 0; index < count; index++) {
        uint64_t length = user_strlen(operands[index]);
        if (!user_append(&packet, &length, sizeof length) ||
            !user_append(&packet, operands[index], length))
            goto done;
    }
    launch_response reply = {0};
    unsigned char operation = SUBMIT;
#ifdef GULTALL_M37A_RUNAS_NATIVE_TEST
    if (expired_request_id) {
        int exit_status = replay_expired(&packet);
        user_free(&packet);
        return exit_status;
    }
    bool repeat_request = discard_launch_reply || restart_launch_broker;
    if (restart_launch_broker) operation = 13;
    if (discard_pending_state) operation = 14;
    if (indeterminate_pending_state) operation = 16;
#endif
    result = command_request(operation, packet.data, packet.length, &reply);
    if (result < 0 || reply.status == -117) {
        result = recover_request(issued.id, &reply);
        if (result >= 0 && reply.status == -114)
            result = command_request(SUBMIT, packet.data, packet.length, &reply);
    }
    while (result >= 0 && reply.status == -115) {
        result = pause_until(gultall_monotonic_time() + 100000000);
        if (result < 0) break;
        result = recover_request(issued.id, &reply);
    }
    if (result < 0 || reply.status == -117 || reply.status == -61) {
        report_id(issued.id);
        result = result < 0 ? -117 : reply.status;
        goto done;
    }
    result = reply.status;
#ifdef GULTALL_M37A_RUNAS_NATIVE_TEST
    if (result == 0 && concurrent_duplicates) {
        // The inbox has one slot. Retry when it is occupied while leaving
        // the first reply outstanding.
        int64_t first = start_duplicate(&packet);
        int64_t second = start_duplicate(&packet);
        launch_response duplicates[2] = {0};
        int64_t first_status = finish_request(first, &duplicates[0], sizeof duplicates[0]);
        int64_t second_status = finish_request(second, &duplicates[1], sizeof duplicates[1]);
        if (first_status < 0 || second_status < 0) {
            result = -5;
            goto done;
        }
        for (unsigned index = 0; index < 2; ++index) {
            const launch_response *duplicate = &duplicates[index];
            if (duplicate->status != 0 || duplicate->process != reply.process ||
                duplicate->completion != reply.completion) {
                result = -5;
                goto done;
            }
        }
        gultall_wait_result done = {0};
        gultall_wait_desc probe = {
            sizeof probe, 1, GULTALL_WAIT_FINITE_DEADLINE, PTR(&reply.completion), 1,
            gultall_monotonic_time(), PTR(&done), 0,
        };
        if (gultall_process_wait(PTR(&probe)) != -110) {
            result = -5;
            goto done;
        }
    }
    if (result == 0 && repeat_request) {
        launch_response duplicate = {0};
        result = recover_request(issued.id, &duplicate);
        if (result < 0 || duplicate.status != 0 || duplicate.process != reply.process ||
            duplicate.completion != reply.completion) {
            result = -5;
            goto done;
        }
        result = command_request(SUBMIT, packet.data, packet.length, &duplicate);
        if (result < 0 || (restart_launch_broker ? duplicate.status != -2 :
            duplicate.status != 0 || duplicate.process != reply.process ||
            duplicate.completion != reply.completion)) {
            result = -5;
            goto done;
        }
    }
#endif
    if (result == 0) {
        if (!reply.completion || !reply.process) {
            report_id(issued.id);
            user_free(&packet);
            report_admission(receipt, -61);
            return error("runas", "launch recorded, child exit status unavailable", -61);
        } else {
            report_admission(receipt, 0);
            result = wait_child(&reply);
        }
    }
    report_admission(receipt, result);
    command_request(ACK, issued.id, sizeof issued.id, &reply);
done:
    report_admission(receipt, result);
    user_free(&packet);
    return result < 0 ? error("runas", "delegated launch", result) : (int)result;
}

#ifdef GULTALL_M37A_RUNAS_NATIVE_TEST
static unsigned char native_operation(const gultall_startup *startup) {
    static const char *const modes[] = {
        "GULTALL_RUNAS_NATIVE=1", "GULTALL_RUNAS_NATIVE=admission",
        "GULTALL_RUNAS_NATIVE=publication", "GULTALL_RUNAS_NATIVE=outcome",
        "GULTALL_RUNAS_NATIVE=query", "GULTALL_RUNAS_NATIVE=expired",
        "GULTALL_RUNAS_NATIVE=script",
    };
    const char *const *environment = gultall_environment_strings(startup);
    for (uint64_t index = 0; index < gultall_environment_count(startup); index++)
        for (unsigned mode = 0; mode < sizeof modes / sizeof modes[0]; mode++)
            if (user_equal(environment[index], modes[mode])) return (unsigned char)(mode + 2);
    return 0;
}

static int native_test(unsigned char operation) {
    launch_response response;
    int64_t result = request(operation, -1, &response, sizeof response);
    if (result < 0) return error("runas", "qualification request", result);
    if (response.status < 0) return error("runas", "qualification launch", response.status);
    if (operation == 6) {
        switch (response.completion) {
            case 1: return text("indeterminate\n") && flush() ? 0 : 1;
            case 2: return text("launched\n") && flush() ? 0 : 1;
            case 3: return text("not launched\n") && flush() ? 0 : 1;
            default: return error("runas", "qualification audit outcome", -5);
        }
    }
    gultall_wait_result done = {0};
    gultall_wait_desc wait = {
        sizeof wait, 1, 0, PTR(&response.completion), 1, 0, PTR(&done), 0,
    };
    result = gultall_process_wait(PTR(&wait));
    gultall_handle_close(response.completion);
    if (result < 0) return error("runas", "qualification wait", result);
    if (done.process_id != response.process || done.kind != GULTALL_PROCESS_EXITED || done.status)
        return error("runas", "qualification child completion", -5);
    return 0;
}
#endif

int payload_main(const gultall_startup *startup) {
    (void)startup;
    uint64_t count = native_command_result.operands.length / sizeof(char *);
    if (!command_get(&native_command_result, "forget")->count) {
        if (count < 2) return usage("runas TARGET PROGRAM [ARG ...]");
#ifdef GULTALL_M37A_RUNAS_NATIVE_TEST
        const char *const *environment = gultall_environment_strings(startup);
        const char expired_prefix[] = "GULTALL_RUNAS_EXPIRED_ID=";
        for (uint64_t index = 0; index < gultall_environment_count(startup); index++) {
            if (user_equal(environment[index], "GULTALL_RUNAS_NATIVE=drop-reply"))
                discard_launch_reply = true;
            if (user_equal(environment[index], "GULTALL_RUNAS_NATIVE=restart"))
                restart_launch_broker = true;
            if (user_equal(environment[index], "GULTALL_RUNAS_NATIVE=discard-pending"))
                discard_pending_state = true;
            if (user_equal(environment[index], "GULTALL_RUNAS_NATIVE=indeterminate-pending"))
                indeterminate_pending_state = true;
            if (user_equal(environment[index], "GULTALL_RUNAS_NATIVE=concurrent"))
                concurrent_duplicates = true;
            if (user_strlen(environment[index]) == sizeof expired_prefix - 1 + 64) {
                unsigned prefix = 0;
                while (prefix < sizeof expired_prefix - 1 &&
                       environment[index][prefix] == expired_prefix[prefix]) ++prefix;
                if (prefix == sizeof expired_prefix - 1)
                    expired_request_id = environment[index] + prefix;
            }
        }
#endif
        uint64_t receipt = 0;
        const char *const *argv = (const char *const *)startup->argv;
        if (user_equal(argv[0], "runas-graphical") &&
            gultall_expect_grants(startup, 1, GULTALL_ENDPOINT,
                                    GULTALL_SEND | GULTALL_SHUTDOWN))
            receipt = gultall_grant(startup, 0);
        return run_command((const char *const *)native_command_result.operands.data, count,
                           &receipt);
    }
    if (count) return usage("runas --forget");
#ifdef GULTALL_M37A_RUNAS_NATIVE_TEST
    const char *const *environment = gultall_environment_strings(startup);
    for (uint64_t index = 0; index < gultall_environment_count(startup); index++) {
        if (user_equal(environment[index], "GULTALL_RUNAS_NATIVE=release-comparison")) {
            int64_t response = 0;
            int64_t result = request(15, -1, &response, sizeof response);
            if (result >= 0) result = response;
            return result < 0 ? error("runas", "release held comparison", result) : 0;
        }
    }
    unsigned char operation = native_operation(startup);
    if (operation) return native_test(operation);
#endif
    int64_t response;
    int64_t result = request(1, -1, &response, sizeof response);
    if (result == -2) return broker_unavailable();
    if (result >= 0) result = response;
    return result < 0 ? error("runas", "could not forget verification", result) : 0;
}
