//! A startup service using the Rust call-41 wrapper.
#![no_std]
#![no_main]
extern crate gultall_syscall as p;
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    p::exit_status(127)
}
#[unsafe(no_mangle)]
pub extern "C" fn payload_main(_: *const p::Startup) -> i32 {
    // SAFETY: literals remain readable; null probes exercise checked user copies.
    unsafe {
        if p::startup_report(p::STARTUP_COMPLETE, 0, 1) != -13
            || p::startup_report(p::STARTUP_SERVICES_READY, 0, 1) != -13
            || p::startup_report(0, 0, 1) != -14
            || p::startup_report(0, b"Rust startup ready".as_ptr() as u64, 18) != 0
        {
            return 127;
        }
        p::console_write(b"M12C Rust startup ABI PASS\n".as_ptr() as u64, 27);
    }
    0
}
