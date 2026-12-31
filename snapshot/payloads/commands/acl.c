#include "common.h"

enum { POLICY_HEADER = 4, RULE_BYTES = 20, VALUE_HEADER = 20,
       ACCOUNT_NAME = 20, ACCOUNT_UUID = 30 };
static unsigned char bytes[GULTALL_ACL_MAX_BYTES];

/* Request a public account label or stable UUID from init. */
static int64_t account_lookup(unsigned operation, const void *input, uint64_t len,
                              unsigned char *output) {
    if (!len || len > 32) return -22;
    const char name[] = "account-management";
    gultall_login_desc lookup = {
        .size = sizeof lookup, .version = 1, .operation = GULTALL_LOGIN_LOOKUP_DIRECTORY,
    };
    int64_t directory = gultall_login_control(&lookup);
    if (directory < 0) return directory;
    gultall_open_desc open = {
        sizeof open, 1, 0, (uint64_t)directory, PTR(name), sizeof name - 1,
        GULTALL_ENDPOINT, GULTALL_SEND,
    };
    int64_t service = gultall_object_open(PTR(&open));
    gultall_handle_close(directory);
    if (service < 0) return service;
    struct { int64_t status; unsigned char payload[56]; } response = {0};
    uint64_t expected = operation == ACCOUNT_NAME ? sizeof response : 24;
    gultall_endpoint_ex_desc create = {sizeof create, 1, 0, 1, expected, 0};
    int64_t reply = gultall_endpoint_create_ex(PTR(&create));
    int64_t result = reply;
    if (reply >= 0) {
        unsigned char request[292] = {operation, len};
        memcpy(request + 2, input, len);
        gultall_attachment attachment = {(uint64_t)reply, GULTALL_SEND | GULTALL_SHUTDOWN};
        gultall_send_ex_desc send = {sizeof send, 1, 0, (uint64_t)service,
                                       PTR(request), sizeof request, PTR(&attachment), 1};
        result = gultall_message_send_ex(PTR(&send));
        if (result >= 0) {
            gultall_message_desc receive = {sizeof receive, 1, 0, (uint64_t)reply,
                                              PTR(&response), expected};
            result = gultall_message_receive(PTR(&receive));
            if (result == (int64_t)expected) {
                result = response.status;
                if (operation == ACCOUNT_NAME && result > 0 && result <= 32)
                    memcpy(output, response.payload, result);
                else if (operation == ACCOUNT_UUID && result == 0)
                    memcpy(output, response.payload, 16);
                else if (result >= 0)
                    result = -74;
            } else if (result >= 0) {
                result = -74;
            }
        }
        gultall_handle_close(reply);
    }
    gultall_handle_close(service);
    return result;
}

static int hex_digit(unsigned char c) {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    if (c >= 'A' && c <= 'F') return c - 'A' + 10;
    return -1;
}

static bool print_uuid(const unsigned char *uuid) {
    const char hex[] = "0123456789abcdef";
    char output[32];
    for (unsigned i = 0; i < 16; ++i) {
        output[i * 2] = hex[uuid[i] >> 4];
        output[i * 2 + 1] = hex[uuid[i] & 15];
    }
    return put(output, sizeof output);
}

static bool print_rights(unsigned mask) {
    const char letters[] = "rwxm";
    if (!mask) return text("none");
    for (unsigned i = 0; i < 4; ++i) {
        if ((mask & (1u << i)) && !put(&letters[i], 1)) return false;
    }
    return true;
}

static int rights(const char *text, uint64_t len) {
    if (len == 4 && text[0] == 'n' && text[1] == 'o' &&
        text[2] == 'n' && text[3] == 'e') return 0;
    if (!len) return -1;
    unsigned mask = 0;
    for (uint64_t i = 0; i < len; ++i) {
        unsigned bit;
        switch (text[i]) {
        case 'r': bit = 1; break;
        case 'w': bit = 2; break;
        case 'x': bit = 4; break;
        case 'm': bit = 8; break;
        default: return -1;
        }
        if (mask & bit) return -1;
        mask |= bit;
    }
    return mask;
}

static bool read_uuid(const char *operand, unsigned char *rule) {
    bool nonzero = false;
    for (unsigned i = 0; i < 16; ++i) {
        int hi = hex_digit(operand[i * 2]), lo = hex_digit(operand[i * 2 + 1]);
        if (hi < 0 || lo < 0) return false;
        rule[i] = hi * 16 + lo;
        nonzero |= rule[i] != 0;
    }
    return nonzero;
}

static bool read_masks(const char *operand, unsigned char *rule) {
    uint64_t len = user_strlen(operand);
    uint64_t separator = 0;
    while (separator < len && operand[separator] != ':') ++separator;
    if (separator == len) return false;
    int allow = rights(operand, separator);
    int deny = rights(operand + separator + 1, len - separator - 1);
    if (allow < 0 || deny < 0 || !(allow | deny) || (allow & deny)) return false;
    rule[16] = allow;
    rule[17] = deny;
    return true;
}

static int uuid_order(const unsigned char *a, const unsigned char *b) {
    for (unsigned i = 0; i < 16; ++i) {
        if (a[i] != b[i]) return (int)a[i] - (int)b[i];
    }
    return (int)a[18] - (int)b[18];
}

static int64_t add_rule(unsigned char rule[RULE_BYTES], uint64_t *count) {
    if (*count == (sizeof bytes - POLICY_HEADER) / RULE_BYTES) return -28;
    uint64_t at = POLICY_HEADER + *count * RULE_BYTES;
    uint64_t insert = at;
    while (insert > POLICY_HEADER) {
        int order = uuid_order(&bytes[insert - RULE_BYTES], rule);
        if (order == 0) return -22;
        if (order < 0) break;
        insert -= RULE_BYTES;
    }
    while (at > insert) {
        memcpy(&bytes[at], &bytes[at - RULE_BYTES], RULE_BYTES);
        at -= RULE_BYTES;
    }
    memcpy(&bytes[insert], rule, RULE_BYTES);
    ++*count;
    return 0;
}

static int64_t encode(const char *const *args, uint64_t count, bool merge, uint64_t *flags) {
    int owner = -1, world = -1;
    uint64_t rules = 0, i = 0;
    // Retain the positional replacement syntax for existing shell scripts.
    bool positional = !merge && count && args[0][0] != '-';
    if (positional) {
        if (count < 2) return -22;
        owner = rights(args[0], user_strlen(args[0]));
        world = rights(args[1], user_strlen(args[1]));
        if (owner < 0 || world < 0) return -22;
        i = 2;
    }
    for (; i < count; ++i) {
        const char *option = args[i];
        unsigned char rule[RULE_BYTES] = {0};
        if (positional) {
            if (user_strlen(option) <= 32 || option[32] != ':' ||
                !read_uuid(option, rule) || !read_masks(option + 33, rule)) return -22;
        } else if (user_equal(option, "--nofollow")) {
            if (*flags) return -22;
            *flags = GULTALL_ACL_NOFOLLOW;
            continue;
        } else if (user_equal(option, "--owner") || user_equal(option, "--world")) {
            int *mask = user_equal(option, "--owner") ? &owner : &world;
            if (++i == count || *mask >= 0) return -22;
            *mask = rights(args[i], user_strlen(args[i]));
            if (*mask < 0) return -22;
            continue;
        } else {
            bool remove_tag = merge && user_equal(option, "--remove-tag");
            bool remove_user = merge && user_equal(option, "--remove-user");
            bool remove_uuid = merge && user_equal(option, "--remove-user-uuid");
            bool named = user_equal(option, "--user") || remove_user;
            bool user_uuid = user_equal(option, "--user-uuid") || remove_uuid;
            if ((!named && !user_uuid && !remove_tag && !user_equal(option, "--tag")) ||
                ++i == count) return -22;
            if (named) {
                int64_t found = account_lookup(ACCOUNT_UUID, args[i], user_strlen(args[i]), rule);
                if (found < 0) return found;
            } else if (user_strlen(args[i]) != 32 || !read_uuid(args[i], rule)) {
                return -22;
            }
            rule[18] = named || user_uuid;
            if (!remove_tag && !remove_user && !remove_uuid &&
                (++i == count || !read_masks(args[i], rule))) return -22;
        }
        int64_t result = add_rule(rule, &rules);
        if (result < 0) return result;
    }
    if (merge ? (owner < 0 && world < 0 && !rules) : (owner < 0 || world < 0)) return -22;
    bytes[0] = owner < 0 ? 255 : owner;
    bytes[1] = world < 0 ? 255 : world;
    bytes[2] = rules;
    bytes[3] = rules >> 8;
    return POLICY_HEADER + rules * RULE_BYTES;
}

static bool show_policy(const char *label, uint64_t *offset, uint64_t length) {
    uint64_t at = *offset;
    if (length - at < POLICY_HEADER) return false;
    unsigned count = bytes[at + 2] | (unsigned)bytes[at + 3] << 8;
    if ((length - at - POLICY_HEADER) / RULE_BYTES < count) return false;
    if (!text(label) || !text(" owner=") || !print_rights(bytes[at]) ||
        !text(" world=") || !print_rights(bytes[at + 1]) || !text("\n")) return false;
    at += POLICY_HEADER;
    for (unsigned i = 0; i < count; ++i) {
        if (!text("  ")) return false;
        if (bytes[at + 18] == 1) {
            unsigned char name[32];
            int64_t count = account_lookup(ACCOUNT_NAME, &bytes[at], 16, name);
            if (!text("user ") || (count > 0 && (!put((const char *)name, count) || !text(" "))))
                return false;
        }
        if (!print_uuid(&bytes[at]) || !text(" allow=") ||
            !print_rights(bytes[at + 16]) || !text(" deny=") ||
            !print_rights(bytes[at + 17]) || !text("\n")) return false;
        at += RULE_BYTES;
    }
    *offset = at;
    return true;
}

static bool show(uint64_t length) {
    uint64_t offset = VALUE_HEADER;
    if (length < offset || (bytes[0] != 1 && bytes[0] != 2) || bytes[1] > 1) return false;
    if (!text("owner ") || !print_uuid(&bytes[4]) || !text("\n") ||
        !show_policy("access", &offset, length)) return false;
    if (bytes[1] && (!show_policy("default-file", &offset, length) ||
                     !show_policy("default-directory", &offset, length))) return false;
    return offset == length && flush();
}

static int acl_usage(void) {
    return usage("acl [--nofollow] get PATH\n"
                 "       acl [--nofollow] set|default-file|default-directory PATH --owner MASK --world MASK [--tag UUID ALLOW:DENY | --user NAME ALLOW:DENY ...]\n"
                 "       acl [--nofollow] edit PATH [--owner MASK] [--world MASK] [--tag UUID ALLOW:DENY | --user NAME ALLOW:DENY ...] [--remove-tag UUID | --remove-user NAME ...]");
}

int payload_main(const gultall_startup *startup) {
    const char *const *args = (const void *)startup->argv;
    uint64_t count = startup->argc, i = 1, flags = 0;
    if (i < count && user_equal(args[i], "--nofollow")) {
        flags = GULTALL_ACL_NOFOLLOW;
        ++i;
    }
    if (i >= count) return acl_usage();
    const char *action = args[i++];
    if (i < count && user_equal(args[i], "--nofollow")) {
        if (flags) return acl_usage();
        flags = GULTALL_ACL_NOFOLLOW;
        ++i;
    }
    bool literal = i < count && user_equal(args[i], "--");
    if (literal) ++i;
    if (i == count || (!literal && args[i][0] == '-')) return acl_usage();
    const char *path = args[i++];
    gultall_fs_acl_desc descriptor = {sizeof descriptor, 1, flags, 0,
                                   PTR(path), user_strlen(path), PTR(bytes), sizeof bytes};
    if (user_equal(action, "get")) {
        if (i < count && !descriptor.flags && user_equal(args[i], "--nofollow")) {
            descriptor.flags = GULTALL_ACL_NOFOLLOW;
            ++i;
        }
        if (i != count) return acl_usage();
        descriptor.flags |= GULTALL_ACL_TYPED;
        descriptor.operation = GULTALL_ACL_INSPECT;
        int64_t result = gultall_fs_acl(&descriptor);
        if (result < 0) return error("acl", path, result);
        return show(result) ? 0 : 1;
    }
    if (user_equal(action, "set")) descriptor.operation = GULTALL_ACL_SET_ACCESS;
    else if (user_equal(action, "edit")) descriptor.operation = GULTALL_ACL_EDIT_ACCESS;
    else if (user_equal(action, "default-file")) descriptor.operation = GULTALL_ACL_SET_DEFAULT_FILE;
    else if (user_equal(action, "default-directory")) descriptor.operation = GULTALL_ACL_SET_DEFAULT_DIRECTORY;
    else return acl_usage();
    int64_t len = encode(args + i, count - i, descriptor.operation == GULTALL_ACL_EDIT_ACCESS, &descriptor.flags);
    if (len == -22) return acl_usage();
    if (len < 0) return error("acl", path, len);
    descriptor.flags |= GULTALL_ACL_TYPED;
    descriptor.bytes = len;
    int64_t result = gultall_fs_acl(&descriptor);
    return result < 0 ? error("acl", path, result) : 0;
}
