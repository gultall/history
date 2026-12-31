//! Native negative witness for delegates launched while init can report boot progress.
use gultall_syscall as p;

pub(crate) fn assert_denied(marker: &[u8]) {
    let text = b"Unauthorized service boot report";
    // SAFETY: this static, counted ASCII message stays readable through return.
    let result =
        unsafe { p::startup_report(p::STARTUP_STAGE, text.as_ptr() as u64, text.len() as u64) };
    assert_eq!(result, -13);
    crate::desktop::log(marker);
}
