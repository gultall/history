#include "error_text.h"

/* C ABI entry for Rust commands. The returned string has static lifetime. */
const char *command_error_text(uint64_t code) {
    return native_error_text(code);
}
