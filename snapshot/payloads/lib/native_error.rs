//! Readable descriptions of native syscall errors for command diagnostics.
use core::ffi::{CStr, c_char};

unsafe extern "C" {
    fn command_error_text(code: u64) -> *const c_char;
}

pub fn reason(code: i64) -> &'static str {
    // SAFETY: the native table returns a static, NUL-terminated string for every code.
    unsafe { CStr::from_ptr(command_error_text(code.unsigned_abs())) }
        .to_str()
        .unwrap_or("Unknown error")
}
