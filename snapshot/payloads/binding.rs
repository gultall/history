#![no_std]
#![no_main]
extern crate gultall_syscall as p;
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: fixed RX diagnostic bytes; exit terminates this test process.
    unsafe {
        p::console_write(b"BINDING Rust FAIL\n".as_ptr() as u64, 18);
        p::exit()
    }
}
fn check(ok: bool) {
    if !ok {
        // SAFETY: qualification-only assertion hook terminates on failure.
        unsafe {
            p::raw(0x1ff, 0, 0, 0);
            p::exit();
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn payload_main(startup: *const p::Startup) -> i32 {
    // SAFETY: bootstrap provides a private mapped Startup record; stack buffers
    // remain resident/live across synchronous calls. No references escape calls.
    unsafe {
        let dir = (*startup).grant((*startup).grant_count - 1);
        let d = p::EndpointDesc {
            size: 40,
            version: 1,
            flags: 0,
            slots: 1,
            maximum: 8,
        };
        let h = p::endpoint_create(&d as *const _ as u64);
        check(h > 0);
        check(p::object_unlink(h as u64) == -22);
        let publish = p::PublishDesc {
            size: 64,
            version: 1,
            flags: 0,
            directory: dir,
            name: b"rust".as_ptr() as u64,
            name_bytes: 4,
            object: h as u64,
            rights: 1,
        };
        let binding = p::object_publish(&publish as *const _ as u64);
        check(binding > 0);
        check(p::endpoint_shutdown(binding as u64) == -13);
        let mut open = p::OpenDesc {
            size: 64,
            version: 1,
            flags: 0,
            directory: dir,
            name: publish.name,
            name_bytes: 4,
            object_type: p::ENDPOINT,
            rights: 1,
        };
        let plain = p::object_open(&open as *const _ as u64);
        check(plain > 0);
        check(p::object_unlink(plain as u64) == -13);
        open.flags = p::OPEN_UNLINK;
        let owner = p::object_open(&open as *const _ as u64);
        check(owner > 0);
        check(p::handle_close(dir) == 0); // authority was granted on the bound handle
        let mut value = 71u64;
        let mut message = p::MessageDesc {
            size: 48,
            version: 1,
            flags: 0,
            endpoint: owner as u64,
            buffer: &mut value as *mut _ as u64,
            bytes: 8,
        };
        check(p::message_send(&message as *const _ as u64) == 8);
        value = 0;
        p::raw(0x143, 0, 0, 0); // qualification pauses before exhausting real RAM
        check(p::object_unlink(owner as u64) == 0);
        check(p::object_unlink(binding as u64) == -2);
        message.endpoint = h as u64;
        check(p::message_receive(&message as *const _ as u64) == 8 && value == 71);
        check(p::handle_close(binding as u64) == 0);
        check(p::handle_close(owner as u64) == 0);
        check(p::handle_close(plain as u64) == 0);
        check(p::handle_close(h as u64) == 0);
        p::raw(0x140, 0, 0, 0);
        p::exit();
    }
}
