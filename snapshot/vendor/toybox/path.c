/* Toybox 0.8.12 toys/posix/{dirname,basename}.c.
 * Copyright 2011 Rob Landley <rob@landley.net>
 * Copyright 2012 Tryn Mirell <tryn@mirell.org>
 */
#include "gultall.h"

int payload_main(const gultall_startup *startup) {
    const char *const *argv = (const void *)startup->argv;
    uint64_t end = startup->argc;
#ifdef TOYBOX_BASENAME
    const char *suffix = NULL;
    if (flag("suffix")) suffix = command_get(&native_command_result, "suffix")->value;
    else if (!flag("all")) {
        if (end > 3) return usage("basename NAME [SUFFIX]");
        if (end == 3) suffix = argv[--end];
    }
    size_t suffix_size = suffix ? user_strlen(suffix) : 0;
#endif
    for (uint64_t i = 1; i < end; ++i) {
        path_operand path = parse_path_operand(argv[i]);
        if (!path.bytes) text(".");
#ifdef TOYBOX_BASENAME
        else if (!path.end) text("/");
        else {
            const char *name = path.spelling + path.basename;
            size_t size = path.end - path.basename;
            if (suffix_size && suffix_size < size &&
                !bytes_compare((const unsigned char *)name + size - suffix_size, suffix_size,
                               (const unsigned char *)suffix, suffix_size, false))
                size -= suffix_size;
            put(name, size);
        }
#else
        else if (!path.end) text(path.bytes == 2 ? "//" : "/");
        else if (!path.basename) text(".");
        else {
            size_t parent = path.basename;
            if (parent != 2 || path.spelling[0] != '/')
                while (parent > 1 && path.spelling[parent - 1] == '/') --parent;
            put(path.spelling, parent);
        }
#endif
        text("\n");
    }
    return finish(0);
}
