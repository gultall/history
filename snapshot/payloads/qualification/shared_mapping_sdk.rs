#![no_std]
#![no_main]

use core::{panic::PanicInfo, ptr};
use gultall_posix::{File, MAP_SHARED, MS_SYNC, Mode, PROT_READ, PROT_WRITE, msync, munmap};
use gultall_syscall::exit_status;

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    exit_status(1)
}

#[unsafe(no_mangle)]
pub extern "C" fn payload_main() -> i32 {
    const PAGE: usize = 4096;
    const PROT: u32 = PROT_READ | PROT_WRITE;
    const PATH: &core::ffi::CStr = c"m46g-sdk-rust.data";

    for mode in [Mode::Read, Mode::Write] {
        let file = File::open(PATH, mode).unwrap();
        // SAFETY: no other process uses this fixture and an error is expected.
        let mapping = unsafe { file.mmap(ptr::null(), PAGE, PROT, MAP_SHARED, PAGE as u64) };
        assert_eq!(mapping, Err(-13));
    }
    let file = File::open(PATH, Mode::ReadWrite).unwrap();
    // SAFETY: the fixture has two pages and this probe alone accesses them.
    unsafe {
        let page = file
            .mmap(ptr::null(), PAGE, PROT, MAP_SHARED, PAGE as u64)
            .unwrap();
        drop(file);
        let byte = page.add(71);
        assert_eq!(byte.read_volatile(), 0);
        byte.cast_mut().write_volatile(b'R');
        msync(page, PAGE, MS_SYNC).unwrap();
        munmap(page, PAGE).unwrap();
    }
    0
}
