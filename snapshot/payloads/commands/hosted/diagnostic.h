#ifndef GULTALL_HOSTED_DIAGNOSTIC_H
#define GULTALL_HOSTED_DIAGNOSTIC_H

#include <errno.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static inline void diagnostic(int error, const char *format, va_list args) {
    vfprintf(stderr, format, args);
    if (error)
        fprintf(stderr, ": %s", strerror(error));
    fputc('\n', stderr);
}

#define HOSTED_DIAGNOSTIC(name, report_error) \
    static inline __attribute__((format(printf, 1, 2))) \
    void name(const char *format, ...) { \
        int error = (report_error) ? errno : 0; \
        va_list args; \
        va_start(args, format); \
        diagnostic(error, format, args); \
        va_end(args); \
    }

#define HOSTED_FATAL(name, report_error) \
    static inline __attribute__((format(printf, 2, 3))) \
    _Noreturn void name(int status, const char *format, ...) { \
        int error = (report_error) ? errno : 0; \
        va_list args; \
        va_start(args, format); \
        diagnostic(error, format, args); \
        va_end(args); \
        exit(status); \
    }

HOSTED_DIAGNOSTIC(warn, 1)
HOSTED_DIAGNOSTIC(warnx, 0)
HOSTED_FATAL(err, 1)
HOSTED_FATAL(errx, 0)

#undef HOSTED_DIAGNOSTIC
#undef HOSTED_FATAL

#endif
