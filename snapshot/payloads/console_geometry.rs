#![no_std]
#![no_main]
extern crate gultall_syscall as p;
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: native test process, static resident bytes; exit never returns.
    unsafe {
        p::console_write(b"GEOMETRY Rust FAIL\n".as_ptr() as u64, 19);
        p::exit()
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn payload_main() -> i32 {
    // SAFETY: pointer-free queries in a native process; static resident output.
    unsafe {
        let columns = p::console_control(1);
        let rows = p::console_control(2);
        assert!(columns > 0 && rows > 0);
        assert_eq!(p::raw(44, 1, u64::MAX, u64::MAX), columns);
        assert_eq!(p::raw(44, 2, u64::MAX, u64::MAX), rows);
        assert_eq!(p::console_control(99), -95);
        p::console_write(b"GEOMETRY Rust PASS\n".as_ptr() as u64, 19);
    }
    0
}
