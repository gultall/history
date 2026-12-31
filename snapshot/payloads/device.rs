#![no_std]
#![no_main]
extern crate gultall_syscall as p;
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    unsafe {
        p::raw(0x1ff, 0, 0, 0);
        p::exit()
    }
}
fn check(v: bool) {
    if !v {
        unsafe {
            p::raw(0x1ff, 0, 0, 0);
            p::exit()
        }
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn payload_main() -> i32 {
    let path = b"/dev/mock-events";
    let d = p::FsOpenDesc {
        size: 48,
        version: 1,
        flags: 0,
        path: path.as_ptr() as u64,
        path_bytes: path.len() as u64,
        rights: p::FS_READ | p::FS_WRITE | p::FS_METADATA | p::FS_CONTROL,
    };
    unsafe {
        let h = p::fs_open(&d as *const _ as u64);
        check(h > 0);
        let mut info = p::MockInfo {
            size: 40,
            version: 1,
            record_bytes: 0,
            capacity: 0,
            connected: 0,
        };
        check(
            p::ioctl(h as u64, p::MOCK_GET_INFO, &mut info as *mut _ as u64) == 0
                && info.record_bytes == 16
                && info.capacity == 64
                && info.connected == 1,
        );
        check(p::ioctl(h as u64, p::MOCK_POST, 0x1234) == 0);
        let mut record = p::MockRecord {
            sequence: 0,
            value: 0,
        };
        let io = p::FsIoDesc {
            size: 56,
            version: 1,
            flags: 0,
            handle: h as u64,
            buffer: &mut record as *mut _ as u64,
            bytes: 16,
            offset: 0,
        };
        check(
            p::fs_read(&io as *const _ as u64) == 16
                && record.sequence == 1
                && record.value == 0x1234,
        );
        check(p::ioctl(h as u64, u64::MAX, u64::MAX) == -25);
        check(p::handle_close(h as u64) == 0);
        check(p::console_write(b"M11A Rust ioctl PASS\n".as_ptr() as u64, 21) == 21);
        p::raw(0x14d, 0, 0, 0);
    }
    0
}
