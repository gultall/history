#![no_std]
#![no_main]

use gultall_syscall as p;

const TEST_PANEL_LID: u64 = 0x3f0;

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    use core::fmt::Write;
    struct Out;
    impl Write for Out {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            // SAFETY: borrowed string slice for diagnostic console output.
            unsafe {
                p::console_write(s.as_ptr() as u64, s.len() as u64);
            }
            Ok(())
        }
    }
    let _ = writeln!(Out, "PANEL_PROBE FAIL: {info}");
    p::exit_status(92)
}

fn cstr(ptr: u64) -> &'static [u8] {
    let mut len = 0usize;
    // SAFETY: kernel startup argv entries are valid NUL-terminated strings.
    while unsafe { *((ptr + len as u64) as *const u8) } != 0 {
        len += 1;
    }
    // SAFETY: counted non-null slice within the immutable startup argument record.
    unsafe { core::slice::from_raw_parts(ptr as *const u8, len) }
}

fn open(path: &[u8], rights: u64) -> u64 {
    let d = p::FsOpenDesc {
        size: 48,
        version: 1,
        flags: 0,
        path: path.as_ptr() as u64,
        path_bytes: path.len() as u64,
        rights,
    };
    // SAFETY: initialized descriptor and readable path slice stay live through the call.
    let h = unsafe { p::fs_open(&d as *const _ as u64) };
    assert!(h > 0);
    h as u64
}

fn close(h: u64) {
    // SAFETY: h is a live owned handle opened in this process.
    assert_eq!(unsafe { p::handle_close(h) }, 0);
}

fn parse_u64_field(json: &[u8], key: &[u8]) -> Option<u64> {
    let pos = json.windows(key.len()).position(|w| w == key)?;
    let mut i = pos + key.len();
    let mut value = 0u64;
    let mut digits = 0usize;
    while i < json.len() && json[i].is_ascii_digit() {
        value = value
            .checked_mul(10)?
            .checked_add(u64::from(json[i] - b'0'))?;
        i += 1;
        digits += 1;
    }
    (digits > 0).then_some(value)
}

fn read_panel_status() -> Option<(u64, u64)> {
    let h = open(b"/sys/power", p::FS_READ);
    let mut buf = [0u8; 512];
    let mut used = 0usize;
    while used < buf.len() {
        let desc = p::FsIoDesc {
            size: 56,
            version: 1,
            flags: 0,
            handle: h,
            buffer: buf.as_mut_ptr().wrapping_add(used) as u64,
            bytes: (buf.len() - used) as u64,
            offset: 0,
        };
        // SAFETY: initialized descriptor and writable stack slice remain valid through the read.
        let n = unsafe { p::fs_read(&desc as *const _ as u64) };
        assert!(n >= 0);
        if n == 0 {
            break;
        }
        used += n as usize;
    }
    close(h);
    let slice = &buf[..used];
    Some((
        parse_u64_field(slice, b"\"panel_brightness\":")?,
        parse_u64_field(slice, b"\"lid_close_sequence\":")?,
    ))
}

fn check_insufficient_rights(path: &[u8]) {
    for rights in [p::FS_METADATA, p::FS_WRITE, p::FS_CONTROL] {
        let h = open(path, rights);
        assert_eq!(p::graphics_panel_brightness(h, 5_000), -13);
        assert_eq!(p::graphics_panel_lid_lock(h, true), -13);
        close(h);
    }
}

fn test_unsupported(path: &[u8]) {
    check_insufficient_rights(path);
    let h = open(path, p::FS_WRITE | p::FS_CONTROL | p::FS_METADATA);
    let pre_b = p::graphics_panel_brightness(h, 5_000);
    let pre_l = p::graphics_panel_lid_lock(h, true);
    assert!(pre_b == -19 || pre_b == -13);
    assert!(pre_l == -19 || pre_l == -13);
    assert_eq!(p::graphics_acquire(h), 0);
    assert_eq!(p::graphics_panel_brightness(h, 5_000), -19);
    assert_eq!(p::graphics_panel_lid_lock(h, true), -19);
    assert_eq!(p::graphics_release(h), 0);
    close(h);
    let msg = b"PANEL_PROBE unsupported PASS\n";
    // SAFETY: static message buffer on the foreground console.
    unsafe {
        assert_eq!(
            p::console_write(msg.as_ptr() as u64, msg.len() as u64),
            msg.len() as i64
        );
    }
}

fn test_supported(path: &[u8]) {
    check_insufficient_rights(path);
    let full = p::FS_WRITE | p::FS_CONTROL | p::FS_METADATA;
    let owner = open(path, full);

    // Missing lease must be rejected.
    assert_eq!(p::graphics_panel_brightness(owner, 5_000), -13);
    assert_eq!(p::graphics_panel_lid_lock(owner, true), -13);

    // Acquire lease and verify initial state, arming and brightness selection.
    assert_eq!(p::graphics_acquire(owner), 0);
    assert_eq!(read_panel_status(), Some((5_000, 0)));
    assert_eq!(p::graphics_panel_lid_lock(owner, true), 0);
    assert_eq!(p::graphics_panel_brightness(owner, 7_500), 0);
    assert_eq!(read_panel_status(), Some((7_500, 0)));

    // Non-owner with full rights must be rejected without disturbing owner state.
    let peer = open(path, full);
    assert_eq!(p::graphics_panel_brightness(peer, 2_500), -13);
    assert_eq!(p::graphics_panel_lid_lock(peer, false), -13);
    close(peer);

    // Insufficient rights while a lease is active must also leave owner state intact.
    check_insufficient_rights(path);

    // Invalid arguments from the lease owner must return -22 without altering state.
    assert_eq!(p::graphics_panel_brightness(owner, 0), -22);
    assert_eq!(p::graphics_panel_brightness(owner, 10_001), -22);
    assert_eq!(p::graphics_panel_brightness(owner, u64::MAX), -22);
    // SAFETY: immediate argument ioctl with no user pointers.
    unsafe {
        assert_eq!(p::ioctl(owner, p::GRAPHICS_PANEL_LID_LOCK, 2), -22);
        assert_eq!(p::ioctl(owner, p::GRAPHICS_PANEL_LID_LOCK, u64::MAX), -22);
    }
    assert_eq!(read_panel_status(), Some((7_500, 0)));

    // Simulate a physical lid close and reopen: owner's armed policy must latch.
    // SAFETY: test-only immediate argument ioctl with no user pointers.
    unsafe {
        assert_eq!(p::ioctl(owner, TEST_PANEL_LID, 0), 0);
        assert_eq!(p::ioctl(owner, TEST_PANEL_LID, 1), 0);
    }
    assert_eq!(read_panel_status(), Some((7_500, 1)));
    assert_eq!(p::graphics_panel_lid_lock(owner, true), 1);
    assert_eq!(p::graphics_panel_lid_lock(owner, false), 1);

    // Retiring the lease clears the latch and rejects subsequent panel ioctls.
    assert_eq!(p::graphics_release(owner), 0);
    assert_eq!(p::graphics_panel_brightness(owner, 3_000), -13);
    assert_eq!(p::graphics_panel_lid_lock(owner, true), -13);

    // Re-acquiring observes a cleared latch and accepts boundary brightness values.
    assert_eq!(p::graphics_acquire(owner), 0);
    assert_eq!(p::graphics_panel_lid_lock(owner, true), 0);
    assert_eq!(p::graphics_panel_brightness(owner, 1), 0);
    assert_eq!(p::graphics_panel_brightness(owner, 10_000), 0);
    assert_eq!(read_panel_status(), Some((10_000, 1)));
    assert_eq!(p::graphics_release(owner), 0);
    close(owner);

    let msg = b"PANEL_PROBE supported PASS\n";
    // SAFETY: static message buffer on the foreground console.
    unsafe {
        assert_eq!(
            p::console_write(msg.as_ptr() as u64, msg.len() as u64),
            msg.len() as i64
        );
    }
}

#[unsafe(no_mangle)]
extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    assert_eq!(startup.argc, 3);
    // SAFETY: kernel startup argv contains argc valid string pointers.
    let mode = cstr(unsafe { *(startup.argv as *const u64).add(1) });
    // SAFETY: kernel startup argv contains argc valid string pointers.
    let path = cstr(unsafe { *(startup.argv as *const u64).add(2) });
    match mode {
        b"unsupported" => test_unsupported(path),
        b"supported" => test_supported(path),
        _ => panic!(),
    }
    0
}
