/* Adapted from Toybox 0.8.12 toys/lsb/seq.c.
 * Copyright 2006 Rob Landley <rob@landley.net>
 * Distributed under the Toybox license. See ../LICENSE. */
#include "../../../payloads/commands/hosted/input.h"
#include <inttypes.h>
#include <limits.h>
#include <stdbool.h>

enum { MAX_SCALE = 18 };

struct decimal {
    uint64_t magnitude;
    int scale;
    bool negative;
};

static struct decimal parse_number(const char *arg) {
    const char *at = arg;
    bool negative = *at == '-';
    if (*at == '-' || *at == '+')
        ++at;
    uint64_t magnitude = 0;
    bool dot = false, digit_seen = false;
    int scale = 0;
    for (;; ++at) {
        if (*at == '.' && !dot) {
            dot = true;
            continue;
        }
        if (*at < '0' || *at > '9')
            break;
        unsigned digit = *at - '0';
        if (magnitude > (UINT64_MAX - digit) / 10 || (dot && scale == INT_MAX))
            errx(2, "number out of range: %s", arg);
        magnitude = magnitude * 10 + digit;
        if (dot)
            ++scale;
        digit_seen = true;
    }
    if (digit_seen && (*at == 'e' || *at == 'E')) {
        char *end;
        errno = 0;
        long exponent = strtol(at + 1, &end, 10);
        if (end == at + 1 || errno || exponent > INT_MAX || exponent < -INT_MAX ||
            (long)scale - exponent > INT_MAX)
            errx(2, "invalid exponent: %s", arg);
        scale -= (int)exponent;
        at = end;
    }
    if (!digit_seen || *at)
        errx(2, "invalid number: %s", arg);
    if (scale > MAX_SCALE || (magnitude && scale < -MAX_SCALE))
        errx(2, "number out of range: %s", arg);
    return (struct decimal){magnitude, scale, negative};
}

static int64_t scaled(struct decimal value, int scale) {
    uint64_t bound = (uint64_t)INT64_MAX + value.negative;
    if (!value.magnitude)
        return 0;
    for (; value.scale < scale; ++value.scale) {
        if (value.magnitude > bound / 10)
            errx(2, "number out of range at the sequence precision");
        value.magnitude *= 10;
    }
    if (value.magnitude > bound)
        errx(2, "number out of range at the sequence precision");
    return value.negative ? -(int64_t)(value.magnitude - 1) - 1 : (int64_t)value.magnitude;
}

static uint64_t magnitude(int64_t value) {
    return value < 0 ? (uint64_t)(-(value + 1)) + 1 : (uint64_t)value;
}

static int whole_digits(int64_t value, uint64_t unit) {
    int digits = 1 + (value < 0);
    for (uint64_t n = magnitude(value) / unit; n >= 10; n /= 10)
        ++digits;
    return digits;
}

int main(int argc, char **argv) {
    const char *separator = "\n";
    bool pad = false;
    int at = 1;
    for (; at < argc; ++at) {
        const char *arg = argv[at];
        if (!strcmp(arg, "-w")) pad = true;
        else if (!strcmp(arg, "-s") && at + 1 < argc) separator = argv[++at];
        else if (!strcmp(arg, "--")) {
            ++at;
            break;
        } else break;
    }

    int operands = argc - at;
    if (operands < 1 || operands > 3)
        errx(2, "usage: seq [-w] [-s SEPARATOR] [FIRST [STEP]] LAST");
    const struct decimal one = {.magnitude = 1};
    struct decimal start = operands > 1 ? parse_number(argv[at]) : one;
    struct decimal increment = operands == 3 ? parse_number(argv[at + 1]) : one;
    struct decimal end = parse_number(argv[argc - 1]);
    int scale = start.scale > increment.scale ? start.scale : increment.scale;
    if (scale < end.scale)
        scale = end.scale;
    if (scale < 0)
        scale = 0;
    uint64_t unit = 1;
    for (int i = 0; i < scale; ++i)
        unit *= 10;

    /* Retain Toybox's directional sequence and common display width. Use a
     * common decimal unit so each step lands exactly at its decimal value. */
    int64_t first = scaled(start, scale);
    int64_t step = scaled(increment, scale);
    int64_t last = scaled(end, scale);
    if (!step)
        errx(2, "zero increment");
    if ((step > 0 && first > last) || (step < 0 && first < last))
        return 0;
    int width = 0;
    if (pad) {
        int a = whole_digits(first, unit);
        int b = whole_digits(last, unit);
        width = a > b ? a : b;
    }
    for (int64_t value = first;;) {
        uint64_t abs = magnitude(value);
        if ((value < 0 && putchar('-') == EOF) ||
            printf("%0*" PRIu64, width ? width - (value < 0) : 0, abs / unit) < 0 ||
            (scale && printf(".%0*" PRIu64, scale, abs % unit) < 0))
            err(1, "stdout");
        int64_t next;
        if (__builtin_add_overflow(value, step, &next) ||
            (step > 0 && next > last) || (step < 0 && next < last))
            break;
        if (fputs(separator, stdout) == EOF)
            err(1, "stdout");
        value = next;
    }
    if (putchar('\n') == EOF)
        err(1, "stdout");
    return finish_output(0);
}
