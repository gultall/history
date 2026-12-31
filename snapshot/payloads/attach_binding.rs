#![no_std]
#![no_main]
extern crate gultall_syscall as p;
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: qualification assertion hook has no memory arguments.
    unsafe {
        p::raw(0x1ff, 0, 0, 0);
        p::exit();
    }
}
fn check(value: bool) {
    if !value {
        // SAFETY: qualification assertion hook has no memory arguments.
        unsafe {
            p::raw(0x1ff, 0, 0, 0);
            p::exit();
        }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn payload_main(_: *const p::Startup) -> i32 {
    // SAFETY: all descriptors/outputs are live initialized resident stack ranges,
    // disjoint where required. No concurrent mutations or VM changes occur.
    unsafe {
        let ep = p::EndpointExDesc {
            size: 48,
            version: 1,
            flags: 0,
            slots: 1,
            maximum: 8,
            attachments: 1,
        };
        let queue = p::endpoint_create_ex(&ep as *const _ as u64);
        check(queue > 0);
        let sd = p::SemaphoreDesc {
            size: 40,
            version: 1,
            flags: 0,
            initial: 1,
            maximum: 1,
        };
        let sem = p::semaphore_create(&sd as *const _ as u64);
        check(sem > 0);
        let attachment = p::Attachment {
            handle: sem as u64,
            rights: 2,
        };
        let send = p::SendExDesc {
            size: 64,
            version: 1,
            flags: 0,
            endpoint: queue as u64,
            buffer: 0,
            bytes: 0,
            attachments: &attachment as *const _ as u64,
            count: 1,
        };
        check(p::message_send_ex(&send as *const _ as u64) == 0);
        check(p::handle_close(sem as u64) == 0);
        p::raw(0x147, 0, 0, 0);
        let mut handle = 0u64;
        let mut result = p::MessageResult {
            bytes: 99,
            handles: 99,
        };
        let recv = p::ReceiveExDesc {
            size: 72,
            version: 1,
            flags: 0,
            endpoint: queue as u64,
            buffer: 0,
            bytes: 0,
            handles: &mut handle as *mut _ as u64,
            count: 1,
            result: &mut result as *mut _ as u64,
        };
        check(p::message_receive_ex(&recv as *const _ as u64) == 0);
        check(result.bytes == 0 && result.handles == 1);
        check(p::semaphore_release(handle) == -13);
        check(p::semaphore_acquire(handle) == 0);
        check(p::handle_close(handle) == 0);
        check(p::handle_close(queue as u64) == 0);
        p::raw(0x147, 1, 0, 0);
        p::exit();
    }
}
