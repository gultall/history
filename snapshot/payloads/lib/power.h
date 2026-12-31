#ifndef GULTALL_POWER_H
#define GULTALL_POWER_H

#include <stdbool.h>
#include "gultall.h"

/* Init replies with a preflight errno or remount success. If delivery fails,
 * it shuts down the private reply endpoint, which returns EPIPE when empty. */
static inline int64_t user_power_request(uint64_t endpoint, uint64_t action) {
    if (!endpoint) return -13;
    gultall_endpoint_desc create = {sizeof create, 1, 0, 1, sizeof(int64_t)};
    int64_t reply = gultall_endpoint_create((uint64_t)&create);
    if (reply < 0) return reply;
    gultall_attachment reply_grant = {reply, GULTALL_SEND | GULTALL_SHUTDOWN};
    gultall_send_ex_desc send = {sizeof send, 1, 0, endpoint, (uint64_t)&action,
        sizeof action, (uint64_t)&reply_grant, 1};
    int64_t result = gultall_message_send_ex((uint64_t)&send);
    if (result >= 0) {
        int64_t reply_code = 0;
        gultall_message_desc receive = {sizeof receive, 1, 0, reply,
            (uint64_t)&reply_code, sizeof reply_code};
        result = gultall_message_receive((uint64_t)&receive);
        if (result >= 0) {
            bool valid = reply_code < 0 || (action == GULTALL_POWER_REMOUNT_ROOT && reply_code == 0);
            result = result == sizeof reply_code && valid ? reply_code : -5;
        }
    }
    gultall_handle_close(reply);
    return result;
}

#endif
