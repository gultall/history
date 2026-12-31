/* Toybox 0.8.12 toys/posix/unlink.c.
 * Copyright 2011 Rob Landley <rob@landley.net>
 */
#include "gultall.h"

int payload_main(const gultall_startup *startup) {
    const char *const *argv = (const void *)startup->argv;
    int64_t result = gultall_posix_unlink(argv[1]);
    return result < 0 ? error("unlink", argv[1], result) : 0;
}
