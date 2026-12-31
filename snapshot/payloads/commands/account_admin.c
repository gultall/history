#include "common.h"
#include "stdin.h"

enum {
    SECRET_BYTES = 128, PACKET_BYTES = 292,
    ENABLE_ADMIN = 9, DISABLE_ADMIN = 10, ADMIN_STATUS = 11, REPLACE_POLICY = 12,
    AUDIT_LAUNCH = 13, AUDIT_DENIAL = 14, AUDIT_FUND = 15,
    AUDIT_REPORT = 16, POLICY_EXPORT = 17, RUNAS_STATUS = 18, SIGN_IN_STATUS = 19,
};
static unsigned char request[PACKET_BYTES];

static void erase(void *memory, uint64_t bytes) {
    volatile unsigned char *at = memory;
    while (bytes--) *at++ = 0;
}

static int64_t prompt(const char *label, unsigned char *secret) {
    if (!text(label) || !flush()) return -5;
    unsigned len = 0, overflow = 0;
    for (;;) {
        unsigned char key = 0;
        int64_t n = command_stdin(&key, 1);
        if (n < 0) return n;
        if (n == 0 || key == 27) return -125;
        if (key == '\n' || key == '\r') {
            if (!text("\n") || !flush()) return -5;
            if (overflow || !len) return -22;
            return len;
        }
        if (key == '\b' || key == 127) {
            if (overflow) --overflow;
            else if (len) {
                erase(secret + --len, 1);
                if (!text("\b \b") || !flush()) return -5;
            }
        } else if (key >= 32 && key <= 126) {
            if (len < SECRET_BYTES) {
                secret[len++] = key;
                if (!text("*") || !flush()) return -5;
            } else if (overflow < UINT32_MAX) {
                ++overflow;
            }
        }
    }
}

static int64_t credentials(unsigned operation) {
    gultall_login_desc self = {
        .size = sizeof self, .version = 1, .operation = GULTALL_LOGIN_SELF_ACCOUNT,
    };
    const bool machine_action = operation == ENABLE_ADMIN || operation == DISABLE_ADMIN ||
        operation == REPLACE_POLICY || operation == AUDIT_FUND;
    const bool trusted_prompt = machine_action &&
        gultall_login_control(&self) == GULTALL_LOGIN_ADMINISTRATOR_ACCOUNT;
    if (trusted_prompt && operation != ENABLE_ADMIN) return 0;
    if (gultall_stdin_is_console() != 1) return -13;
    int64_t len = 0;
    if (operation == 1 || (machine_action && !trusted_prompt)) {
        len = prompt("Current password: ", request + 36);
        if (len < 0) return len;
        request[34] = len;
    }
    if (operation == DISABLE_ADMIN || operation == REPLACE_POLICY || operation == AUDIT_FUND) return 0;
    len = prompt("New password: ", request + 36 + SECRET_BYTES);
    if (len < 0) return len;
    request[35] = len;
    unsigned char repeated[SECRET_BYTES] = {0};
    int64_t count = prompt("Repeat password: ", repeated);
    unsigned difference = (count != len);
    for (unsigned i = 0; i < SECRET_BYTES; ++i)
        difference |= request[36 + SECRET_BYTES + i] ^ repeated[i];
    erase(repeated, sizeof repeated);
    if (count < 0) return count;
    return difference ? -22 : 0;
}

static int64_t open_service(const char *name) {
    gultall_login_desc lookup = {
        .size = sizeof lookup, .version = 1, .operation = GULTALL_LOGIN_LOOKUP_DIRECTORY,
    };
    int64_t directory = gultall_login_control(&lookup);
    if (directory < 0) return directory;
    gultall_open_desc open = {
        sizeof open, 1, 0, (uint64_t)directory, PTR(name), user_strlen(name),
        GULTALL_ENDPOINT, GULTALL_SEND,
    };
    int64_t service = gultall_object_open(PTR(&open));
    gultall_handle_close(directory);
    return service;
}

static int64_t submit(unsigned operation, unsigned char *output, int64_t policy, uint64_t *report) {
    int64_t service = open_service("account-management");
    if (service < 0) return service == -2 ? -13 : service;
    uint64_t response_bytes = ((operation >= 4 && operation <= 8) ||
                               operation == ADMIN_STATUS || operation == RUNAS_STATUS ||
                               operation == SIGN_IN_STATUS) ? 24 : 8;
    if (operation == AUDIT_LAUNCH || operation == AUDIT_DENIAL)
        response_bytes = 8 + GULTALL_RUNAS_AUDIT_SLOT_BYTES;
    gultall_endpoint_ex_desc create = {sizeof create, 1, 0, 1, response_bytes, report ? 1 : 0};
    int64_t reply = gultall_endpoint_create_ex(PTR(&create));
    int64_t result = reply;
    if (reply >= 0) {
        gultall_attachment attachments[2] = {
            {(uint64_t)reply, GULTALL_SEND | GULTALL_SHUTDOWN},
            {(uint64_t)policy, GULTALL_RECEIVE},
        };
        gultall_send_ex_desc send = {sizeof send, 1, 0, (uint64_t)service,
                                  PTR(request), sizeof request, PTR(attachments), policy >= 0 ? 2 : 1};
        result = gultall_message_send_ex(PTR(&send));
        erase(request, sizeof request);
        if (result >= 0 && report) {
            int64_t length = -5;
            gultall_message_result received = {0};
            gultall_receive_ex_desc receive = {
                sizeof receive, 1, 0, (uint64_t)reply,
                PTR(&length), sizeof length, PTR(report), 1, PTR(&received),
            };
            result = gultall_message_receive_ex(PTR(&receive));
            if (result >= 0)
                result = result == sizeof length && received.handles == (uint64_t)(length > 0)
                    && (!!*report == (length > 0)) ? length : -74;
        } else if (result >= 0) {
            struct { int64_t status; unsigned char payload[GULTALL_RUNAS_AUDIT_SLOT_BYTES]; }
                response = {-5, {0}};
            gultall_message_desc receive = {sizeof receive, 1, 0, (uint64_t)reply,
                                          PTR(&response), response_bytes};
            result = gultall_message_receive(PTR(&receive));
            if (result >= 0) {
                result = (uint64_t)result == response_bytes ? response.status : -5;
                if (response_bytes > 8 && result >= 0)
                    memcpy(output, response.payload, response_bytes - 8);
            }
        }
        gultall_handle_close(reply);
    }
    gultall_handle_close(service);
    return result;
}

static int64_t save_report(const char *path, uint64_t carrier, uint64_t length) {
    user_buffer bytes = {0};
    int64_t result = 0;
    if (length) {
        if (!user_grow(&bytes, length)) return -12;
        gultall_message_desc receive = {
            sizeof receive, 1, 0, carrier, PTR(bytes.data), length,
        };
        result = gultall_message_receive(PTR(&receive));
        if (result >= 0 && (uint64_t)result != length) result = -74;
    }
    if (result >= 0 && path) {
        int64_t file = destination(path);
        if (file < 0) result = file;
        else {
            result = regular(file) ? truncate_file(file) : -22;
            uint64_t at = 0;
            while (result >= 0 && at < length) {
                result = io(30, file, bytes.data + at, length - at, at);
                if (result == 0) result = -5;
                if (result > 0) at += (uint64_t)result;
            }
            gultall_handle_close(file);
        }
    } else if (result >= 0 && length) {
        result = put(bytes.data, length) && flush() ? 0 : -5;
    }
    user_free(&bytes);
    return result;
}

/* Stage a policy file with this command's filesystem credentials. The account
 * worker receives only a message and never follows a caller's pathname. */
static int64_t stage_policy(const char *path) {
    int64_t file = open_path(path, GULTALL_FS_REGULAR, GULTALL_FS_READ | GULTALL_FS_METADATA);
    if (file < 0) return file;
    gultall_fs_metadata info;
    int64_t result = metadata((uint64_t)file, &info);
    user_buffer bytes = {0};
    if (result >= 0 && !info.bytes) result = -22;
    if (result >= 0 && !user_grow(&bytes, info.bytes)) result = -12;
    uint64_t offset = 0;
    while (result >= 0 && offset < info.bytes) {
        uint64_t count = info.bytes - offset;
        if (count > 65536) count = 65536;
        result = io(29, (uint64_t)file, bytes.data + offset, count, offset);
        if (!result) result = -74;
        if (result > 0) offset += (uint64_t)result;
    }
    gultall_handle_close(file);
    if (result >= 0) {
        gultall_endpoint_desc create = {sizeof create, 1, 0, 1, info.bytes};
        result = gultall_endpoint_create(PTR(&create));
        if (result >= 0) {
            uint64_t endpoint = (uint64_t)result;
            gultall_message_desc send = {sizeof send, 1, 0, endpoint, PTR(bytes.data), info.bytes};
            int64_t sent = gultall_message_send(PTR(&send));
            if (sent < 0 || (uint64_t)sent != info.bytes) {
                gultall_handle_close(endpoint);
                result = sent < 0 ? sent : -5;
            } else {
                request[1] = sizeof info.bytes;
                memcpy(request + 2, &info.bytes, sizeof info.bytes);
            }
        }
    }
    user_free(&bytes);
    return result;
}

static bool copy_name(const char *name, unsigned size_offset, unsigned text_offset) {
    uint64_t len = user_strlen(name);
    if (len == 0 || len > 32) return false;
    request[size_offset] = len;
    memcpy(request + text_offset, name, len);
    return true;
}

static bool show_uuid(const unsigned char *uuid) {
    const char hex[] = "0123456789abcdef";
    char output[33];
    for (unsigned i = 0; i < 16; ++i) {
        output[i * 2] = hex[uuid[i] >> 4];
        output[i * 2 + 1] = hex[uuid[i] & 15];
    }
    output[32] = '\n';
    return put(output, sizeof output);
}

int payload_main(const gultall_startup *startup) {
    (void)startup;
    const char *name = GULTALL_ACCOUNT_COMMAND;
    unsigned operation = GULTALL_ACCOUNT_OPERATION;
    const char *const *args = (const void *)native_command_result.operands.data;
    uint64_t count = native_command_result.operands.length / sizeof *args;
    if (operation == 4) {
        unsigned tag_op = 0;
        if (user_equal(args[0], "add")) tag_op = 4;
        if (user_equal(args[0], "remove")) tag_op = 5;
        if (user_equal(args[0], "show")) tag_op = 6;
        if (user_equal(args[0], "assign")) tag_op = 7;
        if (user_equal(args[0], "unassign")) tag_op = 8;
        if (!tag_op || count != (tag_op < 7 ? 2u : 3u) ||
            !copy_name(args[1], 1, 2) || (tag_op >= 7 && !copy_name(args[2], 34, 36)))
            return usage("tag add|remove|show TAG | tag assign|unassign TAG USER");
        operation = tag_op;
    } else if (operation == ADMIN_STATUS) {
        const char *action = native_command_result.interface->id;
        const command_scope *ancestors = (const void *)native_command_result.ancestors.data;
        uint64_t depth = native_command_result.ancestors.length / sizeof *ancestors;
        bool runas = depth >= 2 && user_equal(ancestors[1].interface->id, "runas");
        if (runas && user_equal(action, "status")) operation = RUNAS_STATUS;
        else if (depth == 2 && user_equal(action, "status")) operation = SIGN_IN_STATUS;
        else if (user_equal(action, "enable-sign-in") || user_equal(action, "enable")) operation = ENABLE_ADMIN;
        else if (user_equal(action, "disable-sign-in") || user_equal(action, "disable")) operation = DISABLE_ADMIN;
        else if (user_equal(action, "set-policy") || (runas && user_equal(action, "set"))) operation = REPLACE_POLICY;
        else if (runas && user_equal(action, "get")) operation = POLICY_EXPORT;
        else if (user_equal(action, "recover-audit")) operation = AUDIT_FUND;
        else if (runas && user_equal(action, "audit")) operation = AUDIT_REPORT;
        else if (user_equal(action, "audit")) {
            uint64_t slot;
            if (count != 2 || !command_u64(args[1], &slot)) return usage("administrator audit launches|denials SLOT");
            if (user_equal(args[0], "launches")) operation = AUDIT_LAUNCH;
            else if (user_equal(args[0], "denials")) operation = AUDIT_DENIAL;
            else return usage("administrator audit launches|denials SLOT");
            request[1] = sizeof slot;
            memcpy(request + 2, &slot, sizeof slot);
        }
        else if (!user_equal(action, "status"))
            return usage("administrator sign-in {enable|disable|status} | administrator runas {status|policy|audit|recover-audit}");
    } else if (operation != 1 && !copy_name(args[0], 1, 2)) {
        return error(name, "invalid login name", -22);
    }
    int64_t policy = -1;
    if (operation == REPLACE_POLICY) {
        policy = stage_policy(args[0]);
        if (policy < 0) return error(name, "could not read policy", policy);
    }
#ifdef GULTALL_M37A_BROKER_TEST
    if (operation == ADMIN_STATUS) {
        const char *const *environment = gultall_environment_strings(startup);
        for (uint64_t i = 0; i < gultall_environment_count(startup); ++i) {
            if (user_equal(environment[i], "GULTALL_BROKER_EDITOR=1")) {
                copy_name("editor", 1, 2);
                break;
            }
        }
    }
#endif
#ifdef GULTALL_M37A_ACCOUNT_TEST
    if (operation == ADMIN_STATUS) {
        const char *const *environment = gultall_environment_strings(startup);
        for (uint64_t i = 0; i < gultall_environment_count(startup); ++i) {
            if (user_equal(environment[i], "GULTALL_M37A_RETIRE_DIRECT=1")) {
                copy_name("retire-direct", 1, 2);
                break;
            }
        }
    }
#endif
    request[0] = operation;
    int64_t result = operation <= 2 || operation == ENABLE_ADMIN
        || operation == DISABLE_ADMIN || operation == REPLACE_POLICY || operation == AUDIT_FUND
        ? credentials(operation) : 0;
    if (command_input.report.data) erase(command_input.report.data, command_input.report.capacity);
    command_stdin_close();
    unsigned char uuid[GULTALL_RUNAS_AUDIT_SLOT_BYTES];
    bool report = operation == AUDIT_REPORT || operation == POLICY_EXPORT;
    uint64_t carrier = 0;
    if (result >= 0) result = submit(operation, uuid, policy, report ? &carrier : 0);
    if (policy >= 0) gultall_handle_close(policy);
    erase(request, sizeof request);
    if (report) {
        if (result >= 0) result = save_report(operation == POLICY_EXPORT ? args[0] : 0, carrier, result);
        if (carrier) gultall_handle_close(carrier);
        if (result == -116 && operation == AUDIT_REPORT)
            return error(name, "audit journal changed during inspection", result);
        if (result < 0) return error(name, operation == POLICY_EXPORT ? "policy export failed" : "audit failed", result);
        return 0;
    }
    if (result < 0) return error(name, "account request failed", result);
    if (operation == AUDIT_LAUNCH || operation == AUDIT_DENIAL) {
        if (result == 0) return 0;
        if (result != GULTALL_RUNAS_AUDIT_SLOT_BYTES) return error(name, "invalid audit reply", -5);
        return put((const char *)uuid, (uint64_t)result) && flush() ? 0 : 1;
    }
#ifdef GULTALL_M37A_BROKER_TEST
    if (operation == ADMIN_STATUS) {
        gultall_login_broker_test_desc direct = {
            .size = sizeof direct, .version = 3, .operation = GULTALL_LOGIN_BROKER_TEST_SPAWN,
        };
        if (gultall_login_broker_test_spawn(&direct) != -13 ||
            gultall_login_broker_test_published(0) != -13)
            return error(name, "unprivileged broker invocation", -5);
        uint64_t completion, process;
        memcpy(&completion, uuid, sizeof completion);
        memcpy(&process, uuid + sizeof completion, sizeof process);
        gultall_wait_result result;
        gultall_wait_desc wait = {64, 1, 0, PTR(&completion), 1, 0, PTR(&result), 0};
        if (gultall_console_session(6, completion, 0, 0) != -2 ||
            gultall_process_wait(PTR(&wait)) != 0 ||
            result.kind != GULTALL_PROCESS_EXITED || result.process_id != process ||
            result.status != 0 ||
            gultall_handle_close(completion) != 0)
            return error(name, "broker completion", -5);
        return finish(text("M37a client completion PASS\n") ? 0 : 1);
    }
#endif
    bool written;
    if (operation == RUNAS_STATUS) {
        static const char *const states[] = {"unavailable", "missing", "invalid", "empty", "configured"};
        if (uuid[0] >= sizeof states / sizeof *states)
            return error(name, "invalid status reply", -74);
        int64_t service = open_service("runas");
        if (service >= 0) gultall_handle_close(service);
        else if (service != -2 && service != -13) return error(name, "runas service lookup", service);
        written = text(service >= 0 ? "Runas service available.\n" : "Runas service unavailable.\n")
            && text("Delegation policy ") && text(states[uuid[0]]) && text(".\n");
    } else if (operation == ADMIN_STATUS || operation == SIGN_IN_STATUS) {
        written = text(uuid[0] ? "Administrator sign-in enabled.\n" : "Administrator sign-in disabled.\n")
            && (operation == SIGN_IN_STATUS || text(uuid[1] ? "Delegation policy present.\n" : "Delegation policy unavailable.\n"));
    } else {
        written = operation >= 4 && operation <= 8 ? show_uuid(uuid) : text("Account updated.\n");
    }
    return finish(written ? 0 : 1);
}
