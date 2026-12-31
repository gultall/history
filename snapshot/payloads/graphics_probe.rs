#![no_std]
#![no_main]
extern crate gultall_syscall as p;

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: resident static string on the diagnostic foreground endpoint.
    unsafe {
        let msg = b"GRAPHICS Rust FAIL\n";
        p::console_write(msg.as_ptr() as u64, msg.len() as u64);
        p::exit_status(91)
    }
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    assert_eq!(startup.argc, 2);
    // SAFETY: immutable kernel startup contains two NUL-terminated strings.
    let path = unsafe { *(startup.argv as *const u64).add(1) };
    let mut len = 0;
    // SAFETY: this loop follows the kernel-provided string to its terminator.
    while unsafe { *((path + len) as *const u8) } != 0 {
        len += 1;
    }
    let d = p::FsOpenDesc {
        size: 48,
        version: 1,
        flags: 0,
        path,
        path_bytes: len,
        rights: 8 | 32 | 2,
    };
    let mut mode = p::GraphicsInfo {
        size: 72,
        version: 1,
        generation: 0,
        connected: 0,
        width: 0,
        height: 0,
        stride: 0,
        frame_bytes: 0,
        format: 0,
    };
    // SAFETY: owned resident descriptors, readable startup path and an
    // exclusively owned pixel range initialized before the ioctl.
    unsafe {
        let h = p::fs_open(&d as *const _ as u64);
        assert!(h > 0);
        let h = h as u64;
        assert_eq!(p::graphics_get_info(h, &mut mode), 0);
        assert_eq!(mode.connected, 1);
        assert_eq!(mode.format, p::GRAPHICS_BGRX);
        assert!(mode.width > 0 && mode.height > 0);
        assert_eq!(mode.frame_bytes, mode.width * mode.height * 4);
        assert_eq!(p::graphics_acquire(h), 0);
        let mapping = mode.frame_bytes.checked_next_multiple_of(4096).unwrap();
        let ptr = p::allocate(0, mapping, 3);
        assert!(ptr > 0);
        core::ptr::write_bytes(ptr as *mut u8, 0x56, mode.frame_bytes as usize);
        let frame = p::GraphicsPresent {
            size: 48,
            version: 1,
            generation: mode.generation,
            pixels: ptr as u64,
            frame_bytes: mode.frame_bytes,
            flags: 0,
        };
        assert_eq!(p::graphics_present(h, &frame), 0);
        let region = p::GraphicsPresentRegion {
            frame: p::GraphicsPresent { size: 64, ..frame },
            x: 1,
            y: 1,
            width: 2,
            height: 3,
        };
        assert_eq!(p::graphics_present_region(h, &region), 0);
        assert_eq!(p::graphics_release(h), 0);
        assert_eq!(p::release(ptr as u64, mapping), 0);
        assert_eq!(p::handle_close(h), 0);
        let msg = b"GRAPHICS Rust PASS\n";
        assert_eq!(
            p::console_write(msg.as_ptr() as u64, msg.len() as u64),
            msg.len() as i64
        );
    }
    0
}
