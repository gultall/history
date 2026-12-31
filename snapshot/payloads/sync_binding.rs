#![no_std]
#![no_main]
extern crate gultall_syscall as p;
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: qualification-only assertion hook; exit terminates this process.
    unsafe {
        p::raw(0x1ff, 0, 0, 0);
        p::exit();
    }
}
fn check(ok: bool) {
    if !ok {
        // SAFETY: qualification assertion hook, no user memory arguments.
        unsafe {
            p::raw(0x1ff, 0, 0, 0);
            p::exit();
        }
    }
}
macro_rules! check_eq {
    ($a:expr,$b:expr) => {
        check($a == $b)
    };
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn payload_main(startup: *const p::Startup) -> i32 {
    // SAFETY: kernel provides the mapped startup record. All descriptors and
    // buffers are live/resident stack or RX bytes across synchronous syscalls.
    unsafe {
        let dir = (*startup).grant((*startup).grant_count - 1);
        for kind in [p::MUTEX, p::SEMAPHORE] {
            let md = p::MutexDesc {
                size: 32,
                version: 1,
                flags: 0,
                reserved: 0,
            };
            let sd = p::SemaphoreDesc {
                size: 40,
                version: 1,
                flags: 0,
                initial: 1,
                maximum: 1,
            };
            let h = if kind == p::MUTEX {
                p::mutex_create(&md as *const _ as u64)
            } else {
                p::semaphore_create(&sd as *const _ as u64)
            };
            check(h > 0);
            let publish = p::PublishDesc {
                size: 64,
                version: 1,
                flags: 0,
                directory: dir,
                name: b"rust-sync".as_ptr() as u64,
                name_bytes: 9,
                object: h as u64,
                rights: p::ACQUIRE | p::RELEASE,
            };
            let b = p::object_publish(&publish as *const _ as u64);
            check(b > 0);
            let mut open = p::OpenDesc {
                size: 64,
                version: 1,
                flags: 0,
                directory: dir,
                name: publish.name,
                name_bytes: 9,
                object_type: kind,
                rights: p::ACQUIRE,
            };
            let acquire = p::object_open(&open as *const _ as u64);
            check(acquire > 0);
            check_eq!(
                if kind == p::MUTEX {
                    p::mutex_unlock(acquire as u64)
                } else {
                    p::semaphore_release(acquire as u64)
                },
                -13
            );
            check_eq!(
                if kind == p::MUTEX {
                    p::mutex_lock(acquire as u64)
                } else {
                    p::semaphore_acquire(acquire as u64)
                },
                0
            );
            open.rights = p::RELEASE;
            let release = p::object_open(&open as *const _ as u64);
            check(release > 0);
            check_eq!(p::object_unlink(release as u64), -13);
            check_eq!(p::object_unlink(b as u64), 0);
            check_eq!(
                if kind == p::MUTEX {
                    p::mutex_unlock(release as u64)
                } else {
                    p::semaphore_release(release as u64)
                },
                0
            );
            for handle in [h, b, acquire, release] {
                check_eq!(p::handle_close(handle as u64), 0);
            }
        }
        p::raw(0x146, 3, 0, 0);
        p::exit();
    }
}
