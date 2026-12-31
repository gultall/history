#![no_std]
#![no_main]

mod desktop;
#[path = "lib/password.rs"]
mod password;
#[path = "lib/secret.rs"]
mod secret;

#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    gultall_syscall::exit_status(1)
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(_: &gultall_syscall::Startup) -> i32 {
    match desktop::thread_with_stack(probe_start, 0, 64 * 1024) {
        // SAFETY: the handle stays owned through join, which returns the probe status.
        Ok(thread) => unsafe { gultall_syscall::thread_join(thread.0) as i32 },
        Err(_) => 1,
    }
}

desktop::entry!(probe_start, probe);
extern "C" fn probe(_: u64) -> ! {
    // Argon2id v19, m=65536, t=3, p=4. The digest is also produced by libargon2.
    let salt = b"m32a-sample-salt";
    let hash = [
        0x30, 0x2a, 0x63, 0x30, 0xbd, 0x68, 0x47, 0x9c, 0x0b, 0x59, 0xd7, 0x40, 0x2e, 0x1d, 0xf7,
        0x14, 0x43, 0x95, 0x34, 0x43, 0xa5, 0xe1, 0x56, 0xa4, 0x5b, 0xa9, 0x78, 0x36, 0x73, 0x36,
        0xcc, 0x1e,
    ];
    let mut good = *b"correct horse";
    let mut wrong = *b"correct house";
    assert_eq!(password::verify(&mut good, salt, &hash), Ok(true));
    assert_eq!(password::verify(&mut wrong, salt, &hash), Ok(false));
    assert_eq!(good, [0; 13]);
    assert_eq!(wrong, [0; 13]);
    password::salt().unwrap();
    let result = b"M32a guest Argon2id verifier PASS\n";
    // SAFETY: the static message stays readable for the console call.
    let written =
        unsafe { gultall_syscall::console_write(result.as_ptr() as u64, result.len() as u64) };
    // SAFETY: the probe owns no resources that need destruction at thread exit.
    unsafe { gultall_syscall::thread_exit(u64::from(written != result.len() as i64)) }
}
