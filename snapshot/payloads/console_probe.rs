#![no_std]
#![no_main]
extern crate gultall_syscall as p;
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: static resident bytes; native process exit never returns.
    unsafe {
        p::console_write(b"CONSOLE Rust FAIL\n".as_ptr() as u64, 18);
        p::exit_status(91)
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn payload_main(startup: &p::StartupConsole) -> i32 {
    let endpoint = startup.console_input;
    assert_eq!(startup.base.base.version, 4);
    assert!(endpoint != 0);
    let mut d = p::ConsoleDesc {
        size: 64,
        version: 1,
        operation: 5,
        handle: endpoint,
        argument: 0,
        rights: 0,
        reserved: [0; 2],
    };
    // SAFETY: complete immutable kernel startup and resident local descriptors;
    // every operation targets this process's explicitly granted endpoint.
    unsafe {
        assert_eq!(p::console_session(&d), 1);
        assert!(p::console_control(1) > 0);
        d.version = 99;
        assert_eq!(p::console_session(&d), -95);
        d.version = 1;
        d.reserved[0] = 1;
        assert_eq!(p::console_session(&d), -22);
        d.reserved[0] = 0;
        d.handle = 0;
        assert_eq!(p::console_session(&d), -9);
        d.handle = endpoint;
        d.operation = 4;
        assert_eq!(p::console_session(&d), 0);
        assert_eq!(p::console_session(&d), 0);
        d.operation = 5;
        assert_eq!(p::console_session(&d), 3);
        // Output remains authorized after the input lease terminates.
        assert_eq!(
            p::console_write(b"CONSOLE Rust PASS\n".as_ptr() as u64, 18),
            18
        );
    }
    0
}
