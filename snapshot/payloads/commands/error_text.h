#ifndef GULTALL_COMMAND_ERROR_TEXT_H
#define GULTALL_COMMAND_ERROR_TEXT_H

#include <stdint.h>

/* These are native errno magnitudes. Unknown codes still print numerically. */
static inline const char *native_error_text(uint64_t code) {
    switch (code) {
    case 1: return "Operation not permitted";
    case 2: return "No such file or directory";
    case 3: return "No such process";
    case 4: return "Interrupted";
    case 5: return "Input/output error";
    case 6: return "No such device or address";
    case 7: return "Argument list too long";
    case 8: return "Executable format error";
    case 9: return "Bad handle";
    case 10: return "No child process";
    case 11: return "Resource temporarily unavailable";
    case 12: return "Out of memory";
    case 13: return "Permission denied";
    case 14: return "Invalid memory address";
    case 16: return "Device or resource busy";
    case 17: return "File exists";
    case 18: return "Cross-device operation";
    case 19: return "No such device";
    case 20: return "Not a directory";
    case 21: return "Is a directory";
    case 22: return "Invalid argument";
    case 24: return "Too many open handles";
    case 25: return "Inappropriate device operation";
    case 27: return "File too large";
    case 28: return "No space left on device";
    case 29: return "Illegal seek";
    case 30: return "Read-only filesystem";
    case 31: return "Too many links";
    case 32: return "Broken pipe";
    case 34: return "Result out of range";
    case 36: return "Name too long";
    case 38: return "Function not implemented";
    case 39: return "Directory not empty";
    case 40: return "Too many symbolic links";
    case 61: return "No data available";
    case 74: return "Invalid data format";
    case 75: return "Value too large";
    case 84: return "Invalid byte sequence";
    case 95: return "Operation not supported";
    case 110: return "Operation timed out";
    case 116: return "Stale file or directory reference";
    case 125: return "Operation canceled";
    default: return "Unknown error";
    }
}

#endif
