#![no_std]
#![no_main]

use core::{ffi::CStr, panic::PanicInfo, ptr};
use gultall_posix::{File, MAP_PRIVATE, Mode, Output, PROT_READ, munmap, write_stream};
use gultall_syscall::{Startup, exit_status};

#[panic_handler]
fn panic(_: &PanicInfo) -> ! {
    let _ = write_stream(Output::Stdout, b"M39E Rust mapping FAIL\n");
    exit_status(1)
}

/// # Safety
/// The startup pointer and its argument vector follow the native entry ABI.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn payload_main(startup: *const Startup) -> i32 {
    // SAFETY: startup and argv are live for the payload entry point.
    let startup = unsafe { &*startup };
    assert_eq!(startup.argc, 2);
    // SAFETY: argc verifies the slot. This launch supplies a NUL-terminated path.
    let path = unsafe { CStr::from_ptr(*((startup.argv as *const *const i8).add(1))) };
    let mut file = File::open(path, Mode::Read).unwrap();
    let mut prefix = [0; 2];
    assert_eq!(file.read(&mut prefix).unwrap(), 2);
    assert_eq!(&prefix, b"ab");
    // SAFETY: the fixture has live bytes at this offset. There are no siblings.
    let page = unsafe { file.mmap(ptr::null(), 2, PROT_READ, MAP_PRIVATE, 4096) }.unwrap();
    assert_eq!(file.read(&mut prefix).unwrap(), 2);
    assert_eq!(&prefix, b"cd");
    drop(file);
    // SAFETY: both reads are within the logical extent and precede the unmap.
    unsafe {
        assert_eq!(page.read_volatile(), b'X');
        assert_eq!(page.add(1).read_volatile(), b'Y');
        munmap(page, 2).unwrap();
    }
    let marker = b"M39E Rust mapping PASS\n";
    assert_eq!(write_stream(Output::Stdout, marker).unwrap(), marker.len());
    0
}
