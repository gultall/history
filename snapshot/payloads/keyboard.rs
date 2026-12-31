#![no_std]
#![no_main]
extern crate gultall_syscall as p;
fn check(v: bool) {
    if !v {
        // SAFETY: diagnostic hook and exit have no pointed-to arguments.
        unsafe {
            p::raw(0x1ff, 0, 0, 0);
            p::exit()
        }
    }
}
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: diagnostic hook and exit have no pointed-to arguments.
    unsafe {
        p::raw(0x1ff, 0, 0, 0);
        p::exit()
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn payload_main(startup: &p::Startup) -> i32 {
    // SAFETY: kernel-provided startup grants and resident local descriptors stay
    // live and unmodified for each synchronous syscall.
    unsafe {
        check(startup.grant_count == 1);
        let grant = &*(startup.grants as *const p::StartupGrant);
        check(grant.kind == 8 && grant.rights == 25);
        let path = b"/dev/keyboard1";
        let d = p::FsOpenAuthorizedDesc {
            base: p::FsOpenDesc {
                size: 56,
                version: 2,
                flags: 0,
                path: path.as_ptr() as u64,
                path_bytes: path.len() as u64,
                rights: p::FS_READ | p::FS_METADATA,
            },
            authority: startup.grant(0),
        };
        let h = p::fs_open(&d as *const _ as u64);
        check(h > 0);
        let mut info = p::InputInfo {
            size: 64,
            version: 1,
            source: 0,
            record_bytes: 0,
            capacity: 0,
            key_bytes: 0,
            flags: 0,
            sequence: 0,
        };
        check(
            p::input_get_info(h as u64, &mut info) == 0
                && info.flags == 3
                && info.record_bytes == 40,
        );
        let mut caps = p::InputCaps {
            size: 144,
            version: 1,
            source: 0,
            types: 0,
            flags: 0,
            reserved: 0,
            keys: [0; 96],
        };
        check(p::input_get_caps(h as u64, &mut caps) == 0 && caps.types == 3);
        let mut state = p::InputState {
            size: 144,
            version: 1,
            source: 0,
            sequence: 0,
            modifiers: 0,
            flags: 0,
            keys: [0; 96],
        };
        check(p::input_sync(h as u64, &mut state) == 0 && state.source == info.source);
        let message = b"M11B READY rust\n";
        check(
            p::console_write(message.as_ptr() as u64, message.len() as u64) == message.len() as i64,
        );
        let mut event = p::InputEvent {
            time_ns: 0,
            source: 0,
            sequence: 0,
            kind: 0,
            code: 0,
            value: 0,
            flags: 0,
            modifiers: 0,
        };
        let io = p::FsIoDesc {
            size: 56,
            version: 1,
            flags: 0,
            handle: h as u64,
            buffer: &mut event as *mut _ as u64,
            bytes: 40,
            offset: 0,
        };
        let mut last = 0;
        for i in 0..4 {
            check(p::fs_read(&io as *const _ as u64) == 40);
            check(event.source == info.source && event.time_ns >= last);
            last = event.time_ns;
            if i % 2 == 0 {
                check(
                    event.kind == 1
                        && event.code == 18
                        && event.value == if i == 0 { 1 } else { 0 },
                );
            } else {
                check(event.kind == 0 && event.code == 0);
            }
        }
        check(p::handle_close(h as u64) == 0);
        let message = b"M11B_TEST Rust input PASS\n";
        check(
            p::console_write(message.as_ptr() as u64, message.len() as u64) == message.len() as i64,
        );
        p::raw(0x14e, 0, 0, 0);
    }
    0
}
