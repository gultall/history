#![no_std]
#![no_main]
extern crate gultall_syscall as p;
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: native process; the static diagnostic is resident and exit never returns.
    unsafe {
        p::console_write(b"PAYLOAD Rust FAIL\n".as_ptr() as u64, 18);
        p::exit()
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn payload_main() -> i32 {
    // SAFETY: descriptors and buffers live on the mapped stack or RX image;
    // fresh VM memory has no outstanding references at release.
    unsafe {
        check(p::wall_time() > 0 || p::wall_time() == -61);
        check(p::console_control(99) == -95);
        for op in 1..=2 {
            let n = p::console_control(op);
            check(n > 0 || n == -95);
        }
        check(p::reserve(1) == -22);
        check(p::handle_close(0) == -9);
        check(p::mutex_create(0) == -14);
        let d = p::MutexDesc {
            size: 32,
            version: 1,
            flags: 0,
            reserved: 0,
        };
        let h = p::mutex_create(&d as *const _ as u64);
        check(h > 0);
        check(p::mutex_lock(h as u64) == 0);
        check(p::mutex_try_lock(h as u64) == -35);
        check(p::mutex_unlock(h as u64) == 0);
        check(p::handle_close(h as u64) == 0);
        let sem = p::SemaphoreDesc {
            size: 40,
            version: 1,
            flags: 0,
            initial: 1,
            maximum: 1,
        };
        let h = p::semaphore_create(&sem as *const _ as u64);
        check(h > 0);
        check(p::semaphore_release(h as u64) == -75);
        check(p::semaphore_acquire(h as u64) == 0);
        check(p::semaphore_release(h as u64) == 0);
        check(p::handle_close(h as u64) == 0);
        check(p::semaphore_acquire(h as u64) == -9);
        let endpoint = p::EndpointDesc {
            size: 40,
            version: 1,
            flags: 0,
            slots: 1,
            maximum: 8,
        };
        let h = p::endpoint_create(&endpoint as *const _ as u64);
        check(h > 0);
        let mut value = 71u64;
        let message = p::MessageDesc {
            size: 48,
            version: 1,
            flags: 0,
            endpoint: h as u64,
            buffer: &mut value as *mut _ as u64,
            bytes: 8,
        };
        check(p::message_send(&message as *const _ as u64) == 8);
        value = 0;
        check(p::message_receive(&message as *const _ as u64) == 8);
        check(value == 71);
        check(p::endpoint_shutdown(h as u64) == 0);
        check(p::message_receive(&message as *const _ as u64) == -32);
        check(p::handle_close(h as u64) == 0);
        let base = p::allocate(0, 4096, 3);
        check(base > 0);
        (base as *mut u64).write_volatile(42);
        check((base as *const u64).read_volatile() == 42);
        check(p::release(base as u64, 4096) == 0);
        check(p::console_write(b"PAYLOAD Rust PASS\n".as_ptr() as u64, 18) == 18);
    }
    0
}

fn check(ok: bool) {
    if !ok {
        // SAFETY: native process; the static diagnostic is resident and exit never returns.
        unsafe {
            p::console_write(b"PAYLOAD Rust FAIL\n".as_ptr() as u64, 18);
            p::exit()
        }
    }
}
