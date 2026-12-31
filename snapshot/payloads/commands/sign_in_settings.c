#include "common.h"

static int64_t submit(const unsigned char *bytes, uint64_t size) {
    gultall_login_desc login = {
        .size = sizeof login, .version = 1, .operation = GULTALL_LOGIN_LOOKUP_DIRECTORY,
    };
    int64_t directory = gultall_login_control(&login);
    if (directory < 0) return directory;
    static const char name[] = "sign-in-settings";
    gultall_open_desc open = {
        sizeof open, 1, 0, (uint64_t)directory, PTR(name), sizeof name - 1,
        GULTALL_ENDPOINT, GULTALL_SEND,
    };
    int64_t service = gultall_object_open(PTR(&open));
    gultall_handle_close((uint64_t)directory);
    if (service < 0) return service == -2 ? -13 : service;
    gultall_endpoint_desc create = {sizeof create, 1, 0, 1, 8};
    int64_t reply = gultall_endpoint_create(PTR(&create));
    int64_t result = reply;
    if (reply >= 0) {
        gultall_attachment attachment = {(uint64_t)reply, GULTALL_SEND | GULTALL_SHUTDOWN};
        gultall_send_ex_desc send = {sizeof send, 1, 0, (uint64_t)service,
                                  PTR(bytes), size, PTR(&attachment), 1};
        result = gultall_message_send_ex(PTR(&send));
        if (result >= 0) {
            int64_t status = -5;
            gultall_message_desc read = {sizeof read, 1, 0, (uint64_t)reply,
                                       PTR(&status), sizeof status};
            result = gultall_message_receive(PTR(&read));
            if (result >= 0) result = result == sizeof status ? status : -5;
        }
        gultall_handle_close((uint64_t)reply);
    }
    gultall_handle_close((uint64_t)service);
    return result;
}

int payload_main(const gultall_startup *startup) {
    unsigned char request[33];
    uint64_t size = 1;
#ifdef GULTALL_REPAIR_SIGN_IN
    (void)startup;
    const char *name = "repair-sign-in";
    request[0] = 3;
#else
    const char *name = "automatic-login";
    (void)startup;
    const char *operation = native_command_result.interface->id;
    if (user_equal(operation, "off")) {
        request[0] = 1;
    } else if (user_equal(operation, "set")) {
        const char *const *args = (const void *)native_command_result.operands.data;
        uint64_t len = user_strlen(args[0]);
        if (len == 0 || len > sizeof request - 1) return error(name, "invalid username", -22);
        request[0] = 2;
        for (uint64_t i = 0; i < len; ++i) request[size++] = args[0][i];
    } else {
        return usage("automatic-login {off | set USER}");
    }
#endif
    int64_t result = submit(request, size);
    if (result != 0) return error(name, "could not update sign-in settings", result);
    return finish(text("Sign-in settings updated. Restart to apply.\n") ? 0 : 1);
}
