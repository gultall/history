#include "common.h"
#include "../user_memory.h"

#ifndef GULTALL_WHOAMI
static void print_tag(const unsigned char *uuid) {
    static const char digits[] = "0123456789abcdef";
    char tag[36];
    unsigned at = 0;
    for (unsigned i = 0; i < 16; ++i) {
        if (i == 4 || i == 6 || i == 8 || i == 10)
            tag[at++] = '-';
        tag[at++] = digits[uuid[i] >> 4];
        tag[at++] = digits[uuid[i] & 15];
    }
    put(tag, sizeof tag);
}
#endif

int payload_main(const gultall_startup *startup) {
#ifdef GULTALL_WHOAMI
    const char *command = "whoami";
#else
    const char *command = "id";
#endif
    if (startup->argc != 1)
        return usage(command);

    user_buffer buffer = {0};
    int64_t length;
    do {
        length = gultall_self_identity(0, 0);
        if (length < 0)
            break;
        if (!user_grow(&buffer, (uint64_t)length)) {
            length = -12;
            break;
        }
        length = gultall_self_identity(buffer.data, buffer.capacity);
    } while (length == -34);

    int result;
    if (length < 0) {
        result = error(command, "effective account", length);
    } else {
        const gultall_identity_header *identity = (const void *)buffer.data;
#ifdef GULTALL_WHOAMI
        put(identity->name, identity->name_bytes);
#else
        text("uid=");
        number(identity->account);
        text("(");
        put(identity->name, identity->name_bytes);
        text(") tags=");
        for (uint64_t i = sizeof(*identity); i < (uint64_t)length; i += 16) {
            if (i != sizeof(*identity))
                text(",");
            print_tag(buffer.data + i);
        }
#endif
        text("\n");
        result = !flush();
    }
    user_free(&buffer);
    return result;
}
